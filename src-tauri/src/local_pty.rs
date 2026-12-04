use std::{
    collections::HashSet,
    env, fs,
    path::{Path, PathBuf},
    sync::Mutex,
    time::Duration,
};

use chrono::Utc;
use tauri::{AppHandle, Emitter, Manager};
use tokio::{
    sync::{mpsc, oneshot},
    time,
};
use uuid::Uuid;

use crate::{
    assets::atomic_write,
    diagnostics::DiagnosticLog,
    error::AppError,
    models::{
        DetectedLocalShell, LocalEnvEntry, LocalProfileSnapshot, LocalShellKind,
        LocalTerminalProfile, SaveLocalProfileRequest, SessionBackendKind, SessionOutputPayload,
        SessionState, SessionStatus, SessionStatusPayload, StartLocalSessionRequest,
    },
    session::{LocalPtyCommand, SessionRegistry},
};

const SCHEMA_VERSION: u16 = 1;
const SESSION_OUTPUT_EVENT: &str = "session-output";
const SESSION_STATUS_EVENT: &str = "session-status";
const MAX_PROFILES: usize = 64;
const MAX_ARGS: usize = 32;
const MAX_ENV_ENTRIES: usize = 64;
const MAX_TERM_DIMENSION: u16 = 1000;
const OUTPUT_FLUSH_INTERVAL: Duration = Duration::from_millis(16);
const OUTPUT_BATCH_LIMIT: usize = 64 * 1024;

#[derive(Clone, Debug)]
pub struct LocalSpawnConfig {
    pub title: String,
    pub profile_id: Option<String>,
    pub shell_kind: LocalShellKind,
    pub executable: PathBuf,
    pub args: Vec<String>,
    pub working_directory: Option<PathBuf>,
    pub env: Vec<LocalEnvEntry>,
    pub columns: u16,
    pub rows: u16,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct PtyExitOutcome {
    pub(crate) exit_code: Option<u32>,
    pub(crate) timed_out: bool,
}

pub struct LocalProfileStore {
    path: PathBuf,
    lock: Mutex<()>,
}

impl LocalProfileStore {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            lock: Mutex::new(()),
        }
    }

    pub fn load(&self) -> Result<LocalProfileSnapshot, AppError> {
        let _guard = self.lock.lock().map_err(|_| {
            AppError::local_pty(
                "LOCAL-PTY-STORAGE-FAILED",
                "本地终端配置服务暂时不可用",
                "local profile store lock poisoned",
                true,
            )
        })?;
        self.load_unlocked()
    }

    #[cfg(test)]
    pub fn find_profile(&self, profile_id: &str) -> Result<LocalTerminalProfile, AppError> {
        let snapshot = self.load()?;
        snapshot
            .profiles
            .into_iter()
            .find(|profile| profile.id == profile_id)
            .ok_or_else(|| {
                AppError::local_pty(
                    "LOCAL-PTY-PROFILE-NOT-FOUND",
                    "指定的本地终端配置不存在",
                    format!("local profile id {profile_id} was not found"),
                    false,
                )
            })
    }

    pub fn save_profile(
        &self,
        request: SaveLocalProfileRequest,
    ) -> Result<LocalTerminalProfile, AppError> {
        let validated = validate_profile_request(request)?;
        let _guard = self.lock.lock().map_err(|_| {
            AppError::local_pty(
                "LOCAL-PTY-STORAGE-FAILED",
                "本地终端配置服务暂时不可用",
                "local profile store lock poisoned",
                true,
            )
        })?;
        let mut snapshot = self.load_unlocked()?;
        let now = Utc::now().to_rfc3339();
        let existing_index = validated
            .id
            .as_ref()
            .and_then(|id| snapshot.profiles.iter().position(|item| &item.id == id));
        if existing_index.is_none() && snapshot.profiles.len() >= MAX_PROFILES {
            return Err(AppError::local_pty(
                "LOCAL-PTY-INVALID-CONFIG",
                "本地终端配置数量已达上限",
                format!("maximum of {MAX_PROFILES} local profiles exceeded"),
                false,
            ));
        }

        let profile = if let Some(index) = existing_index {
            let existing = &snapshot.profiles[index];
            let updated = LocalTerminalProfile {
                id: existing.id.clone(),
                name: validated.name,
                shell_kind: validated.shell_kind,
                executable: validated.executable,
                args: validated.args,
                working_directory: validated.working_directory,
                env: validated.env,
                created_at: existing.created_at.clone(),
                updated_at: now,
            };
            snapshot.profiles[index] = updated.clone();
            updated
        } else {
            let id = match validated.id {
                Some(id) if !id.trim().is_empty() => id,
                _ => Uuid::new_v4().to_string(),
            };
            let created = LocalTerminalProfile {
                id,
                name: validated.name,
                shell_kind: validated.shell_kind,
                executable: validated.executable,
                args: validated.args,
                working_directory: validated.working_directory,
                env: validated.env,
                created_at: now.clone(),
                updated_at: now,
            };
            snapshot.profiles.push(created.clone());
            created
        };

        self.save_unlocked(&snapshot)?;
        Ok(profile)
    }

    pub fn delete_profile(&self, profile_id: &str) -> Result<(), AppError> {
        let _guard = self.lock.lock().map_err(|_| {
            AppError::local_pty(
                "LOCAL-PTY-STORAGE-FAILED",
                "本地终端配置服务暂时不可用",
                "local profile store lock poisoned",
                true,
            )
        })?;
        let mut snapshot = self.load_unlocked()?;
        let original_len = snapshot.profiles.len();
        snapshot.profiles.retain(|item| item.id != profile_id);
        if snapshot.profiles.len() == original_len {
            return Err(AppError::local_pty(
                "LOCAL-PTY-PROFILE-NOT-FOUND",
                "指定的本地终端配置不存在",
                format!("local profile id {profile_id} was not found"),
                false,
            ));
        }
        if snapshot.default_profile_id.as_deref() == Some(profile_id) {
            snapshot.default_profile_id = None;
        }
        self.save_unlocked(&snapshot)
    }

    pub fn set_default_profile(
        &self,
        profile_id: Option<String>,
    ) -> Result<LocalProfileSnapshot, AppError> {
        let normalized = profile_id
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty());
        let _guard = self.lock.lock().map_err(|_| {
            AppError::local_pty(
                "LOCAL-PTY-STORAGE-FAILED",
                "本地终端配置服务暂时不可用",
                "local profile store lock poisoned",
                true,
            )
        })?;
        let mut snapshot = self.load_unlocked()?;
        if let Some(ref target_id) = normalized {
            let is_custom = snapshot.profiles.iter().any(|item| &item.id == target_id);
            let is_detected = is_detected_shell_id(target_id);
            if !is_custom && !is_detected {
                return Err(AppError::local_pty(
                    "LOCAL-PTY-PROFILE-NOT-FOUND",
                    "默认本地终端配置不存在",
                    format!("default local profile {target_id} was not found"),
                    false,
                ));
            }
        }
        snapshot.default_profile_id = normalized;
        self.save_unlocked(&snapshot)?;
        Ok(snapshot)
    }

    fn load_unlocked(&self) -> Result<LocalProfileSnapshot, AppError> {
        if !self.path.exists() {
            return Ok(LocalProfileSnapshot {
                schema_version: SCHEMA_VERSION,
                default_profile_id: None,
                profiles: Vec::new(),
            });
        }
        let bytes = fs::read(&self.path).map_err(|error| {
            AppError::local_pty(
                "LOCAL-PTY-STORAGE-FAILED",
                "无法读取本地终端配置",
                error.to_string(),
                true,
            )
        })?;
        let snapshot = serde_json::from_slice::<LocalProfileSnapshot>(&bytes).map_err(|error| {
            AppError::local_pty(
                "LOCAL-PTY-STORAGE-FAILED",
                "本地终端配置文件格式无效",
                error.to_string(),
                false,
            )
        })?;
        if snapshot.schema_version != SCHEMA_VERSION {
            return Err(AppError::local_pty(
                "LOCAL-PTY-STORAGE-FAILED",
                "本地终端配置版本不受支持，请升级 TerminalT 后再试",
                format!(
                    "unsupported local-profiles schema {}",
                    snapshot.schema_version
                ),
                false,
            ));
        }
        Ok(snapshot)
    }

    fn save_unlocked(&self, snapshot: &LocalProfileSnapshot) -> Result<(), AppError> {
        let bytes = serde_json::to_vec_pretty(snapshot).map_err(|error| {
            AppError::local_pty(
                "LOCAL-PTY-STORAGE-FAILED",
                "无法序列化本地终端配置",
                error.to_string(),
                false,
            )
        })?;
        atomic_write(&self.path, &bytes).map_err(|error| {
            AppError::local_pty(
                "LOCAL-PTY-STORAGE-FAILED",
                "无法保存本地终端配置",
                error.message,
                true,
            )
        })
    }
}

