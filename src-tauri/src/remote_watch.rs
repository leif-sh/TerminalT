use std::{
    collections::HashMap,
    fs,
    future::Future,
    path::{Path, PathBuf},
    pin::Pin,
    sync::{Arc, Mutex},
    time::{Duration, SystemTime},
};

use chrono::{DateTime, Utc};
use sha2::{Digest, Sha256};
use tauri::{async_runtime::JoinHandle, AppHandle, Emitter, Manager};
use tokio::{
    sync::{mpsc, oneshot},
    time,
};
use uuid::Uuid;

use crate::{
    assets::atomic_write,
    error::AppError,
    models::{
        LocalDirectoryEntry, LocalDirectoryListing, LocalEntryKind, RemoteTextFile,
        RemoteWatchConflictAction, RemoteWatchEntry, RemoteWatchStatus, RemoteWatchStatusPayload,
    },
    session::SessionRegistry,
};

const REMOTE_WATCH_EVENT: &str = "remote-watch-status";
const MAX_LOCAL_LIST_ENTRIES: usize = 5_000;
const WATCH_POLL_INTERVAL: Duration = Duration::from_millis(400);

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

pub trait RemoteWatchHost: Send + Sync {
    fn read_remote_text<'a>(
        &'a self,
        session_id: &'a str,
        path: String,
    ) -> BoxFuture<'a, Result<RemoteTextFile, AppError>>;

    fn save_remote_text<'a>(
        &'a self,
        session_id: &'a str,
        path: String,
        content: String,
        expected_version: String,
        overwrite: bool,
    ) -> BoxFuture<'a, Result<RemoteTextFile, AppError>>;

    fn emit_status(&self, entry: RemoteWatchEntry);
}

pub struct TauriRemoteWatchHost {
    app: AppHandle,
}

impl TauriRemoteWatchHost {
    pub fn new(app: AppHandle) -> Self {
        Self { app }
    }
}

impl RemoteWatchHost for TauriRemoteWatchHost {
    fn read_remote_text<'a>(
        &'a self,
        session_id: &'a str,
        path: String,
    ) -> BoxFuture<'a, Result<RemoteTextFile, AppError>> {
        Box::pin(async move {
            self.app
                .state::<SessionRegistry>()
                .read_remote_text(session_id, path)
                .await
        })
    }

    fn save_remote_text<'a>(
        &'a self,
        session_id: &'a str,
        path: String,
        content: String,
        expected_version: String,
        overwrite: bool,
    ) -> BoxFuture<'a, Result<RemoteTextFile, AppError>> {
        Box::pin(async move {
            self.app
                .state::<SessionRegistry>()
                .save_remote_text(session_id, path, content, expected_version, overwrite)
                .await
        })
    }

    fn emit_status(&self, entry: RemoteWatchEntry) {
        let _ = self
            .app
            .emit(REMOTE_WATCH_EVENT, RemoteWatchStatusPayload { entry });
    }
}

pub async fn list_local_directory(
    path: Option<String>,
    fallback_dir: Option<PathBuf>,
) -> Result<LocalDirectoryListing, AppError> {
    tauri::async_runtime::spawn_blocking(move || list_local_directory_sync(path, fallback_dir))
        .await
        .map_err(|error| {
            AppError::sftp(
                "LOCAL-READ-FAILED",
                "本地目录读取任务失败",
                error.to_string(),
            )
        })?
}

fn list_local_directory_sync(
    path: Option<String>,
    fallback_dir: Option<PathBuf>,
) -> Result<LocalDirectoryListing, AppError> {
    if let Some(raw) = &path {
        if raw.len() > 4096 || raw.contains('\0') {
            return Err(AppError::validation("本地路径无效或超过长度限制"));
        }
        if raw.is_empty() {
            return list_local_roots();
        }
    }

    let resolved = match path.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
        Some(raw) => PathBuf::from(raw),
        None => default_local_directory(fallback_dir),
    };

    if !resolved.is_dir() {
        return Err(AppError::sftp(
            "LOCAL-READ-FAILED",
            "本地目录不存在或无法访问",
            resolved.display().to_string(),
        ));
    }

    let canonical = fs::canonicalize(&resolved).unwrap_or(resolved);
    let display_path = clean_windows_path(&canonical);
    let read_dir = fs::read_dir(&canonical).map_err(|error| {
        AppError::sftp(
            "LOCAL-READ-FAILED",
            "无法读取本地目录",
            format!("{}: {error}", canonical.display()),
        )
    })?;

    let mut entries = Vec::new();
    let mut truncated = false;
    for item in read_dir {
        let Ok(entry) = item else { continue };
        if entries.len() >= MAX_LOCAL_LIST_ENTRIES {
            truncated = true;
            break;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        let entry_path = clean_windows_path(&entry.path());
        let Ok(metadata) = entry.metadata() else {
            entries.push(LocalDirectoryEntry {
                name,
                path: entry_path,
                kind: LocalEntryKind::Other,
                size: 0,
                modified_at: None,
            });
            continue;
        };
        let file_type = metadata.file_type();
        let kind = if file_type.is_symlink() {
            LocalEntryKind::Symlink
        } else if file_type.is_dir() {
            LocalEntryKind::Directory
        } else if file_type.is_file() {
            LocalEntryKind::File
        } else {
            LocalEntryKind::Other
        };
        let modified_at = metadata
            .modified()
            .ok()
            .map(|ts| DateTime::<Utc>::from(ts).to_rfc3339());
        entries.push(LocalDirectoryEntry {
            name,
            path: entry_path,
            kind,
            size: if kind == LocalEntryKind::Directory {
                0
            } else {
                metadata.len()
            },
            modified_at,
        });
    }

    entries.sort_by(|left, right| {
        let left_dir = left.kind == LocalEntryKind::Directory;
        let right_dir = right.kind == LocalEntryKind::Directory;
        right_dir
            .cmp(&left_dir)
            .then_with(|| left.name.to_lowercase().cmp(&right.name.to_lowercase()))
    });

    let parent_path = local_parent_path(&canonical, &display_path);
    Ok(LocalDirectoryListing {
        path: display_path,
        parent_path,
        entries,
        truncated,
    })
}