struct ValidatedProfileRequest {
    id: Option<String>,
    name: String,
    shell_kind: LocalShellKind,
    executable: String,
    args: Vec<String>,
    working_directory: Option<String>,
    env: Vec<LocalEnvEntry>,
}

fn validate_profile_request(
    request: SaveLocalProfileRequest,
) -> Result<ValidatedProfileRequest, AppError> {
    let name = validate_profile_name(&request.name)?;
    let executable = validate_executable_syntax(&request.executable)?;
    let _resolved = resolve_executable(&executable)?;
    let args = validate_args(&request.args)?;
    let working_directory = match request.working_directory.as_deref() {
        Some(raw) if !raw.trim().is_empty() => {
            Some(validate_working_directory(raw)?.display().to_string())
        }
        _ => None,
    };
    let env = validate_env_entries(&request.env)?;
    Ok(ValidatedProfileRequest {
        id: request.id,
        name,
        shell_kind: request.shell_kind,
        executable,
        args,
        working_directory,
        env,
    })
}

fn validate_profile_name(raw: &str) -> Result<String, AppError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().count() > 64 || trimmed.chars().any(char::is_control) {
        return Err(AppError::local_pty(
            "LOCAL-PTY-INVALID-CONFIG",
            "本地终端名称长度必须为 1～64 个字符且不能包含控制字符",
            "invalid local profile name",
            false,
        ));
    }
    Ok(trimmed.to_owned())
}

fn validate_executable_syntax(raw: &str) -> Result<String, AppError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().count() > 1024 || trimmed.contains(['\0', '\r', '\n'])
    {
        return Err(AppError::local_pty(
            "LOCAL-PTY-INVALID-CONFIG",
            "Shell 可执行文件路径无效",
            "executable path is empty, too long, or contains control characters",
            false,
        ));
    }
    Ok(trimmed.to_owned())
}

fn resolve_executable(raw: &str) -> Result<PathBuf, AppError> {
    let trimmed = validate_executable_syntax(raw)?;
    let candidate = PathBuf::from(&trimmed);
    if candidate.is_absolute() || trimmed.contains(['\\', '/']) {
        if candidate.is_file() {
            return Ok(candidate);
        }
        return Err(AppError::local_pty(
            "LOCAL-PTY-SHELL-NOT-FOUND",
            format!("找不到指定的 Shell 可执行文件：{trimmed}"),
            format!("shell executable does not exist or is not a file: {trimmed}"),
            false,
        ));
    }

    find_in_path(&trimmed).ok_or_else(|| {
        AppError::local_pty(
            "LOCAL-PTY-SHELL-NOT-FOUND",
            format!("在系统 PATH 中找不到 Shell：{trimmed}"),
            format!("shell executable not found in PATH: {trimmed}"),
            false,
        )
    })
}

fn find_in_path(name: &str) -> Option<PathBuf> {
    let path_var = env::var_os("PATH")?;
    let has_extension = Path::new(name).extension().is_some();
    let pathext: Vec<String> = if cfg!(windows) && !has_extension {
        env::var("PATHEXT")
            .unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".to_owned())
            .split(';')
            .filter(|ext| !ext.is_empty())
            .map(str::to_owned)
            .collect()
    } else {
        Vec::new()
    };

    for dir in env::split_paths(&path_var) {
        let direct = dir.join(name);
        if direct.is_file() {
            return Some(direct);
        }
        for ext in &pathext {
            let with_ext = dir.join(format!("{name}{ext}"));
            if with_ext.is_file() {
                return Some(with_ext);
            }
        }
    }
    None
}

fn validate_args(args: &[String]) -> Result<Vec<String>, AppError> {
    if args.len() > MAX_ARGS {
        return Err(AppError::local_pty(
            "LOCAL-PTY-INVALID-CONFIG",
            "启动参数过多（最多 32 项）",
            format!("args length {} exceeds maximum {MAX_ARGS}", args.len()),
            false,
        ));
    }
    let mut normalized = Vec::with_capacity(args.len());
    for arg in args {
        if arg.chars().count() > 1024 || arg.contains(['\0', '\r', '\n']) {
            return Err(AppError::local_pty(
                "LOCAL-PTY-INVALID-CONFIG",
                "启动参数包含非法字符或长度超限",
                "invalid local shell argument",
                false,
            ));
        }
        normalized.push(arg.clone());
    }
    Ok(normalized)
}

fn validate_working_directory(raw: &str) -> Result<PathBuf, AppError> {
    let trimmed = raw.trim();
    if trimmed.chars().count() > 1024 || trimmed.contains(['\0', '\r', '\n']) {
        return Err(AppError::local_pty(
            "LOCAL-PTY-INVALID-CONFIG",
            "工作目录路径格式无效",
            "working directory contains invalid characters or exceeds limit",
            false,
        ));
    }
    let path = PathBuf::from(trimmed);
    if !path.is_dir() {
        return Err(AppError::local_pty(
            "LOCAL-PTY-INVALID-CONFIG",
            format!("工作目录不存在或不可访问：{trimmed}"),
            format!("working directory is not an existing directory: {trimmed}"),
            false,
        ));
    }
    Ok(path)
}

fn validate_env_entries(entries: &[LocalEnvEntry]) -> Result<Vec<LocalEnvEntry>, AppError> {
    if entries.len() > MAX_ENV_ENTRIES {
        return Err(AppError::local_pty(
            "LOCAL-PTY-INVALID-CONFIG",
            "附加环境变量过多（最多 64 项）",
            format!(
                "env count {} exceeds maximum {MAX_ENV_ENTRIES}",
                entries.len()
            ),
            false,
        ));
    }
    let mut seen = HashSet::new();
    let mut normalized = Vec::with_capacity(entries.len());
    for entry in entries {
        let key = entry.key.trim();
        if key.is_empty()
            || key.chars().count() > 128
            || key.contains('=')
            || key.chars().any(|ch| ch.is_control() || ch.is_whitespace())
        {
            return Err(AppError::local_pty(
                "LOCAL-PTY-INVALID-CONFIG",
                "环境变量名称无效（不能为空、含空格、等号或控制字符）",
                "invalid environment variable key",
                false,
            ));
        }
        if entry.value.chars().count() > 4096 || entry.value.contains(['\0', '\r', '\n']) {
            return Err(AppError::local_pty(
                "LOCAL-PTY-INVALID-CONFIG",
                "环境变量值长度超限或包含换行/NUL 字符",
                format!("invalid value for env var {key}"),
                false,
            ));
        }
        if !seen.insert(key.to_ascii_lowercase()) {
            return Err(AppError::local_pty(
                "LOCAL-PTY-INVALID-CONFIG",
                format!("存在重复的环境变量名称：{key}"),
                format!("duplicate env key {key}"),
                false,
            ));
        }
        normalized.push(LocalEnvEntry {
            key: key.to_owned(),
            value: entry.value.clone(),
        });
    }
    Ok(normalized)
}

fn validate_terminal_size(columns: u16, rows: u16) -> Result<(u16, u16), AppError> {
    if !(1..=MAX_TERM_DIMENSION).contains(&columns) || !(1..=MAX_TERM_DIMENSION).contains(&rows) {
        return Err(AppError::local_pty(
            "LOCAL-PTY-INVALID-CONFIG",
            "终端尺寸必须在 1～1000 行列之间",
            format!("invalid terminal size {columns}x{rows}"),
            false,
        ));
    }
    Ok((columns, rows))
}

fn is_detected_shell_id(id: &str) -> bool {
    detect_local_shells()
        .into_iter()
        .any(|shell| shell.available && shell.id == id)
}

pub fn detect_local_shells() -> Vec<DetectedLocalShell> {
    #[cfg(windows)]
    {
        detect_windows_shells()
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

#[cfg(windows)]
fn detect_windows_shells() -> Vec<DetectedLocalShell> {
    let mut shells = Vec::new();
    let system_root = env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));

    let mut pwsh_candidates = Vec::new();
    if let Some(found) = find_in_path("pwsh.exe") {
        pwsh_candidates.push(found);
    }
    if let Some(program_files) = env::var_os("ProgramFiles") {
        pwsh_candidates.push(PathBuf::from(program_files).join(r"PowerShell\7\pwsh.exe"));
    }
    if let Some(program_files_x86) = env::var_os("ProgramFiles(x86)") {
        pwsh_candidates.push(PathBuf::from(program_files_x86).join(r"PowerShell\7\pwsh.exe"));
    }
    if let Some(pwsh) = pwsh_candidates.into_iter().find(|path| path.is_file()) {
        shells.push(DetectedLocalShell {
            id: "detected-pwsh".to_owned(),
            name: "PowerShell 7".to_owned(),
            shell_kind: LocalShellKind::Pwsh,
            executable: pwsh.display().to_string(),
            args: Vec::new(),
            available: true,
        });
    }

    let win_ps_default = system_root.join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let win_ps = if win_ps_default.is_file() {
        Some(win_ps_default)
    } else {
        find_in_path("powershell.exe")
    };
    if let Some(path) = win_ps {
        shells.push(DetectedLocalShell {
            id: "detected-powershell".to_owned(),
            name: "Windows PowerShell".to_owned(),
            shell_kind: LocalShellKind::Powershell,
            executable: path.display().to_string(),
            args: Vec::new(),
            available: true,
        });
    }

    let cmd_path = env::var_os("ComSpec")
        .map(PathBuf::from)
        .filter(|path| path.is_file())
        .unwrap_or_else(|| system_root.join(r"System32\cmd.exe"));
    if cmd_path.is_file() {
        shells.push(DetectedLocalShell {
            id: "detected-cmd".to_owned(),
            name: "命令提示符 (CMD)".to_owned(),
            shell_kind: LocalShellKind::Cmd,
            executable: cmd_path.display().to_string(),
            args: Vec::new(),
            available: true,
        });
    }

    let mut git_bash_candidates = Vec::new();
    if let Some(program_files) = env::var_os("ProgramFiles") {
        let base = PathBuf::from(program_files).join("Git");
        git_bash_candidates.push(base.join(r"bin\bash.exe"));
        git_bash_candidates.push(base.join(r"usr\bin\bash.exe"));
    }
    if let Some(local_app_data) = env::var_os("LocalAppData") {
        git_bash_candidates.push(PathBuf::from(local_app_data).join(r"Programs\Git\bin\bash.exe"));
    }
    if let Some(path_bash) = find_in_path("bash.exe") {
        let lower = path_bash.display().to_string().to_ascii_lowercase();
        if !lower.contains(r"\system32\bash.exe") {
            git_bash_candidates.push(path_bash);
        }
    }
    if let Some(git_bash) = git_bash_candidates.into_iter().find(|path| path.is_file()) {
        shells.push(DetectedLocalShell {
            id: "detected-git-bash".to_owned(),
            name: "Git Bash".to_owned(),
            shell_kind: LocalShellKind::GitBash,
            executable: git_bash.display().to_string(),
            args: vec!["--login".to_owned(), "-i".to_owned()],
            available: true,
        });
    }

    let wsl_exe = system_root.join(r"System32\wsl.exe");
    if wsl_exe.is_file() {
        for distro in detect_wsl_distros(&wsl_exe) {
            shells.push(DetectedLocalShell {
                id: format!("detected-wsl:{distro}"),
                name: format!("WSL · {distro}"),
                shell_kind: LocalShellKind::Wsl,
                executable: wsl_exe.display().to_string(),
                args: vec!["-d".to_owned(), distro],
                available: true,
            });
        }
    }

    shells
}

#[cfg(windows)]
fn detect_wsl_distros(wsl_exe: &Path) -> Vec<String> {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

    let mut child = match Command::new(wsl_exe)
        .args(["--list", "--quiet"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
    {
        Ok(child) => child,
        Err(_) => return Vec::new(),
    };

    let mut stdout_handle = child.stdout.take();
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                if !status.success() {
                    return Vec::new();
                }
                let mut bytes = Vec::new();
                if let Some(mut stdout) = stdout_handle.take() {
                    let _ = std::io::Read::read_to_end(&mut stdout, &mut bytes);
                }
                return parse_wsl_list_output(&bytes);
            }
            Ok(None) => {
                if std::time::Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Vec::new();
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(_) => {
                let _ = child.kill();
                return Vec::new();
            }
        }
    }
}

pub fn parse_wsl_list_output(bytes: &[u8]) -> Vec<String> {
    if bytes.is_empty() {
        return Vec::new();
    }
    let decoded = if bytes.starts_with(&[0xFF, 0xFE]) {
        decode_utf16_le(&bytes[2..])
    } else if bytes.len() >= 2 && bytes.iter().skip(1).step_by(2).any(|&b| b == 0) {
        decode_utf16_le(bytes)
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    };

    decoded
        .lines()
        .map(|line| line.trim().trim_matches('\0').to_owned())
        .filter(|line| {
            !line.is_empty()
                && !line.eq_ignore_ascii_case("docker-desktop")
                && !line.eq_ignore_ascii_case("docker-desktop-data")
        })
        .collect()
}

fn decode_utf16_le(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|chunk| u16::from_le_bytes([chunk[0], chunk[1]]))
        .collect();
    String::from_utf16_lossy(&units)
}

fn resolve_spawn_config(
    store: &LocalProfileStore,
    request: StartLocalSessionRequest,
) -> Result<LocalSpawnConfig, AppError> {
    let (columns, rows) = validate_terminal_size(request.columns, request.rows)?;
    let snapshot = store.load()?;
    let detected = detect_local_shells();

    let requested_id = request
        .profile_id
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned);

    if let Some(custom_exec) = request
        .executable
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        let executable = resolve_executable(custom_exec)?;
        let args = validate_args(&request.args.unwrap_or_default())?;
        let working_directory = match request.working_directory.as_deref() {
            Some(dir) if !dir.trim().is_empty() => Some(validate_working_directory(dir)?),
            _ => None,
        };
        let env = validate_env_entries(&request.env.unwrap_or_default())?;
        let title = request
            .title
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| {
                executable
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("本地终端")
                    .to_owned()
            });
        return Ok(LocalSpawnConfig {
            title,
            profile_id: requested_id,
            shell_kind: LocalShellKind::Custom,
            executable,
            args,
            working_directory,
            env,
            columns,
            rows,
        });
    }

    let target_id = requested_id.or(snapshot.default_profile_id);
    if let Some(ref id) = target_id {
        if let Some(profile) = snapshot.profiles.iter().find(|item| &item.id == id) {
            let executable = resolve_executable(&profile.executable)?;
            let args = validate_args(&request.args.unwrap_or_else(|| profile.args.clone()))?;
            let working_directory = match request
                .working_directory
                .as_deref()
                .or(profile.working_directory.as_deref())
            {
                Some(dir) if !dir.trim().is_empty() => Some(validate_working_directory(dir)?),
                _ => None,
            };
            let env = validate_env_entries(&request.env.unwrap_or_else(|| profile.env.clone()))?;
            return Ok(LocalSpawnConfig {
                title: request
                    .title
                    .as_deref()
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(str::to_owned)
                    .unwrap_or_else(|| profile.name.clone()),
                profile_id: Some(profile.id.clone()),
                shell_kind: profile.shell_kind,
                executable,
                args,
                working_directory,
                env,
                columns,
                rows,
            });
        }
        if let Some(shell) = detected
            .iter()
            .find(|item| item.available && &item.id == id)
        {
            return spawn_config_from_detected(
                shell,
                request.title,
                request.args,
                request.working_directory,
                request.env,
                columns,
                rows,
            );
        }
        return Err(AppError::local_pty(
            "LOCAL-PTY-PROFILE-NOT-FOUND",
            "指定的本地终端配置不存在",
            format!("local profile {id} not found"),
            false,
        ));
    }

    let preferred = detected
        .iter()
        .find(|shell| shell.available && shell.shell_kind == LocalShellKind::Pwsh)
        .or_else(|| {
            detected
                .iter()
                .find(|shell| shell.available && shell.shell_kind == LocalShellKind::Powershell)
        })
        .or_else(|| detected.iter().find(|shell| shell.available))
        .ok_or_else(|| {
            AppError::local_pty(
                "LOCAL-PTY-SHELL-NOT-FOUND",
                "未检测到可用的本地 Shell 环境",
                "no available local shell detected",
                false,
            )
        })?;

    spawn_config_from_detected(
        preferred,
        request.title,
        request.args,
        request.working_directory,
        request.env,
        columns,
        rows,
    )
}

fn spawn_config_from_detected(
    shell: &DetectedLocalShell,
    title_override: Option<String>,
    args_override: Option<Vec<String>>,
    working_directory_override: Option<String>,
    env_override: Option<Vec<LocalEnvEntry>>,
    columns: u16,
    rows: u16,
) -> Result<LocalSpawnConfig, AppError> {
    let executable = resolve_executable(&shell.executable)?;
    let args = validate_args(&args_override.unwrap_or_else(|| shell.args.clone()))?;
    let working_directory = match working_directory_override.as_deref() {
        Some(dir) if !dir.trim().is_empty() => Some(validate_working_directory(dir)?),
        _ => None,
    };
    let env = validate_env_entries(&env_override.unwrap_or_default())?;
    let title = title_override
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| shell.name.clone());
    Ok(LocalSpawnConfig {
        title,
        profile_id: Some(shell.id.clone()),
        shell_kind: shell.shell_kind,
        executable,
        args,
        working_directory,
        env,
        columns,
        rows,
    })
}

pub async fn start_local_session(
    app: AppHandle,
    store: &LocalProfileStore,
    request: StartLocalSessionRequest,
) -> Result<SessionState, AppError> {
    start_or_restart_local_session(app, store, request, None).await
}