#[cfg(windows)]
fn list_local_roots() -> Result<LocalDirectoryListing, AppError> {
    let mut entries = Vec::new();
    for letter in b'A'..=b'Z' {
        let drive = format!("{}:\\", letter as char);
        let path = PathBuf::from(&drive);
        if path.exists() {
            entries.push(LocalDirectoryEntry {
                name: drive.clone(),
                path: drive,
                kind: LocalEntryKind::Directory,
                size: 0,
                modified_at: None,
            });
        }
    }
    Ok(LocalDirectoryListing {
        path: String::new(),
        parent_path: None,
        entries,
        truncated: false,
    })
}

#[cfg(not(windows))]
fn list_local_roots() -> Result<LocalDirectoryListing, AppError> {
    list_local_directory_sync(Some("/".to_owned()), None)
}

fn local_parent_path(canonical: &Path, display: &str) -> Option<String> {
    let clean = clean_windows_path(canonical);
    let clean_path = Path::new(&clean);
    if let Some(parent) = clean_path.parent() {
        let parent_str = clean_windows_path(parent);
        if !parent_str.is_empty() && parent_str != display {
            return Some(parent_str);
        }
    }
    #[cfg(windows)]
    {
        if clean.len() == 3 && clean.ends_with(":\\") {
            return Some(String::new());
        }
    }
    None
}

fn clean_windows_path(path: &Path) -> String {
    let raw = path.display().to_string();
    if let Some(stripped) = raw.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{stripped}")
    } else if let Some(stripped) = raw.strip_prefix(r"\\?\") {
        stripped.to_owned()
    } else {
        raw
    }
}