pub async fn restart_local_session(
    app: AppHandle,
    store: &LocalProfileStore,
    session_id: String,
    request: StartLocalSessionRequest,
) -> Result<SessionState, AppError> {
    if session_id.trim().is_empty() {
        return Err(AppError::local_pty(
            "LOCAL-PTY-INVALID-CONFIG",
            "会话 ID 不能为空",
            "empty session_id for restart_local_session",
            false,
        ));
    }
    let registry = app.state::<SessionRegistry>();
    if registry.contains(&session_id)? {
        let _ = registry.close(&session_id);
        let deadline = time::Instant::now() + Duration::from_secs(1);
        while registry.contains(&session_id)? && time::Instant::now() < deadline {
            time::sleep(Duration::from_millis(20)).await;
        }
        if registry.contains(&session_id)? {
            return Err(AppError::local_pty(
                "LOCAL-PTY-EXIT-TIMEOUT",
                "旧的本地终端会话仍在关闭，请稍后重试",
                format!("previous local session {session_id} did not finish closing"),
                true,
            ));
        }
    }
    start_or_restart_local_session(app, store, request, Some(session_id)).await
}

async fn start_or_restart_local_session(
    app: AppHandle,
    store: &LocalProfileStore,
    request: StartLocalSessionRequest,
    session_id: Option<String>,
) -> Result<SessionState, AppError> {
    let config = resolve_spawn_config(store, request)?;
    spawn_local_pty_session(app, config, session_id).await
}

pub(crate) async fn spawn_local_pty_session(
    app: AppHandle,
    config: LocalSpawnConfig,
    session_id: Option<String>,
) -> Result<SessionState, AppError> {
    let session_id = session_id.unwrap_or_else(|| Uuid::new_v4().to_string());
    let spawn_config = config.clone();
    let instance = tokio::task::spawn_blocking(move || spawn_pty_instance(&spawn_config))
        .await
        .map_err(|error| {
            AppError::local_pty(
                "LOCAL-PTY-SPAWN-FAILED",
                "本地终端启动任务异常终止",
                error.to_string(),
                true,
            )
        })??;

    let (commands_tx, commands_rx) = mpsc::channel(128);
    let (completion_tx, completion_rx) = oneshot::channel();
    if let Err(error) = app.state::<SessionRegistry>().insert_local_pty(
        session_id.clone(),
        commands_tx,
        completion_rx,
    ) {
        let _ = tokio::task::spawn_blocking(move || instance.close()).await;
        return Err(error);
    }

    let title = config.title.clone();
    let task_app = app.clone();
    let task_session_id = session_id.clone();
    tauri::async_runtime::spawn(async move {
        run_local_session_loop(task_app, task_session_id, config, instance, commands_rx).await;
        let _ = completion_tx.send(());
    });

    Ok(SessionState {
        id: session_id,
        title,
        status: SessionStatus::Connected,
        started_at: Utc::now().to_rfc3339(),
        backend: SessionBackendKind::LocalPty,
    })
}

async fn run_local_session_loop(
    app: AppHandle,
    session_id: String,
    config: LocalSpawnConfig,
    mut instance: PlatformPtyInstance,
    mut commands: mpsc::Receiver<LocalPtyCommand>,
) {
    app.state::<DiagnosticLog>().record(
        "local-pty-start",
        None,
        &format!(
            "session={session_id} kind={:?} profile={}",
            config.shell_kind,
            config.profile_id.as_deref().unwrap_or("-")
        ),
    );

    let mut output_rx = instance.take_output_rx();
    let mut exit_rx = instance.take_exit_rx();
    let mut output_buffer = Vec::with_capacity(OUTPUT_BATCH_LIMIT);
    let mut output_flush = time::interval(OUTPUT_FLUSH_INTERVAL);
    output_flush.set_missed_tick_behavior(time::MissedTickBehavior::Skip);
    output_flush.tick().await;

    let (final_message, reason_code, retryable, intentional) = loop {
        tokio::select! {
            _ = output_flush.tick(), if !output_buffer.is_empty() => {
                if let Err(error) = emit_output(&app, &session_id, std::mem::take(&mut output_buffer)) {
                    break (format!("终端数据发送失败：{}", error.message), "LOCAL-PTY-IO-FAILED", false, false);
                }
            }
            command = commands.recv() => match command {
                Some(LocalPtyCommand::Data(data)) => {
                    if let Err(error) = instance.send_input(data).await {
                        break (error.message, error.code, error.retryable, false);
                    }
                }
                Some(LocalPtyCommand::Resize { columns, rows }) => {
                    if let Err(error) = instance.resize(columns, rows) {
                        log::warn!("local PTY resize failed for {session_id}: {}", error.code);
                    }
                }
                Some(LocalPtyCommand::Close) | None => {
                    let outcome = tokio::task::spawn_blocking(move || instance.close()).await.ok();
                    if outcome.as_ref().is_some_and(|result| result.timed_out) {
                        break ("本地终端关闭超时，已强制结束进程树".to_owned(), "LOCAL-PTY-EXIT-TIMEOUT", false, true);
                    }
                    break ("本地终端会话已关闭".to_owned(), "USER-CLOSED", false, true);
                }
            },
            chunk = output_rx.recv(), if !output_rx.is_closed() => match chunk {
                Some(data) => {
                    output_buffer.extend_from_slice(&data);
                    if output_buffer.len() >= OUTPUT_BATCH_LIMIT {
                        if let Err(error) = emit_output(&app, &session_id, std::mem::take(&mut output_buffer)) {
                            break (format!("终端数据发送失败：{}", error.message), "LOCAL-PTY-IO-FAILED", false, false);
                        }
                    }
                }
                None => {
                    // Output pipe closed; exit watcher or explicit close will conclude below.
                    let outcome = time::timeout(Duration::from_millis(250), &mut exit_rx).await.ok().and_then(Result::ok);
                    let _ = tokio::task::spawn_blocking(move || instance.close()).await;
                    let code_label = outcome
                        .and_then(|value| value.exit_code)
                        .map(|code| format!("（退出码 {code}）"))
                        .unwrap_or_default();
                    break (format!("本地 Shell 已退出{code_label}"), "LOCAL-SHELL-EXITED", false, false);
                }
            },
            exit = &mut exit_rx => {
                // Drain briefly so trailing shell output flushes before closing.
                let drain_deadline = time::Instant::now() + Duration::from_millis(80);
                while time::Instant::now() < drain_deadline {
                    match time::timeout(Duration::from_millis(15), output_rx.recv()).await {
                        Ok(Some(data)) => output_buffer.extend_from_slice(&data),
                        _ => break,
                    }
                }
                let _ = tokio::task::spawn_blocking(move || instance.close()).await;
                let code_label = exit
                    .ok()
                    .and_then(|value| value.exit_code)
                    .map(|code| format!("，退出码 {code}"))
                    .unwrap_or_default();
                break (format!("本地 Shell 已退出{code_label}"), "LOCAL-SHELL-EXITED", false, false);
            }
        }
    };

    if !output_buffer.is_empty() {
        let _ = emit_output(&app, &session_id, output_buffer);
    }
    if let Some(logs) = app.try_state::<crate::session_log::SessionLogRegistry>() {
        logs.stop_session(&session_id);
    }
    let _ = app.state::<SessionRegistry>().remove_finished(&session_id);
    let _ = app.emit(
        SESSION_STATUS_EVENT,
        SessionStatusPayload {
            session_id: session_id.clone(),
            status: SessionStatus::Disconnected,
            message: Some(final_message),
            reason_code: Some(reason_code),
            retryable,
            intentional,
        },
    );
    app.state::<DiagnosticLog>().record(
        "local-pty-end",
        Some(reason_code),
        &format!("session={session_id}"),
    );
}

fn emit_output(app: &AppHandle, session_id: &str, data: Vec<u8>) -> Result<(), AppError> {
    if let Some(logs) = app.try_state::<crate::session_log::SessionLogRegistry>() {
        logs.record_output(session_id, &data);
    }
    app.emit(
        SESSION_OUTPUT_EVENT,
        SessionOutputPayload {
            session_id: session_id.to_owned(),
            data,
        },
    )
    .map_err(|error| AppError::event_delivery_failed(SESSION_OUTPUT_EVENT, error))
}

#[cfg(windows)]
type PlatformPtyInstance = win_conpty::LocalPtyInstance;

#[cfg(not(windows))]
type PlatformPtyInstance = unsupported_pty::LocalPtyInstance;

#[cfg(windows)]
fn spawn_pty_instance(config: &LocalSpawnConfig) -> Result<PlatformPtyInstance, AppError> {
    win_conpty::LocalPtyInstance::spawn(config)
}

#[cfg(not(windows))]
fn spawn_pty_instance(_config: &LocalSpawnConfig) -> Result<PlatformPtyInstance, AppError> {
    Err(AppError::local_pty(
        "LOCAL-PTY-PLATFORM-UNSUPPORTED",
        "当前平台暂不支持本地 ConPTY 终端",
        "local ConPTY is only supported on Windows",
        false,
    ))
}

#[cfg(not(windows))]
mod unsupported_pty {
    use super::*;

    pub struct LocalPtyInstance {
        output_rx: Option<mpsc::Receiver<Vec<u8>>>,
        exit_rx: Option<oneshot::Receiver<PtyExitOutcome>>,
    }

    impl LocalPtyInstance {
        pub fn take_output_rx(&mut self) -> mpsc::Receiver<Vec<u8>> {
            self.output_rx.take().unwrap_or_else(|| mpsc::channel(1).1)
        }

        pub fn take_exit_rx(&mut self) -> oneshot::Receiver<PtyExitOutcome> {
            self.exit_rx.take().unwrap_or_else(|| oneshot::channel().1)
        }

        pub async fn send_input(&self, _data: Vec<u8>) -> Result<(), AppError> {
            Err(AppError::local_pty(
                "LOCAL-PTY-PLATFORM-UNSUPPORTED",
                "当前平台暂不支持本地 ConPTY 终端",
                "unsupported platform",
                false,
            ))
        }

        pub fn resize(&self, _columns: u16, _rows: u16) -> Result<(), AppError> {
            Ok(())
        }

        pub fn close(self) -> PtyExitOutcome {
            PtyExitOutcome {
                exit_code: None,
                timed_out: false,
            }
        }
    }
}

#[cfg(windows)]
pub mod win_conpty {
    use std::{
        collections::BTreeMap,
        ffi::c_void,
        mem::{size_of, zeroed},
        os::windows::ffi::OsStrExt,
        ptr::{null, null_mut},
        sync::{Arc, Mutex},
        thread::JoinHandle,
    };

    use windows_sys::Win32::{
        Foundation::{
            CloseHandle, DuplicateHandle, GetLastError, DUPLICATE_SAME_ACCESS, HANDLE,
            INVALID_HANDLE_VALUE, STILL_ACTIVE, S_OK, WAIT_OBJECT_0, WAIT_TIMEOUT,
        },
        Storage::FileSystem::{ReadFile, WriteFile},
        System::{
            Console::{ClosePseudoConsole, CreatePseudoConsole, ResizePseudoConsole, COORD, HPCON},
            JobObjects::{
                AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
                SetInformationJobObject, TerminateJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
                JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            },
            Pipes::CreatePipe,
            Threading::{
                CreateProcessW, DeleteProcThreadAttributeList, GetCurrentProcess,
                GetExitCodeProcess, InitializeProcThreadAttributeList, ResumeThread,
                TerminateProcess, UpdateProcThreadAttribute, WaitForSingleObject, CREATE_SUSPENDED,
                CREATE_UNICODE_ENVIRONMENT, EXTENDED_STARTUPINFO_PRESENT,
                LPPROC_THREAD_ATTRIBUTE_LIST, PROCESS_INFORMATION,
                PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, STARTF_USESTDHANDLES, STARTUPINFOEXW,
            },
        },
    };

    use super::*;

    struct OwnedHandle(HANDLE);

    // SAFETY: Windows kernel HANDLEs are thread-safe to transfer across threads.
    unsafe impl Send for OwnedHandle {}

    impl OwnedHandle {
        fn new(handle: HANDLE) -> Option<Self> {
            if handle.is_null() || handle == INVALID_HANDLE_VALUE {
                None
            } else {
                Some(Self(handle))
            }
        }

        fn raw(&self) -> HANDLE {
            self.0
        }
    }