fn default_local_directory(fallback_dir: Option<PathBuf>) -> PathBuf {
    if let Some(dir) = fallback_dir.filter(|p| p.is_dir()) {
        return dir;
    }
    for key in ["USERPROFILE", "HOME"] {
        if let Some(val) = std::env::var_os(key) {
            let candidate = PathBuf::from(val);
            if candidate.is_dir() {
                return candidate;
            }
        }
    }
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

pub async fn create_local_directory(parent_path: String, name: String) -> Result<(), AppError> {
    let trimmed_parent = parent_path.trim().to_owned();
    let trimmed_name = name.trim().to_owned();
    if trimmed_parent.is_empty() || trimmed_parent.len() > 4096 || trimmed_parent.contains('\0') {
        return Err(AppError::validation("本地父目录路径无效"));
    }
    if trimmed_name.is_empty()
        || trimmed_name == "."
        || trimmed_name == ".."
        || trimmed_name.len() > 255
        || trimmed_name.contains(['/', '\\', ':', '\0', '*', '?', '"', '<', '>', '|'])
        || is_windows_reserved_name(&trimmed_name)
    {
        return Err(AppError::validation("本地文件夹名称无效"));
    }
    tauri::async_runtime::spawn_blocking(move || {
        let parent = PathBuf::from(&trimmed_parent);
        if !parent.is_dir() {
            return Err(AppError::sftp(
                "LOCAL-WRITE-FAILED",
                "本地父目录不存在",
                trimmed_parent,
            ));
        }
        let target = parent.join(&trimmed_name);
        if target.exists() {
            return Err(AppError::sftp(
                "SFTP-TARGET-EXISTS",
                "本地同名文件或目录已存在",
                target.display().to_string(),
            ));
        }
        fs::create_dir(&target).map_err(|error| {
            AppError::sftp(
                "LOCAL-WRITE-FAILED",
                "无法创建本地目录",
                format!("{}: {error}", target.display()),
            )
        })
    })
    .await
    .map_err(|error| {
        AppError::sftp(
            "LOCAL-WRITE-FAILED",
            "创建本地目录任务失败",
            error.to_string(),
        )
    })?
}

enum WatchCommand {
    ResolveConflict {
        action: RemoteWatchConflictAction,
        reply: oneshot::Sender<Result<RemoteWatchEntry, AppError>>,
    },
}

struct ActiveWatch {
    entry: RemoteWatchEntry,
    commands: mpsc::Sender<WatchCommand>,
    cancel: Option<oneshot::Sender<()>>,
    task: JoinHandle<()>,
    temp_dir: PathBuf,
}

pub struct RemoteWatchRegistry {
    run_dir: PathBuf,
    watches: Arc<Mutex<HashMap<String, ActiveWatch>>>,
}

impl RemoteWatchRegistry {
    pub fn new(base_dir: PathBuf) -> Self {
        sweep_stale_run_dirs(&base_dir);
        let run_dir = base_dir.join(format!("run-{}", Uuid::new_v4()));
        if let Err(error) = fs::create_dir_all(&run_dir) {
            log::warn!("failed to create remote edit temp run directory: {error}");
        }
        Self {
            run_dir,
            watches: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub async fn open_in_external_editor(
        &self,
        host: Arc<dyn RemoteWatchHost>,
        session_id: String,
        remote_path: String,
        editor_command: String,
        launch_editor: bool,
    ) -> Result<RemoteWatchEntry, AppError> {
        let remote_path = remote_path.trim().to_owned();
        if !remote_path.starts_with('/') || remote_path.len() > 4096 || remote_path.contains('\0') {
            return Err(AppError::sftp_watch(
                "SFTP-WATCH-TEMP-FAILED",
                "远端文件路径无效",
                remote_path,
                false,
            ));
        }

        if let Some(existing) = self.find_existing(&session_id, &remote_path)? {
            if launch_editor {
                let local_path = PathBuf::from(&existing.local_path);
                let cmd = editor_command.clone();
                tauri::async_runtime::spawn_blocking(move || {
                    spawn_external_editor(&cmd, &local_path)
                })
                .await
                .map_err(|error| {
                    AppError::sftp_watch(
                        "SFTP-WATCH-LAUNCH-FAILED",
                        "启动外部编辑器失败",
                        error.to_string(),
                        true,
                    )
                })??;
            }
            return Ok(existing);
        }

        let file = host
            .read_remote_text(&session_id, remote_path.clone())
            .await?;
        if file.read_only || file.truncated {
            return Err(AppError::sftp_watch(
                "SFTP-WATCH-TEMP-FAILED",
                "文件超过 1 MiB 编辑上限，仅支持内置只读预览",
                format!("size={}", file.total_size),
                false,
            ));
        }

        let watch_id = Uuid::new_v4().to_string();
        let watch_dir = self.run_dir.join(&watch_id);
        let filename = sanitize_temp_filename(&remote_path);
        let local_path = watch_dir.join(&filename);
        let content_bytes = file.content.as_bytes().to_vec();
        let initial_hash = sha256_bytes(&content_bytes);

        let write_dir = watch_dir.clone();
        let write_path = local_path.clone();
        let bytes_for_write = content_bytes;
        tauri::async_runtime::spawn_blocking(move || -> Result<(), AppError> {
            fs::create_dir_all(&write_dir).map_err(|error| {
                AppError::sftp_watch(
                    "SFTP-WATCH-TEMP-FAILED",
                    "无法创建外部编辑临时目录",
                    error.to_string(),
                    true,
                )
            })?;
            atomic_write(&write_path, &bytes_for_write).map_err(|error| {
                AppError::sftp_watch(
                    "SFTP-WATCH-TEMP-FAILED",
                    "无法写入外部编辑临时文件",
                    error.technical_details.unwrap_or(error.message),
                    true,
                )
            })
        })
        .await
        .map_err(|error| {
            AppError::sftp_watch(
                "SFTP-WATCH-TEMP-FAILED",
                "临时文件初始化任务失败",
                error.to_string(),
                true,
            )
        })??;

        if launch_editor {
            let launch_path = local_path.clone();
            let launch_cmd = editor_command.clone();
            if let Err(error) = tauri::async_runtime::spawn_blocking(move || {
                spawn_external_editor(&launch_cmd, &launch_path)
            })
            .await
            .map_err(|error| {
                AppError::sftp_watch(
                    "SFTP-WATCH-LAUNCH-FAILED",
                    "无法启动外部编辑器",
                    error.to_string(),
                    true,
                )
            })? {
                let _ = fs::remove_dir_all(&watch_dir);
                return Err(error);
            }
        }

        let entry = RemoteWatchEntry {
            watch_id: watch_id.clone(),
            session_id: session_id.clone(),
            remote_path: remote_path.clone(),
            local_path: clean_windows_path(&local_path),
            status: RemoteWatchStatus::Watching,
            last_synced_at: None,
            error_code: None,
            message: Some("正在监听本地临时文件保存".to_owned()),
        };

        let (cmd_tx, cmd_rx) = mpsc::channel(8);
        let (cancel_tx, cancel_rx) = oneshot::channel();
        let watches = Arc::clone(&self.watches);
        let task = tauri::async_runtime::spawn(run_watch_loop(
            host.clone(),
            watches,
            entry.clone(),
            local_path,
            file.version,
            initial_hash,
            cmd_rx,
            cancel_rx,
        ));

        {
            let mut guard = self.lock()?;
            guard.insert(
                watch_id,
                ActiveWatch {
                    entry: entry.clone(),
                    commands: cmd_tx,
                    cancel: Some(cancel_tx),
                    task,
                    temp_dir: watch_dir,
                },
            );
        }
        host.emit_status(entry.clone());
        Ok(entry)
    }

    pub fn list(&self, session_id: Option<&str>) -> Result<Vec<RemoteWatchEntry>, AppError> {
        let guard = self.lock()?;
        let mut entries = guard
            .values()
            .filter(|watch| session_id.map_or(true, |id| watch.entry.session_id == id))
            .map(|watch| watch.entry.clone())
            .collect::<Vec<_>>();
        entries.sort_by(|a, b| a.remote_path.cmp(&b.remote_path));
        Ok(entries)
    }

    pub async fn resolve_conflict(
        &self,
        watch_id: &str,
        action: RemoteWatchConflictAction,
    ) -> Result<RemoteWatchEntry, AppError> {
        let sender = {
            let guard = self.lock()?;
            guard
                .get(watch_id)
                .map(|watch| watch.commands.clone())
                .ok_or_else(|| watch_not_found(watch_id))?
        };
        let (reply_tx, reply_rx) = oneshot::channel();
        sender
            .send(WatchCommand::ResolveConflict {
                action,
                reply: reply_tx,
            })
            .await
            .map_err(|_| watch_not_found(watch_id))?;
        reply_rx.await.map_err(|_| watch_not_found(watch_id))?
    }

    pub async fn close_watch(
        &self,
        host: Option<&Arc<dyn RemoteWatchHost>>,
        watch_id: &str,
    ) -> Result<(), AppError> {
        let removed = {
            let mut guard = self.lock()?;
            guard.remove(watch_id)
        };
        let Some(mut watch) = removed else {
            return Err(watch_not_found(watch_id));
        };
        if let Some(cancel) = watch.cancel.take() {
            let _ = cancel.send(());
        }
        let _ = time::timeout(Duration::from_secs(1), watch.task).await;
        cleanup_dir_async(watch.temp_dir).await;
        if let Some(host) = host {
            let mut closed = watch.entry;
            closed.status = RemoteWatchStatus::Closed;
            closed.message = Some("已停止外部编辑监听并清理临时文件".to_owned());
            host.emit_status(closed);
        }
        Ok(())
    }

    pub async fn close_session(
        &self,
        host: Option<&Arc<dyn RemoteWatchHost>>,
        session_id: &str,
    ) -> Result<(), AppError> {
        let removed = {
            let mut guard = self.lock()?;
            let ids = guard
                .iter()
                .filter(|(_, watch)| watch.entry.session_id == session_id)
                .map(|(id, _)| id.clone())
                .collect::<Vec<_>>();
            ids.into_iter()
                .filter_map(|id| guard.remove(&id))
                .collect::<Vec<_>>()
        };
        for mut watch in removed {
            if let Some(cancel) = watch.cancel.take() {
                let _ = cancel.send(());
            }
            let _ = time::timeout(Duration::from_millis(600), watch.task).await;
            cleanup_dir_async(watch.temp_dir).await;
            if let Some(host) = host {
                let mut closed = watch.entry;
                closed.status = RemoteWatchStatus::Closed;
                closed.message = Some("会话已关闭，临时文件已清理".to_owned());
                host.emit_status(closed);
            }
        }
        Ok(())
    }

    pub async fn shutdown_bounded(&self, timeout: Duration) -> Result<bool, AppError> {
        let mut drained = {
            let mut guard = self.lock()?;
            guard.drain().map(|(_, watch)| watch).collect::<Vec<_>>()
        };
        for watch in &mut drained {
            if let Some(cancel) = watch.cancel.take() {
                let _ = cancel.send(());
            }
        }
        let finished = time::timeout(timeout, async {
            for watch in drained {
                let _ = watch.task.await;
                let _ = fs::remove_dir_all(&watch.temp_dir);
            }
        })
        .await
        .is_ok();
        let run_dir = self.run_dir.clone();
        let _ = tauri::async_runtime::spawn_blocking(move || {
            let _ = fs::remove_dir_all(&run_dir);
        })
        .await;
        Ok(finished)
    }

    fn find_existing(
        &self,
        session_id: &str,
        remote_path: &str,
    ) -> Result<Option<RemoteWatchEntry>, AppError> {
        let guard = self.lock()?;
        Ok(guard
            .values()
            .find(|watch| {
                watch.entry.session_id == session_id && watch.entry.remote_path == remote_path
            })
            .map(|watch| watch.entry.clone()))
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, HashMap<String, ActiveWatch>>, AppError> {
        self.watches.lock().map_err(|_| {
            AppError::sftp_watch(
                "SFTP-WATCH-UNAVAILABLE",
                "外部编辑监听服务暂时不可用",
                "remote watch registry lock was poisoned",
                true,
            )
        })
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_watch_loop(
    host: Arc<dyn RemoteWatchHost>,
    watches: Arc<Mutex<HashMap<String, ActiveWatch>>>,
    mut entry: RemoteWatchEntry,
    local_path: PathBuf,
    mut expected_version: String,
    mut last_local_hash: [u8; 32],
    mut commands: mpsc::Receiver<WatchCommand>,
    mut cancel: oneshot::Receiver<()>,
) {
    let mut last_mtime: Option<SystemTime> = fs::metadata(&local_path)
        .ok()
        .and_then(|meta| meta.modified().ok());
    let mut last_len: Option<u64> = fs::metadata(&local_path).ok().map(|meta| meta.len());
    let mut ticker = time::interval(WATCH_POLL_INTERVAL);
    ticker.set_missed_tick_behavior(time::MissedTickBehavior::Skip);
    ticker.tick().await;

    loop {
        tokio::select! {
            _ = &mut cancel => {
                break;
            }
            cmd = commands.recv() => {
                match cmd {
                    Some(WatchCommand::ResolveConflict { action, reply }) => {
                        let outcome = handle_conflict_resolution(
                            &host,
                            &local_path,
                            &mut entry,
                            &mut expected_version,
                            &mut last_local_hash,
                            &mut last_mtime,
                            &mut last_len,
                            action,
                        ).await;
                        update_entry(&watches, &entry);
                        host.emit_status(entry.clone());
                        let _ = reply.send(outcome);
                    }
                    None => break,
                }
            }
            _ = ticker.tick() => {
                let probe_path = local_path.clone();
                let probed = tauri::async_runtime::spawn_blocking(move || read_if_changed(&probe_path, last_mtime, last_len)).await;
                let Ok(Ok(Some(snapshot))) = probed else {
                    continue;
                };
                last_mtime = snapshot.mtime;
                last_len = Some(snapshot.len);
                let bytes = snapshot.bytes;
                let new_hash = sha256_bytes(&bytes);
                if new_hash == last_local_hash {
                    continue;
                }
                if bytes.contains(&0) {
                    entry.status = RemoteWatchStatus::Error;
                    entry.error_code = Some("REMOTE-EDIT-NOT-TEXT".to_owned());
                    entry.message = Some("临时文件包含二进制空字节，已停止回传".to_owned());
                    update_entry(&watches, &entry);
                    host.emit_status(entry.clone());
                    continue;
                }
                let Ok(content) = String::from_utf8(bytes) else {
                    entry.status = RemoteWatchStatus::Error;
                    entry.error_code = Some("REMOTE-EDIT-NOT-TEXT".to_owned());
                    entry.message = Some("临时文件不是有效的 UTF-8 文本，已停止回传".to_owned());
                    update_entry(&watches, &entry);
                    host.emit_status(entry.clone());
                    continue;
                };

                entry.status = RemoteWatchStatus::Syncing;
                entry.error_code = None;
                entry.message = Some("检测到保存，正在同步到远端…".to_owned());
                update_entry(&watches, &entry);
                host.emit_status(entry.clone());

                match host
                    .save_remote_text(
                        &entry.session_id,
                        entry.remote_path.clone(),
                        content,
                        expected_version.clone(),
                        false,
                    )
                    .await
                {
                    Ok(saved) => {
                        expected_version = saved.version;
                        last_local_hash = new_hash;
                        entry.status = RemoteWatchStatus::Synced;
                        entry.last_synced_at = Some(Utc::now().to_rfc3339());
                        entry.error_code = None;
                        entry.message = Some("已同步到远端".to_owned());
                    }
                    Err(error) if error.code == "REMOTE-EDIT-CONFLICT" => {
                        last_local_hash = new_hash;
                        entry.status = RemoteWatchStatus::Conflict;
                        entry.error_code = Some("SFTP-WATCH-CONFLICT".to_owned());
                        entry.message = Some("远端文件已被其他程序修改，请选择覆盖远端或重新拉取".to_owned());
                    }
                    Err(error) => {
                        entry.status = RemoteWatchStatus::Error;
                        entry.error_code = Some(error.code.to_owned());
                        entry.message = Some(error.message);
                    }
                }
                update_entry(&watches, &entry);
                host.emit_status(entry.clone());
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn handle_conflict_resolution(
    host: &Arc<dyn RemoteWatchHost>,
    local_path: &Path,
    entry: &mut RemoteWatchEntry,
    expected_version: &mut String,
    last_local_hash: &mut [u8; 32],
    last_mtime: &mut Option<SystemTime>,
    last_len: &mut Option<u64>,
    action: RemoteWatchConflictAction,
) -> Result<RemoteWatchEntry, AppError> {
    match action {
        RemoteWatchConflictAction::Overwrite => {
            let path_for_read = local_path.to_path_buf();
            let bytes = tauri::async_runtime::spawn_blocking(move || fs::read(&path_for_read))
                .await
                .map_err(|error| {
                    AppError::sftp_watch(
                        "SFTP-WATCH-SYNC-FAILED",
                        "无法读取本地临时文件",
                        error.to_string(),
                        true,
                    )
                })?
                .map_err(|error| {
                    AppError::sftp_watch(
                        "SFTP-WATCH-SYNC-FAILED",
                        "无法读取本地临时文件",
                        error.to_string(),
                        true,
                    )
                })?;
            let content = String::from_utf8(bytes.clone()).map_err(|_| {
                AppError::sftp_watch(
                    "SFTP-WATCH-SYNC-FAILED",
                    "本地临时文件不是有效 UTF-8 文本",
                    "invalid utf-8",
                    false,
                )
            })?;
            let saved = host
                .save_remote_text(
                    &entry.session_id,
                    entry.remote_path.clone(),
                    content,
                    expected_version.clone(),
                    true,
                )
                .await?;
            *expected_version = saved.version;
            *last_local_hash = sha256_bytes(&bytes);
            if let Ok(meta) = fs::metadata(local_path) {
                *last_mtime = meta.modified().ok();
                *last_len = Some(meta.len());
            }
            entry.status = RemoteWatchStatus::Synced;
            entry.last_synced_at = Some(Utc::now().to_rfc3339());
            entry.error_code = None;
            entry.message = Some("已强制覆盖远端版本".to_owned());
            Ok(entry.clone())
        }
        RemoteWatchConflictAction::Reload => {
            let remote = host
                .read_remote_text(&entry.session_id, entry.remote_path.clone())
                .await?;
            let bytes = remote.content.as_bytes().to_vec();
            let write_path = local_path.to_path_buf();
            let bytes_copy = bytes.clone();
            tauri::async_runtime::spawn_blocking(move || atomic_write(&write_path, &bytes_copy))
                .await
                .map_err(|error| {
                    AppError::sftp_watch(
                        "SFTP-WATCH-TEMP-FAILED",
                        "刷新本地临时文件失败",
                        error.to_string(),
                        true,
                    )
                })??;
            *expected_version = remote.version;
            *last_local_hash = sha256_bytes(&bytes);
            if let Ok(meta) = fs::metadata(local_path) {
                *last_mtime = meta.modified().ok();
                *last_len = Some(meta.len());
            }
            entry.status = RemoteWatchStatus::Synced;
            entry.last_synced_at = Some(Utc::now().to_rfc3339());
            entry.error_code = None;
            entry.message = Some("已重新拉取远端最新版本".to_owned());
            Ok(entry.clone())
        }
    }
}

struct LocalFileSnapshot {
    bytes: Vec<u8>,
    mtime: Option<SystemTime>,
    len: u64,
}

fn read_if_changed(
    path: &Path,
    previous_mtime: Option<SystemTime>,
    previous_len: Option<u64>,
) -> Result<Option<LocalFileSnapshot>, std::io::Error> {
    let meta = fs::metadata(path)?;
    let mtime = meta.modified().ok();
    let len = meta.len();
    if mtime == previous_mtime && Some(len) == previous_len {
        return Ok(None);
    }
    let bytes = fs::read(path)?;
    Ok(Some(LocalFileSnapshot { bytes, mtime, len }))
}

fn update_entry(watches: &Arc<Mutex<HashMap<String, ActiveWatch>>>, entry: &RemoteWatchEntry) {
    if let Ok(mut guard) = watches.lock() {
        if let Some(active) = guard.get_mut(&entry.watch_id) {
            active.entry = entry.clone();
        }
    }
}

async fn cleanup_dir_async(path: PathBuf) {
    let _ = tauri::async_runtime::spawn_blocking(move || {
        let _ = fs::remove_dir_all(&path);
    })
    .await;
}

fn sweep_stale_run_dirs(base_dir: &Path) {
    let Ok(entries) = fs::read_dir(base_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        if name.to_string_lossy().starts_with("run-") && entry.path().is_dir() {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

fn sha256_bytes(bytes: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hasher.finalize().into()
}

pub fn sanitize_temp_filename(remote_path: &str) -> String {
    let base = remote_path
        .rsplit('/')
        .next()
        .unwrap_or("remote-file.txt")
        .trim();
    let cleaned: String = base
        .chars()
        .map(|ch| {
            if ch.is_control() || matches!(ch, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
            {
                '_'
            } else {
                ch
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches([' ', '.']);
    if trimmed.is_empty() || is_windows_reserved_name(trimmed) {
        "remote-file.txt".to_owned()
    } else {
        trimmed.chars().take(120).collect()
    }
}

fn is_windows_reserved_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).to_ascii_uppercase();
    matches!(
        stem.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

fn watch_not_found(watch_id: &str) -> AppError {
    AppError::sftp_watch(
        "SFTP-WATCH-NOT-FOUND",
        "外部编辑监听任务不存在或已停止",
        format!("watch_id={watch_id}"),
        false,
    )
}

fn spawn_external_editor(editor_command: &str, local_path: &Path) -> Result<(), AppError> {
    let command = editor_command.trim();
    if command.is_empty() {
        return open_with_system_editor(local_path);
    }
    if command.contains(['\r', '\n', '\0']) {
        return Err(AppError::sftp_watch(
            "SFTP-WATCH-LAUNCH-FAILED",
            "外部编辑器命令包含非法字符",
            "editor command contains control characters",
            false,
        ));
    }
    let resolved = resolve_executable(command);
    std::process::Command::new(&resolved)
        .arg(local_path)
        .spawn()
        .map_err(|error| {
            AppError::sftp_watch(
                "SFTP-WATCH-LAUNCH-FAILED",
                format!("无法启动外部编辑器 “{command}”"),
                error.to_string(),
                true,
            )
        })?;
    Ok(())
}

fn resolve_executable(command: &str) -> PathBuf {
    let direct = PathBuf::from(command);
    if direct.components().count() > 1 || direct.is_file() {
        return direct;
    }
    #[cfg(windows)]
    if let Some(path_var) = std::env::var_os("PATH") {
        let extensions: &[&str] = if direct.extension().is_some() {
            &[""]
        } else {
            &[".exe", ".cmd", ".bat"]
        };
        for dir in std::env::split_paths(&path_var) {
            for ext in extensions {
                let candidate = dir.join(format!("{command}{ext}"));
                if candidate.is_file() {
                    return candidate;
                }
            }
        }
    }
    direct
}

#[cfg(windows)]
fn open_with_system_editor(local_path: &Path) -> Result<(), AppError> {
    use std::iter::once;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::ShellExecuteW;

    let operation: Vec<u16> = "open".encode_utf16().chain(once(0)).collect();
    let target: Vec<u16> = local_path
        .as_os_str()
        .encode_wide()
        .chain(once(0))
        .collect();
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            operation.as_ptr(),
            target.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            1,
        )
    } as isize;
    if result == 31 {
        // SE_ERR_NOASSOC: fall back to notepad.exe
        std::process::Command::new("notepad.exe")
            .arg(local_path)
            .spawn()
            .map_err(|error| {
                AppError::sftp_watch(
                    "SFTP-WATCH-LAUNCH-FAILED",
                    "无法打开记事本编辑文件",
                    error.to_string(),
                    true,
                )
            })?;
        return Ok(());
    }
    if result <= 32 {
        return Err(AppError::sftp_watch(
            "SFTP-WATCH-LAUNCH-FAILED",
            "无法调用系统默认编辑器打开临时文件",
            format!("ShellExecuteW returned {result}"),
            true,
        ));
    }
    Ok(())
}

#[cfg(not(windows))]
fn open_with_system_editor(local_path: &Path) -> Result<(), AppError> {
    std::process::Command::new("xdg-open")
        .arg(local_path)
        .spawn()
        .map_err(|error| {
            AppError::sftp_watch(
                "SFTP-WATCH-LAUNCH-FAILED",
                "无法打开系统默认编辑器",
                error.to_string(),
                true,
            )
        })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::{
        collections::HashMap,
        sync::{Arc, Mutex},
        time::Duration,
    };

    use sha2::{Digest, Sha256};

    use super::{
        create_local_directory, list_local_directory, sanitize_temp_filename, BoxFuture,
        RemoteWatchHost, RemoteWatchRegistry,
    };
    use crate::{
        error::AppError,
        models::{RemoteTextFile, RemoteWatchConflictAction, RemoteWatchEntry, RemoteWatchStatus},
    };

    struct MockRemoteHost {
        files: Mutex<HashMap<String, (String, String)>>,
        events: Mutex<Vec<RemoteWatchEntry>>,
    }

    impl MockRemoteHost {
        fn new(path: &str, content: &str) -> Self {
            let mut files = HashMap::new();
            files.insert(path.to_owned(), (content.to_owned(), Self::hash(content)));
            Self {
                files: Mutex::new(files),
                events: Mutex::new(Vec::new()),
            }
        }

        fn hash(content: &str) -> String {
            format!("{:x}", Sha256::digest(content.as_bytes()))
        }

        fn set_remote(&self, path: &str, content: &str) {
            self.files
                .lock()
                .unwrap()
                .insert(path.to_owned(), (content.to_owned(), Self::hash(content)));
        }

        fn get_remote(&self, path: &str) -> String {
            self.files.lock().unwrap().get(path).unwrap().0.clone()
        }
    }

    impl RemoteWatchHost for MockRemoteHost {
        fn read_remote_text<'a>(
            &'a self,
            _session_id: &'a str,
            path: String,
        ) -> BoxFuture<'a, Result<RemoteTextFile, AppError>> {
            Box::pin(async move {
                let guard = self.files.lock().unwrap();
                let (content, version) = guard.get(&path).unwrap().clone();
                Ok(RemoteTextFile {
                    path,
                    size: content.len() as u64,
                    total_size: content.len() as u64,
                    truncated: false,
                    read_only: false,
                    line_ending: "lf".to_owned(),
                    encoding: "utf-8".to_owned(),
                    content,
                    modified_at: None,
                    permission_mode: Some(0o644),
                    version,
                })
            })
        }

        fn save_remote_text<'a>(
            &'a self,
            _session_id: &'a str,
            path: String,
            content: String,
            expected_version: String,
            overwrite: bool,
        ) -> BoxFuture<'a, Result<RemoteTextFile, AppError>> {
            Box::pin(async move {
                let mut guard = self.files.lock().unwrap();
                let current_version = guard.get(&path).unwrap().1.clone();
                if !overwrite && current_version != expected_version {
                    return Err(AppError::operations(
                        "REMOTE-EDIT-CONFLICT",
                        "远端文件已被其他程序修改",
                        "version mismatch",
                        false,
                    ));
                }
                let next_version = Self::hash(&content);
                guard.insert(path.clone(), (content.clone(), next_version.clone()));
                Ok(RemoteTextFile {
                    path,
                    size: content.len() as u64,
                    total_size: content.len() as u64,
                    truncated: false,
                    read_only: false,
                    line_ending: "lf".to_owned(),
                    encoding: "utf-8".to_owned(),
                    content,
                    modified_at: None,
                    permission_mode: Some(0o644),
                    version: next_version,
                })
            })
        }

        fn emit_status(&self, entry: RemoteWatchEntry) {
            self.events.lock().unwrap().push(entry);
        }
    }

    #[test]
    fn sanitizes_temp_filenames_and_reserved_names() {
        assert_eq!(
            sanitize_temp_filename("/etc/nginx/nginx.conf"),
            "nginx.conf"
        );
        assert_eq!(sanitize_temp_filename("/tmp/CON.txt"), "remote-file.txt");
        assert_eq!(sanitize_temp_filename("/tmp/a:b*c?.log"), "a_b_c_.log");
        assert_eq!(sanitize_temp_filename("/tmp/..."), "remote-file.txt");
    }

    #[tokio::test]
    async fn lists_and_creates_local_directories() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        std::fs::write(root.join("beta.txt"), b"hello").unwrap();
        create_local_directory(root.display().to_string(), "alpha-dir".to_owned())
            .await
            .unwrap();
        let listing = list_local_directory(Some(root.display().to_string()), None)
            .await
            .unwrap();
        assert_eq!(listing.entries.len(), 2);
        assert_eq!(listing.entries[0].name, "alpha-dir");
        assert_eq!(listing.entries[1].name, "beta.txt");
    }

    #[tokio::test]
    async fn external_editor_watch_detects_remote_conflict_without_overwriting_and_cleans_up() {
        let temp_base = tempfile::tempdir().unwrap();
        let registry = RemoteWatchRegistry::new(temp_base.path().to_path_buf());
        let mock = Arc::new(MockRemoteHost::new("/etc/app.conf", "v1\n"));
        let host: Arc<dyn RemoteWatchHost> = mock.clone();

        let entry = registry
            .open_in_external_editor(
                Arc::clone(&host),
                "session-1".to_owned(),
                "/etc/app.conf".to_owned(),
                String::new(),
                false,
            )
            .await
            .unwrap();
        assert!(std::path::Path::new(&entry.local_path).exists());

        // Simulate remote concurrent modification before local save
        mock.set_remote("/etc/app.conf", "v2-from-other-user\n");

        tokio::time::sleep(Duration::from_millis(50)).await;
        std::fs::write(&entry.local_path, b"v2-from-local-editor\n").unwrap();

        let mut conflict_seen = false;
        for _ in 0..20 {
            tokio::time::sleep(Duration::from_millis(120)).await;
            let list = registry.list(Some("session-1")).unwrap();
            if list[0].status == RemoteWatchStatus::Conflict {
                conflict_seen = true;
                break;
            }
        }
        assert!(
            conflict_seen,
            "expected conflict status without silent overwrite"
        );
        assert_eq!(mock.get_remote("/etc/app.conf"), "v2-from-other-user\n");

        let resolved = registry
            .resolve_conflict(&entry.watch_id, RemoteWatchConflictAction::Overwrite)
            .await
            .unwrap();
        assert_eq!(resolved.status, RemoteWatchStatus::Synced);
        assert_eq!(mock.get_remote("/etc/app.conf"), "v2-from-local-editor\n");

        let temp_parent = std::path::Path::new(&entry.local_path)
            .parent()
            .unwrap()
            .to_path_buf();
        registry
            .close_session(Some(&host), "session-1")
            .await
            .unwrap();
        assert!(!temp_parent.exists());

        assert!(registry
            .shutdown_bounded(Duration::from_secs(1))
            .await
            .unwrap());
    }
}