    impl Drop for OwnedHandle {
        fn drop(&mut self) {
            if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
                unsafe {
                    CloseHandle(self.0);
                }
                self.0 = null_mut();
            }
        }
    }

    struct OwnedPseudoConsole(HPCON);

    impl OwnedPseudoConsole {
        fn raw(&self) -> HPCON {
            self.0
        }
    }

    impl Drop for OwnedPseudoConsole {
        fn drop(&mut self) {
            if self.0 != 0 {
                unsafe {
                    ClosePseudoConsole(self.0);
                }
                self.0 = 0;
            }
        }
    }

    struct ProcThreadAttrList {
        _backing: Vec<usize>,
        ptr: LPPROC_THREAD_ATTRIBUTE_LIST,
    }

    impl ProcThreadAttrList {
        fn with_pseudo_console(hpcon: HPCON) -> Result<Self, AppError> {
            let mut size: usize = 0;
            unsafe {
                InitializeProcThreadAttributeList(null_mut(), 1, 0, &mut size);
            }
            if size == 0 {
                return Err(win32_spawn_error("InitializeProcThreadAttributeList(size)"));
            }
            let word_count = size.div_ceil(size_of::<usize>());
            let mut backing = vec![0usize; word_count];
            let ptr = backing.as_mut_ptr() as LPPROC_THREAD_ATTRIBUTE_LIST;
            let initialized = unsafe { InitializeProcThreadAttributeList(ptr, 1, 0, &mut size) };
            if initialized == 0 {
                return Err(win32_spawn_error("InitializeProcThreadAttributeList"));
            }
            let list = Self {
                _backing: backing,
                ptr,
            };
            // CRITICAL: Win32 expects the HPCON value itself cast to *const c_void, NOT &hpcon.
            let updated = unsafe {
                UpdateProcThreadAttribute(
                    list.ptr,
                    0,
                    PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize,
                    hpcon as *const c_void,
                    size_of::<HPCON>(),
                    null_mut(),
                    null(),
                )
            };
            if updated == 0 {
                return Err(win32_spawn_error("UpdateProcThreadAttribute"));
            }
            Ok(list)
        }

        fn as_mut_ptr(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
            self.ptr
        }
    }

    impl Drop for ProcThreadAttrList {
        fn drop(&mut self) {
            unsafe {
                DeleteProcThreadAttributeList(self.ptr);
            }
        }
    }

    struct ActiveConsoleHandles {
        hpcon: Option<OwnedPseudoConsole>,
        process: Option<OwnedHandle>,
        job: Option<OwnedHandle>,
    }

    pub struct LocalPtyInstance {
        state: Arc<Mutex<ActiveConsoleHandles>>,
        write_tx: Option<mpsc::Sender<Vec<u8>>>,
        output_rx: Option<mpsc::Receiver<Vec<u8>>>,
        exit_rx: Option<oneshot::Receiver<PtyExitOutcome>>,
        reader_thread: Option<JoinHandle<()>>,
        writer_thread: Option<JoinHandle<()>>,
        wait_thread: Option<JoinHandle<()>>,
    }

    impl LocalPtyInstance {
        pub fn spawn(config: &LocalSpawnConfig) -> Result<Self, AppError> {
            let (input_read, input_write) = create_anonymous_pipe()?;
            let (output_read, output_write) = create_anonymous_pipe()?;

            let size = COORD {
                X: i16::try_from(config.columns).unwrap_or(80),
                Y: i16::try_from(config.rows).unwrap_or(24),
            };
            let mut hpcon: HPCON = 0;
            let hr = unsafe {
                CreatePseudoConsole(size, input_read.raw(), output_write.raw(), 0, &mut hpcon)
            };
            if hr != S_OK || hpcon == 0 {
                return Err(AppError::local_pty(
                    "LOCAL-PTY-SPAWN-FAILED",
                    "无法创建 Windows ConPTY 伪终端",
                    format!("CreatePseudoConsole failed with HRESULT 0x{hr:08x}"),
                    true,
                ));
            }
            let owned_hpcon = OwnedPseudoConsole(hpcon);

            // Close parent copies of the ConPTY-side pipe ends immediately so EOF propagates cleanly.
            drop(input_read);
            drop(output_write);

            let job = create_kill_on_close_job()?;
            let mut attr_list = ProcThreadAttrList::with_pseudo_console(owned_hpcon.raw())?;

            let app_name_wide = to_wide_null(config.executable.as_os_str());
            let mut cmdline_wide =
                build_windows_command_line(&config.executable.display().to_string(), &config.args);
            let env_block = build_unicode_env_block(&config.env);
            let working_dir = config
                .working_directory
                .clone()
                .or_else(|| env::var_os("USERPROFILE").map(PathBuf::from))
                .filter(|path| path.is_dir());
            let working_dir_wide = working_dir
                .as_ref()
                .map(|path| to_wide_null(path.as_os_str()));

            let mut startup_info: STARTUPINFOEXW = unsafe { zeroed() };
            startup_info.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
            startup_info.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
            startup_info.StartupInfo.hStdInput = INVALID_HANDLE_VALUE;
            startup_info.StartupInfo.hStdOutput = INVALID_HANDLE_VALUE;
            startup_info.StartupInfo.hStdError = INVALID_HANDLE_VALUE;
            startup_info.lpAttributeList = attr_list.as_mut_ptr();
            let mut process_info: PROCESS_INFORMATION = unsafe { zeroed() };

            let created = unsafe {
                CreateProcessW(
                    app_name_wide.as_ptr(),
                    cmdline_wide.as_mut_ptr(),
                    null(),
                    null(),
                    0,
                    EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT | CREATE_SUSPENDED,
                    env_block.as_ptr() as *const c_void,
                    working_dir_wide
                        .as_ref()
                        .map_or(null(), |wide| wide.as_ptr()),
                    &startup_info.StartupInfo,
                    &mut process_info,
                )
            };
            if created == 0 {
                return Err(win32_spawn_error("CreateProcessW"));
            }

            let process_handle = OwnedHandle::new(process_info.hProcess)
                .ok_or_else(|| win32_spawn_error("CreateProcessW(hProcess)"))?;
            let thread_handle = OwnedHandle::new(process_info.hThread)
                .ok_or_else(|| win32_spawn_error("CreateProcessW(hThread)"))?;

            let assigned = unsafe { AssignProcessToJobObject(job.raw(), process_handle.raw()) };
            if assigned == 0 {
                let err = unsafe { GetLastError() };
                log::warn!("AssignProcessToJobObject returned error {err}; falling back to TerminateProcess on shutdown");
            }

            let resumed = unsafe { ResumeThread(thread_handle.raw()) };
            if resumed == u32::MAX {
                let _ = unsafe { TerminateProcess(process_handle.raw(), 1) };
                return Err(win32_spawn_error("ResumeThread"));
            }
            drop(thread_handle);

            let wait_handle = duplicate_handle(&process_handle)?;

            let (output_tx, output_rx) = mpsc::channel::<Vec<u8>>(64);
            let reader_thread = std::thread::Builder::new()
                .name("terminalt-pty-read".to_owned())
                .spawn(move || read_pipe_loop(output_read, output_tx))
                .map_err(|error| {
                    AppError::local_pty(
                        "LOCAL-PTY-SPAWN-FAILED",
                        "无法启动本地终端读取线程",
                        error.to_string(),
                        true,
                    )
                })?;

            let (write_tx, write_rx) = mpsc::channel::<Vec<u8>>(128);
            let writer_thread = std::thread::Builder::new()
                .name("terminalt-pty-write".to_owned())
                .spawn(move || write_pipe_loop(input_write, write_rx))
                .map_err(|error| {
                    AppError::local_pty(
                        "LOCAL-PTY-SPAWN-FAILED",
                        "无法启动本地终端写入线程",
                        error.to_string(),
                        true,
                    )
                })?;

            let (exit_tx, exit_rx) = oneshot::channel::<PtyExitOutcome>();
            let wait_thread = std::thread::Builder::new()
                .name("terminalt-pty-wait".to_owned())
                .spawn(move || {
                    let _ = unsafe { WaitForSingleObject(wait_handle.raw(), u32::MAX) };
                    let mut exit_code: u32 = 0;
                    let has_code =
                        unsafe { GetExitCodeProcess(wait_handle.raw(), &mut exit_code) } != 0;
                    let _ = exit_tx.send(PtyExitOutcome {
                        exit_code: has_code
                            .then_some(exit_code)
                            .filter(|&code| code != STILL_ACTIVE as u32),
                        timed_out: false,
                    });
                })
                .map_err(|error| {
                    AppError::local_pty(
                        "LOCAL-PTY-SPAWN-FAILED",
                        "无法启动本地终端退出监听线程",
                        error.to_string(),
                        true,
                    )
                })?;

            Ok(Self {
                state: Arc::new(Mutex::new(ActiveConsoleHandles {
                    hpcon: Some(owned_hpcon),
                    process: Some(process_handle),
                    job: Some(job),
                })),
                write_tx: Some(write_tx),
                output_rx: Some(output_rx),
                exit_rx: Some(exit_rx),
                reader_thread: Some(reader_thread),
                writer_thread: Some(writer_thread),
                wait_thread: Some(wait_thread),
            })
        }

        pub fn take_output_rx(&mut self) -> mpsc::Receiver<Vec<u8>> {
            self.output_rx.take().unwrap_or_else(|| mpsc::channel(1).1)
        }

        pub fn take_exit_rx(&mut self) -> oneshot::Receiver<PtyExitOutcome> {
            self.exit_rx.take().unwrap_or_else(|| oneshot::channel().1)
        }

        pub async fn send_input(&self, data: Vec<u8>) -> Result<(), AppError> {
            let Some(tx) = self.write_tx.as_ref() else {
                return Err(AppError::local_pty(
                    "LOCAL-PTY-IO-FAILED",
                    "本地终端输入通道已关闭",
                    "local PTY writer channel missing",
                    false,
                ));
            };
            tx.send(data).await.map_err(|_| {
                AppError::local_pty(
                    "LOCAL-PTY-IO-FAILED",
                    "无法向本地终端写入输入",
                    "local PTY writer channel closed",
                    true,
                )
            })
        }

        pub fn resize(&self, columns: u16, rows: u16) -> Result<(), AppError> {
            let guard = self.state.lock().map_err(|_| {
                AppError::local_pty(
                    "LOCAL-PTY-IO-FAILED",
                    "本地终端状态锁定失败",
                    "local PTY handle lock poisoned",
                    true,
                )
            })?;
            let Some(hpcon) = guard.hpcon.as_ref() else {
                return Ok(());
            };
            let size = COORD {
                X: i16::try_from(columns).unwrap_or(80),
                Y: i16::try_from(rows).unwrap_or(24),
            };
            let hr = unsafe { ResizePseudoConsole(hpcon.raw(), size) };
            if hr != S_OK {
                return Err(AppError::local_pty(
                    "LOCAL-PTY-IO-FAILED",
                    "无法调整本地终端尺寸",
                    format!("ResizePseudoConsole failed with HRESULT 0x{hr:08x}"),
                    true,
                ));
            }
            Ok(())
        }

        pub fn close(mut self) -> PtyExitOutcome {
            self.write_tx.take();
            let (hpcon, process, job) = {
                match self.state.lock() {
                    Ok(mut guard) => (guard.hpcon.take(), guard.process.take(), guard.job.take()),
                    Err(_) => (None, None, None),
                }
            };

            // Closing the pseudo console signals the child and closes the output pipe.
            drop(hpcon);

            let mut timed_out = false;
            let mut exit_code = None;

            if let Some(ref process_handle) = process {
                let wait = unsafe { WaitForSingleObject(process_handle.raw(), 250) };
                if wait == WAIT_TIMEOUT {
                    if let Some(ref job_handle) = job {
                        let _ = unsafe { TerminateJobObject(job_handle.raw(), 1) };
                    }
                    let _ = unsafe { TerminateProcess(process_handle.raw(), 1) };
                    let second_wait = unsafe { WaitForSingleObject(process_handle.raw(), 250) };
                    if second_wait != WAIT_OBJECT_0 {
                        timed_out = true;
                    }
                }
                let mut code: u32 = 0;
                if unsafe { GetExitCodeProcess(process_handle.raw(), &mut code) } != 0
                    && code != STILL_ACTIVE as u32
                {
                    exit_code = Some(code);
                }
            }

            drop(job);
            drop(process);

            if let Some(handle) = self.writer_thread.take() {
                let _ = handle.join();
            }
            if let Some(handle) = self.reader_thread.take() {
                let _ = handle.join();
            }
            if let Some(handle) = self.wait_thread.take() {
                let _ = handle.join();
            }

            PtyExitOutcome {
                exit_code,
                timed_out,
            }
        }
    }

    impl Drop for LocalPtyInstance {
        fn drop(&mut self) {
            self.write_tx.take();
            if let Ok(mut guard) = self.state.lock() {
                let hpcon = guard.hpcon.take();
                let process = guard.process.take();
                let job = guard.job.take();
                drop(hpcon);
                if let Some(ref process_handle) = process {
                    if unsafe { WaitForSingleObject(process_handle.raw(), 50) } == WAIT_TIMEOUT {
                        if let Some(ref job_handle) = job {
                            let _ = unsafe { TerminateJobObject(job_handle.raw(), 1) };
                        }
                        let _ = unsafe { TerminateProcess(process_handle.raw(), 1) };
                    }
                }
                drop(job);
                drop(process);
            }
        }
    }

    fn create_anonymous_pipe() -> Result<(OwnedHandle, OwnedHandle), AppError> {
        let mut read_handle: HANDLE = null_mut();
        let mut write_handle: HANDLE = null_mut();
        let created = unsafe { CreatePipe(&mut read_handle, &mut write_handle, null(), 0) };
        if created == 0 {
            return Err(win32_spawn_error("CreatePipe"));
        }
        let read =
            OwnedHandle::new(read_handle).ok_or_else(|| win32_spawn_error("CreatePipe(r)"))?;
        let write =
            OwnedHandle::new(write_handle).ok_or_else(|| win32_spawn_error("CreatePipe(w)"))?;
        Ok((read, write))
    }

    fn create_kill_on_close_job() -> Result<OwnedHandle, AppError> {
        let raw = unsafe { CreateJobObjectW(null(), null()) };
        let job = OwnedHandle::new(raw).ok_or_else(|| win32_spawn_error("CreateJobObjectW"))?;
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { zeroed() };
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let ok = unsafe {
            SetInformationJobObject(
                job.raw(),
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const c_void,
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        };
        if ok == 0 {
            return Err(win32_spawn_error("SetInformationJobObject"));
        }
        Ok(job)
    }

    fn duplicate_handle(source: &OwnedHandle) -> Result<OwnedHandle, AppError> {
        let mut target: HANDLE = null_mut();
        let current = unsafe { GetCurrentProcess() };
        let ok = unsafe {
            DuplicateHandle(
                current,
                source.raw(),
                current,
                &mut target,
                0,
                0,
                DUPLICATE_SAME_ACCESS,
            )
        };
        if ok == 0 {
            return Err(win32_spawn_error("DuplicateHandle"));
        }
        OwnedHandle::new(target).ok_or_else(|| win32_spawn_error("DuplicateHandle(target)"))
    }

    fn read_pipe_loop(output_read: OwnedHandle, output_tx: mpsc::Sender<Vec<u8>>) {
        let mut buffer = vec![0u8; 16 * 1024];
        let mut receiver_closed = false;
        loop {
            let mut bytes_read: u32 = 0;
            let ok = unsafe {
                ReadFile(
                    output_read.raw(),
                    buffer.as_mut_ptr(),
                    buffer.len() as u32,
                    &mut bytes_read,
                    null_mut(),
                )
            };
            if ok == 0 || bytes_read == 0 {
                break;
            }
            if !receiver_closed
                && output_tx
                    .blocking_send(buffer[..bytes_read as usize].to_vec())
                    .is_err()
            {
                // Keep draining until pipe closes so ClosePseudoConsole cannot deadlock.
                receiver_closed = true;
            }
        }
    }

    fn write_pipe_loop(input_write: OwnedHandle, mut write_rx: mpsc::Receiver<Vec<u8>>) {
        while let Some(chunk) = write_rx.blocking_recv() {
            let mut offset = 0usize;
            while offset < chunk.len() {
                let mut written: u32 = 0;
                let remaining = &chunk[offset..];
                let to_write = u32::try_from(remaining.len()).unwrap_or(u32::MAX);
                let ok = unsafe {
                    WriteFile(
                        input_write.raw(),
                        remaining.as_ptr(),
                        to_write,
                        &mut written,
                        null_mut(),
                    )
                };
                if ok == 0 || written == 0 {
                    return;
                }
                offset += written as usize;
            }
        }
    }

    fn to_wide_null(value: &std::ffi::OsStr) -> Vec<u16> {
        value.encode_wide().chain(std::iter::once(0)).collect()
    }

    fn win32_spawn_error(api: &'static str) -> AppError {
        let code = unsafe { GetLastError() };
        AppError::local_pty(
            "LOCAL-PTY-SPAWN-FAILED",
            "无法启动本地终端进程",
            format!("{api} failed with Win32 error {code}"),
            true,
        )
    }

    pub fn build_windows_command_line(executable: &str, args: &[String]) -> Vec<u16> {
        let mut command_line = String::new();
        append_quoted_arg(&mut command_line, executable);
        for arg in args {
            command_line.push(' ');
            append_quoted_arg(&mut command_line, arg);
        }
        command_line
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect()
    }

    fn append_quoted_arg(out: &mut String, arg: &str) {
        let needs_quotes =
            arg.is_empty() || arg.chars().any(|ch| ch == ' ' || ch == '\t' || ch == '"');
        if !needs_quotes {
            out.push_str(arg);
            return;
        }
        out.push('"');
        let mut backslashes = 0usize;
        for ch in arg.chars() {
            match ch {
                '\\' => backslashes += 1,
                '"' => {
                    out.push_str(&"\\".repeat(backslashes * 2 + 1));
                    out.push('"');
                    backslashes = 0;
                }
                _ => {
                    if backslashes > 0 {
                        out.push_str(&"\\".repeat(backslashes));
                        backslashes = 0;
                    }
                    out.push(ch);
                }
            }
        }
        if backslashes > 0 {
            out.push_str(&"\\".repeat(backslashes * 2));
        }
        out.push('"');
    }

    pub fn build_unicode_env_block(overrides: &[LocalEnvEntry]) -> Vec<u16> {
        let mut merged: BTreeMap<String, (String, String)> = BTreeMap::new();
        for (key, value) in env::vars() {
            if !key.is_empty() && !key.contains('=') {
                merged.insert(key.to_ascii_lowercase(), (key, value));
            }
        }
        merged
            .entry("term".to_owned())
            .or_insert_with(|| ("TERM".to_owned(), "xterm-256color".to_owned()));
        merged
            .entry("colorterm".to_owned())
            .or_insert_with(|| ("COLORTERM".to_owned(), "truecolor".to_owned()));

        for entry in overrides {
            merged.insert(
                entry.key.to_ascii_lowercase(),
                (entry.key.clone(), entry.value.clone()),
            );
        }

        let mut block = Vec::new();
        for (_, (key, value)) in merged {
            block.extend(key.encode_utf16());
            block.push(b'=' as u16);
            block.extend(value.encode_utf16());
            block.push(0);
        }
        block.push(0);
        block
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_wsl_utf16_le_and_utf8_outputs() {
        let mut utf16 = vec![0xFF, 0xFE];
        for unit in "Ubuntu-24.04\r\ndocker-desktop\r\nAlpine\r\n".encode_utf16() {
            utf16.extend_from_slice(&unit.to_le_bytes());
        }
        assert_eq!(
            parse_wsl_list_output(&utf16),
            vec!["Ubuntu-24.04", "Alpine"]
        );

        let utf8 = b"Debian\ndocker-desktop-data\n\n";
        assert_eq!(parse_wsl_list_output(utf8), vec!["Debian"]);
    }

    #[test]
    fn profile_store_validates_crud_and_rejects_future_schema() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("local-profiles.json");
        let store = LocalProfileStore::new(path.clone());

        let initial = store.load().unwrap();
        assert_eq!(initial.schema_version, 1);
        assert!(initial.profiles.is_empty());

        let invalid_name = store
            .save_profile(SaveLocalProfileRequest {
                id: None,
                name: "   ".to_owned(),
                shell_kind: LocalShellKind::Cmd,
                executable: "cmd.exe".to_owned(),
                args: Vec::new(),
                working_directory: None,
                env: Vec::new(),
            })
            .unwrap_err();
        assert_eq!(invalid_name.code, "LOCAL-PTY-INVALID-CONFIG");

        let missing_shell = store
            .save_profile(SaveLocalProfileRequest {
                id: None,
                name: "Missing".to_owned(),
                shell_kind: LocalShellKind::Custom,
                executable: r"C:\definitely-missing-terminalt-shell.exe".to_owned(),
                args: Vec::new(),
                working_directory: None,
                env: Vec::new(),
            })
            .unwrap_err();
        assert_eq!(missing_shell.code, "LOCAL-PTY-SHELL-NOT-FOUND");

        #[cfg(windows)]
        {
            let saved = store
                .save_profile(SaveLocalProfileRequest {
                    id: None,
                    name: "Work CMD".to_owned(),
                    shell_kind: LocalShellKind::Cmd,
                    executable: "cmd.exe".to_owned(),
                    args: vec!["/K".to_owned()],
                    working_directory: Some(dir.path().display().to_string()),
                    env: vec![LocalEnvEntry {
                        key: "TERMINALT_PROFILE".to_owned(),
                        value: "work".to_owned(),
                    }],
                })
                .unwrap();
            let snapshot = store.set_default_profile(Some(saved.id.clone())).unwrap();
            assert_eq!(
                snapshot.default_profile_id.as_deref(),
                Some(saved.id.as_str())
            );
            assert_eq!(store.find_profile(&saved.id).unwrap().name, "Work CMD");

            store.delete_profile(&saved.id).unwrap();
            assert_eq!(
                store.find_profile(&saved.id).unwrap_err().code,
                "LOCAL-PTY-PROFILE-NOT-FOUND"
            );
            assert!(store.load().unwrap().default_profile_id.is_none());
        }

        let future = br#"{"schemaVersion":99,"defaultProfileId":null,"profiles":[]}"#;
        fs::write(&path, future).unwrap();
        assert_eq!(store.load().unwrap_err().code, "LOCAL-PTY-STORAGE-FAILED");
        assert_eq!(fs::read(&path).unwrap(), future);
    }

    #[cfg(windows)]
    #[test]
    fn windows_command_line_and_env_block_preserve_quoting_and_overrides() {
        let wide_cmd = win_conpty::build_windows_command_line(
            r"C:\Program Files\PowerShell\7\pwsh.exe",
            &["-NoLogo".to_owned(), r#"a "quoted" arg\"#.to_owned()],
        );
        let decoded_cmd = String::from_utf16_lossy(&wide_cmd[..wide_cmd.len() - 1]);
        assert_eq!(
            decoded_cmd,
            r#""C:\Program Files\PowerShell\7\pwsh.exe" -NoLogo "a \"quoted\" arg\\""#
        );

        let block = win_conpty::build_unicode_env_block(&[LocalEnvEntry {
            key: "TERMINALT_TEST_VAR".to_owned(),
            value: "value-123".to_owned(),
        }]);
        assert!(block.ends_with(&[0, 0]));
        let decoded_env = String::from_utf16_lossy(&block);
        assert!(decoded_env.to_ascii_lowercase().contains("term="));
        assert!(decoded_env.to_ascii_lowercase().contains("colorterm="));
        assert!(decoded_env.contains("TERMINALT_TEST_VAR=value-123\0"));
    }

    #[cfg(windows)]
    #[test]
    fn detect_local_shells_finds_cmd_and_powershell() {
        let shells = detect_local_shells();
        assert!(shells
            .iter()
            .any(|shell| shell.shell_kind == LocalShellKind::Cmd));
        assert!(shells
            .iter()
            .any(|shell| shell.shell_kind == LocalShellKind::Powershell));
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn conpty_cmd_echo_and_exit_code() {
        let cmd = resolve_executable("cmd.exe").unwrap();
        let mut pty = win_conpty::LocalPtyInstance::spawn(&LocalSpawnConfig {
            title: "cmd".to_owned(),
            profile_id: None,
            shell_kind: LocalShellKind::Cmd,
            executable: cmd,
            args: vec!["/Q".to_owned()],
            working_directory: None,
            env: Vec::new(),
            columns: 80,
            rows: 24,
        })
        .unwrap();

        let mut output_rx = pty.take_output_rx();
        let mut exit_rx = pty.take_exit_rx();
        pty.send_input(b"echo TERMINALT_PTY_OK\r\nexit 7\r\n".to_vec())
            .await
            .unwrap();

        let mut collected = Vec::new();
        let deadline = time::Instant::now() + Duration::from_secs(5);
        let mut exit_outcome = None;
        while time::Instant::now() < deadline {
            tokio::select! {
                chunk = output_rx.recv(), if !output_rx.is_closed() => {
                    if let Some(bytes) = chunk {
                        collected.extend_from_slice(&bytes);
                    }
                }
                exit = &mut exit_rx, if exit_outcome.is_none() => {
                    exit_outcome = exit.ok();
                    // Drain briefly for trailing output
                    for _ in 0..8 {
                        if let Ok(Some(bytes)) = time::timeout(Duration::from_millis(25), output_rx.recv()).await {
                            collected.extend_from_slice(&bytes);
                        } else {
                            break;
                        }
                    }
                    break;
                }
                _ = time::sleep(Duration::from_millis(20)) => {}
            }
        }
        let close_outcome = pty.close();
        let text = String::from_utf8_lossy(&collected);
        assert!(
            text.contains("TERMINALT_PTY_OK"),
            "expected echoed marker in ConPTY output, got: {text:?}"
        );
        assert_eq!(
            exit_outcome
                .and_then(|o| o.exit_code)
                .or(close_outcome.exit_code),
            Some(7)
        );
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn conpty_utf8_resize_and_ctrl_c_interrupt() {
        let cmd = resolve_executable("cmd.exe").unwrap();
        let mut pty = win_conpty::LocalPtyInstance::spawn(&LocalSpawnConfig {
            title: "cmd-utf8".to_owned(),
            profile_id: None,
            shell_kind: LocalShellKind::Cmd,
            executable: cmd,
            args: vec!["/Q".to_owned()],
            working_directory: None,
            env: Vec::new(),
            columns: 80,
            rows: 24,
        })
        .unwrap();

        let mut output_rx = pty.take_output_rx();
        pty.resize(120, 36).unwrap();
        pty.send_input("chcp 65001 >nul & echo 中文-CONPTY\r\n".as_bytes().to_vec())
            .await
            .unwrap();

        let mut collected = Vec::new();
        let deadline = time::Instant::now() + Duration::from_secs(5);
        while time::Instant::now() < deadline {
            if let Ok(Some(bytes)) =
                time::timeout(Duration::from_millis(100), output_rx.recv()).await
            {
                collected.extend_from_slice(&bytes);
                if String::from_utf8_lossy(&collected).contains("中文-CONPTY") {
                    break;
                }
            }
        }
        assert!(
            String::from_utf8_lossy(&collected).contains("中文-CONPTY"),
            "expected UTF-8 output"
        );

        // Start a long-running command, interrupt with Ctrl+C (0x03), then verify shell still responds.
        pty.send_input(b"ping -n 30 127.0.0.1 >nul\r\n".to_vec())
            .await
            .unwrap();
        time::sleep(Duration::from_millis(150)).await;
        pty.send_input(vec![0x03]).await.unwrap();
        time::sleep(Duration::from_millis(150)).await;
        pty.send_input(b"echo AFTER_CTRL_C\r\n".to_vec())
            .await
            .unwrap();

        let ctrl_c_deadline = time::Instant::now() + Duration::from_secs(5);
        while time::Instant::now() < ctrl_c_deadline {
            if let Ok(Some(bytes)) =
                time::timeout(Duration::from_millis(100), output_rx.recv()).await
            {
                collected.extend_from_slice(&bytes);
                if String::from_utf8_lossy(&collected).contains("AFTER_CTRL_C") {
                    break;
                }
            }
        }
        let text = String::from_utf8_lossy(&collected);
        assert!(
            text.contains("AFTER_CTRL_C"),
            "expected prompt recovery after Ctrl+C, got: {text:?}"
        );
        let outcome = pty.close();
        assert!(!outcome.timed_out);
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn conpty_50_consecutive_open_close_cycles_release_all_resources() {
        let cmd = resolve_executable("cmd.exe").unwrap();
        for _ in 0..50 {
            let pty = win_conpty::LocalPtyInstance::spawn(&LocalSpawnConfig {
                title: "cycle".to_owned(),
                profile_id: None,
                shell_kind: LocalShellKind::Cmd,
                executable: cmd.clone(),
                args: vec!["/Q".to_owned()],
                working_directory: None,
                env: Vec::new(),
                columns: 80,
                rows: 24,
            })
            .unwrap();
            let outcome = pty.close();
            assert!(!outcome.timed_out);
        }
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn conpty_concurrent_sessions_isolate_io() {
        let cmd = resolve_executable("cmd.exe").unwrap();
        let mut pty_a = win_conpty::LocalPtyInstance::spawn(&LocalSpawnConfig {
            title: "a".to_owned(),
            profile_id: None,
            shell_kind: LocalShellKind::Cmd,
            executable: cmd.clone(),
            args: vec!["/Q".to_owned()],
            working_directory: None,
            env: Vec::new(),
            columns: 80,
            rows: 24,
        })
        .unwrap();
        let mut pty_b = win_conpty::LocalPtyInstance::spawn(&LocalSpawnConfig {
            title: "b".to_owned(),
            profile_id: None,
            shell_kind: LocalShellKind::Cmd,
            executable: cmd,
            args: vec!["/Q".to_owned()],
            working_directory: None,
            env: Vec::new(),
            columns: 80,
            rows: 24,
        })
        .unwrap();

        let mut rx_a = pty_a.take_output_rx();
        let mut rx_b = pty_b.take_output_rx();
        pty_a
            .send_input(b"echo SESSION_ALPHA_ONLY\r\n".to_vec())
            .await
            .unwrap();
        pty_b
            .send_input(b"echo SESSION_BETA_ONLY\r\n".to_vec())
            .await
            .unwrap();

        let mut out_a = Vec::new();
        let mut out_b = Vec::new();
        let deadline = time::Instant::now() + Duration::from_secs(5);
        while time::Instant::now() < deadline {
            if let Ok(Some(bytes)) = time::timeout(Duration::from_millis(50), rx_a.recv()).await {
                out_a.extend_from_slice(&bytes);
            }
            if let Ok(Some(bytes)) = time::timeout(Duration::from_millis(50), rx_b.recv()).await {
                out_b.extend_from_slice(&bytes);
            }
            if String::from_utf8_lossy(&out_a).contains("SESSION_ALPHA_ONLY")
                && String::from_utf8_lossy(&out_b).contains("SESSION_BETA_ONLY")
            {
                break;
            }
        }
        let text_a = String::from_utf8_lossy(&out_a);
        let text_b = String::from_utf8_lossy(&out_b);
        assert!(text_a.contains("SESSION_ALPHA_ONLY"));
        assert!(!text_a.contains("SESSION_BETA_ONLY"));
        assert!(text_b.contains("SESSION_BETA_ONLY"));
        assert!(!text_b.contains("SESSION_ALPHA_ONLY"));

        let _ = pty_a.close();
        let _ = pty_b.close();
    }
}
