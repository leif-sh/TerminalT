use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HealthResponse {
    pub status: &'static str,
    pub protocol_version: u16,
    pub app_version: &'static str,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum SessionBackendKind {
    #[default]
    Ssh,
    LocalPty,
    Serial,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionState {
    pub id: String,
    pub title: String,
    pub status: SessionStatus,
    pub started_at: String,
    pub backend: SessionBackendKind,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum LocalShellKind {
    Pwsh,
    Powershell,
    Cmd,
    GitBash,
    Wsl,
    Custom,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LocalEnvEntry {
    pub key: String,
    pub value: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DetectedLocalShell {
    pub id: String,
    pub name: String,
    pub shell_kind: LocalShellKind,
    pub executable: String,
    pub args: Vec<String>,
    pub available: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LocalTerminalProfile {
    pub id: String,
    pub name: String,
    pub shell_kind: LocalShellKind,
    pub executable: String,
    pub args: Vec<String>,
    pub working_directory: Option<String>,
    pub env: Vec<LocalEnvEntry>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LocalProfileSnapshot {
    pub schema_version: u16,
    pub default_profile_id: Option<String>,
    pub profiles: Vec<LocalTerminalProfile>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveLocalProfileRequest {
    pub id: Option<String>,
    pub name: String,
    pub shell_kind: LocalShellKind,
    pub executable: String,
    pub args: Vec<String>,
    pub working_directory: Option<String>,
    pub env: Vec<LocalEnvEntry>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartLocalSessionRequest {
    pub profile_id: Option<String>,
    pub title: Option<String>,
    pub executable: Option<String>,
    pub args: Option<Vec<String>>,
    pub working_directory: Option<String>,
    pub env: Option<Vec<LocalEnvEntry>>,
    pub columns: u16,
    pub rows: u16,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum SessionStatus {
    Connecting,
    HostKeyCheck,
    Authenticating,
    Connected,
    Disconnected,
    Failed,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionOutputPayload {
    pub session_id: String,
    pub data: Vec<u8>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionStatusPayload {
    pub session_id: String,
    pub status: SessionStatus,
    pub message: Option<String>,
    pub reason_code: Option<&'static str>,
    pub retryable: bool,
    pub intentional: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteDirectoryEntry {
    pub name: String,
    pub path: String,
    pub kind: RemoteEntryKind,
    pub size: u64,
    pub modified_at: Option<String>,
    pub permissions: String,
    pub permission_mode: Option<u32>,
    pub uid: Option<u32>,
    pub gid: Option<u32>,
    pub symlink_target: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum RemoteEntryKind {
    Directory,
    File,
    Symlink,
    Other,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteDirectoryListing {
    pub path: String,
    pub parent_path: Option<String>,
    pub entries: Vec<RemoteDirectoryEntry>,
    pub truncated: bool,
    pub next_cursor: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteTextFile {
    pub path: String,
    pub content: String,
    pub size: u64,
    #[serde(default)]
    pub total_size: u64,
    #[serde(default)]
    pub truncated: bool,
    #[serde(default)]
    pub read_only: bool,
    #[serde(default)]
    pub line_ending: String,
    #[serde(default)]
    pub encoding: String,
    pub modified_at: Option<String>,
    pub permission_mode: Option<u32>,
    pub version: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerMetricsSnapshot {
    pub session_id: String,
    pub captured_at: String,
    pub platform: String,
    pub uptime_seconds: Option<u64>,
    pub load: Option<[f64; 3]>,
    pub memory: Option<MetricMemory>,
    pub system: Option<MetricSystemInfo>,
    pub cpu: Option<MetricCpu>,
    pub disks: Vec<MetricDisk>,
    pub disk_io: Option<MetricDiskIo>,
    pub networks: Vec<MetricNetworkInterface>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MetricMemory {
    pub total: u64,
    pub used: u64,
    pub available: u64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MetricSystemInfo {
    pub hostname: Option<String>,
    pub os_name: Option<String>,
    pub kernel: Option<String>,
    pub arch: Option<String>,
    pub ip_addresses: Vec<String>,
    pub cpu_cores: Option<u32>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MetricCpu {
    pub total_percent: f64,
    pub core_percents: Vec<f64>,
    pub user_percent: Option<f64>,
    pub system_percent: Option<f64>,
    pub iowait_percent: Option<f64>,
    pub sample_mode: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MetricDisk {
    pub mount_point: String,
    pub filesystem: String,
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub available_bytes: u64,
    pub usage_percent: f64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MetricDiskIo {
    pub read_bytes_per_sec: f64,
    pub write_bytes_per_sec: f64,
    pub total_read_bytes: u64,
    pub total_write_bytes: u64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MetricNetworkInterface {
    pub name: String,
    pub rx_bytes_per_sec: f64,
    pub tx_bytes_per_sec: f64,
    pub total_rx_bytes: u64,
    pub total_tx_bytes: u64,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "UPPERCASE")]
pub enum ProcessSignal {
    Term,
    Kill,
    Hup,
    Int,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteProcessEntry {
    pub pid: u32,
    pub ppid: Option<u32>,
    pub user: String,
    pub cpu_percent: f64,
    pub memory_percent: f64,
    pub rss_bytes: u64,
    pub state: String,
    pub command: String,
    pub args: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteProcessList {
    pub session_id: String,
    pub captured_at: String,
    pub total_count: usize,
    pub processes: Vec<RemoteProcessEntry>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "kebab-case")]
pub enum SessionLogFormat {
    PlainText,
    AsciinemaCast,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartSessionLogRequest {
    pub session_id: String,
    pub format: SessionLogFormat,
    pub path: String,
    pub strip_ansi: Option<bool>,
    pub columns: Option<u16>,
    pub rows: Option<u16>,
    pub title: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionLogStatus {
    pub session_id: String,
    pub format: SessionLogFormat,
    pub path: String,
    pub active: bool,
    pub strip_ansi: bool,
    pub started_at: String,
    pub bytes_written: u64,
    pub event_count: u64,
    pub dropped_chunks: u64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScrollbackExportSummary {
    pub path: String,
    pub bytes_written: u64,
    pub line_count: usize,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CastRecordingHeader {
    pub version: u16,
    pub width: u16,
    pub height: u16,
    pub timestamp: Option<i64>,
    pub title: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CastRecordingEvent {
    pub time: f64,
    pub kind: String,
    pub data: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CastRecordingData {
    pub path: String,
    pub header: CastRecordingHeader,
    pub duration_seconds: f64,
    pub events: Vec<CastRecordingEvent>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum RemoteExecStatus {
    Succeeded,
    Failed,
    TimedOut,
    Disconnected,
    Unsupported,
    Cancelled,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchExecRequest {
    pub operation_id: String,
    pub session_ids: Vec<String>,
    pub command: String,
    pub timeout_seconds: Option<u64>,
    pub max_output_bytes: Option<usize>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteExecHostResult {
    pub session_id: String,
    pub status: RemoteExecStatus,
    pub exit_code: Option<u32>,
    pub stdout: String,
    pub stderr: String,
    pub truncated: bool,
    pub duration_ms: u64,
    pub error_code: Option<String>,
    pub error_message: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchExecResult {
    pub operation_id: String,
    pub total: usize,
    pub succeeded: usize,
    pub failed: usize,
    pub duration_ms: u64,
    pub results: Vec<RemoteExecHostResult>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum TransferDirection {
    Upload,
    Download,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum TransferConflictPolicy {
    Ask,
    Overwrite,
    Skip,
    Rename,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum TransferStatus {
    Queued,
    Scanning,
    Running,
    Paused,
    WaitingConflict,
    Completed,
    Failed,
    Cancelled,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferTask {
    pub id: String,
    pub created_at: String,
    pub session_id: String,
    pub file_name: String,
    pub direction: TransferDirection,
    pub source: String,
    pub target: String,
    pub sources: Vec<String>,
    pub target_directory: String,
    pub conflict_policy: TransferConflictPolicy,
    pub transferred_bytes: u64,
    pub total_bytes: Option<u64>,
    pub total_files: u64,
    pub total_directories: u64,
    pub completed_files: u64,
    pub completed_directories: u64,
    pub skipped_files: u64,
    pub bytes_per_second: u64,
    pub current_path: Option<String>,
    pub elapsed_seconds: u64,
    #[serde(default)]
    pub bandwidth_limit_kbps: u64,
    #[serde(default)]
    pub resumable: bool,
    pub status: TransferStatus,
    pub error: Option<String>,
    pub errors: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferProgressPayload {
    pub task: TransferTask,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum TransferConflictAction {
    Overwrite,
    Skip,
    Rename,
    Cancel,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferConflictPromptPayload {
    pub prompt_id: String,
    pub session_id: String,
    pub task_id: String,
    pub direction: TransferDirection,
    pub source_path: String,
    pub target_path: String,
    pub source_size: Option<u64>,
    pub target_size: Option<u64>,
    pub source_modified_at: Option<String>,
    pub target_modified_at: Option<String>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferConflictResponse {
    pub prompt_id: String,
    pub task_id: String,
    pub action: TransferConflictAction,
    #[serde(default)]
    pub apply_to_all: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum LocalEntryKind {
    Directory,
    File,
    Symlink,
    Other,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalDirectoryEntry {
    pub name: String,
    pub path: String,
    pub kind: LocalEntryKind,
    pub size: u64,
    pub modified_at: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalDirectoryListing {
    pub path: String,
    pub parent_path: Option<String>,
    pub entries: Vec<LocalDirectoryEntry>,
    pub truncated: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SftpBookmark {
    pub id: String,
    pub label: String,
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connection_id: Option<String>,
    pub created_at: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveSftpBookmarkRequest {
    pub id: Option<String>,
    pub label: String,
    pub path: String,
    pub connection_id: Option<String>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum RemoteWatchStatus {
    Watching,
    Syncing,
    Synced,
    Conflict,
    Error,
    Closed,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteWatchEntry {
    pub watch_id: String,
    pub session_id: String,
    pub remote_path: String,
    pub local_path: String,
    pub status: RemoteWatchStatus,
    pub last_synced_at: Option<String>,
    pub error_code: Option<String>,
    pub message: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteWatchStatusPayload {
    pub entry: RemoteWatchEntry,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum RemoteWatchConflictAction {
    Overwrite,
    Reload,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum TerminalEncoding {
    #[default]
    #[serde(rename = "utf-8", alias = "utf8")]
    Utf8,
    Gbk,
    Gb18030,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum SshAlgorithmPolicy {
    #[default]
    Strict,
    Compatible,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SendEnvEntry {
    pub name: String,
    pub value: String,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionRequest {
    pub name: String,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub auth_type: AuthType,
    pub password: Option<String>,
    pub private_key_path: Option<String>,
    #[serde(default)]
    pub certificate_path: Option<String>,
    pub private_key_passphrase: Option<String>,
    #[serde(default)]
    pub agent_key_fingerprint: Option<String>,
    #[serde(default)]
    pub proxy: Option<ProxyRequest>,
    #[serde(skip)]
    pub jump_hosts: Vec<JumpHostRequest>,
    pub columns: u16,
    pub rows: u16,
    pub timeout_seconds: u64,
    #[serde(default = "default_keepalive_enabled")]
    pub keepalive_enabled: bool,
    #[serde(default = "default_keepalive_seconds")]
    pub keepalive_seconds: u64,
    #[serde(default)]
    pub forward_agent: bool,
    #[serde(default)]
    pub startup_command: Option<String>,
    #[serde(default = "default_term_type")]
    pub term_type: String,
    #[serde(default)]
    pub send_env: Vec<SendEnvEntry>,
    #[serde(default)]
    pub encoding: TerminalEncoding,
    #[serde(default)]
    pub compression: bool,
    #[serde(default)]
    pub algorithm_policy: SshAlgorithmPolicy,
}

#[derive(Clone)]
pub struct JumpHostRequest {
    pub connection: ConnectionRequest,
    pub expected_fingerprint: String,
}

impl ConnectionRequest {
    pub fn validate(&mut self) -> Result<(), &'static str> {
        self.name = self.name.trim().to_owned();
        self.host = self.host.trim().to_owned();
        self.username = self.username.trim().to_owned();
        self.term_type = if self.term_type.trim().is_empty() {
            default_term_type()
        } else {
            self.term_type.trim().to_owned()
        };
        if self.name.is_empty() || self.name.chars().count() > 64 {
            return Err("连接名称长度必须为 1～64 个字符");
        }
        if self.host.is_empty() || self.host.len() > 255 || self.host.contains(['\r', '\n', '\0']) {
            return Err("主机地址无效");
        }
        if self.username.is_empty() || self.username.chars().count() > 128 {
            return Err("用户名长度必须为 1～128 个字符");
        }
        if !(5..=60).contains(&self.timeout_seconds) {
            return Err("连接超时必须为 5～60 秒");
        }
        if self.columns == 0 || self.rows == 0 {
            return Err("终端尺寸必须大于 0");
        }
        if self.keepalive_enabled && !(5..=300).contains(&self.keepalive_seconds) {
            return Err("SSH keepalive 间隔必须为 5～300 秒");
        }
        if !is_valid_term_type(&self.term_type) {
            return Err("TERM 类型仅支持 1～64 个 ASCII 字母、数字或 . _ + -");
        }
        if let Some(command) = &mut self.startup_command {
            let trimmed = command.trim();
            if trimmed.is_empty() {
                self.startup_command = None;
            } else {
                if trimmed.chars().count() > 2048 || trimmed.contains('\0') {
                    return Err("启动命令长度不能超过 2048 个字符且不能包含空字符");
                }
                *command = trimmed.to_owned();
            }
        }
        if self.send_env.len() > 32 {
            return Err("环境变量数量不能超过 32 个");
        }
        for entry in &mut self.send_env {
            entry.name = entry.name.trim().to_owned();
            if !is_valid_env_name(&entry.name) {
                return Err("环境变量名无效（仅支持字母、数字和下划线，且不能以数字开头）");
            }
            if entry.value.chars().count() > 512 || entry.value.contains(['\r', '\n', '\0']) {
                return Err("环境变量值不能超过 512 个字符或包含换行/空字符");
            }
        }
        match self.auth_type {
            AuthType::Password if self.password.as_deref().unwrap_or_default().is_empty() => {
                Err("请输入密码")
            }
            AuthType::PrivateKey
                if self
                    .private_key_path
                    .as_deref()
                    .unwrap_or_default()
                    .is_empty() =>
            {
                Err("请选择私钥文件")
            }
            _ => Ok(()),
        }
    }
}

pub fn default_term_type() -> String {
    "xterm-256color".to_owned()
}

pub fn is_valid_term_type(term: &str) -> bool {
    !term.is_empty()
        && term.len() <= 64
        && term
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'+' | b'-'))
}

pub fn is_valid_env_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 64
        && (bytes[0].is_ascii_alphabetic() || bytes[0] == b'_')
        && bytes[1..]
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
}

fn default_keepalive_enabled() -> bool {
    true
}

fn default_keepalive_seconds() -> u64 {
    30
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum AuthType {
    Password,
    PrivateKey,
    KeyboardInteractive,
    Agent,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ProxyType {
    Http,
    Socks5,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProxyRequest {
    pub proxy_type: ProxyType,
    pub host: String,
    pub port: u16,
    pub username: Option<String>,
    pub password: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProxyProfile {
    pub proxy_type: ProxyType,
    pub host: String,
    pub port: u16,
    pub username: Option<String>,
    pub credential_ref: Option<String>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveProxyRequest {
    pub proxy_type: ProxyType,
    pub host: String,
    pub port: u16,
    pub username: Option<String>,
    pub password: Option<String>,
    pub remember_credential: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthenticationPromptPayload {
    pub operation_id: String,
    pub prompt_id: String,
    pub connection_title: String,
    pub target: String,
    pub name: String,
    pub instructions: String,
    pub prompts: Vec<AuthenticationPromptField>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthenticationPromptField {
    pub id: String,
    pub text: String,
    pub echo: bool,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthenticationPromptResponse {
    pub operation_id: String,
    pub prompt_id: String,
    pub answers: Vec<AuthenticationPromptAnswer>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthenticationPromptAnswer {
    pub id: String,
    pub value: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentIdentityInfo {
    pub fingerprint_sha256: String,
    pub algorithm: String,
    pub comment: String,
    #[serde(default)]
    pub is_certificate: bool,
    #[serde(default)]
    pub is_hardware_key: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IdentityProfile {
    pub id: String,
    pub name: String,
    pub username: String,
    pub auth_type: AuthType,
    pub credential_ref: Option<String>,
    pub private_key_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub certificate_path: Option<String>,
    #[serde(default)]
    pub agent_key_fingerprint: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveIdentityRequest {
    pub id: Option<String>,
    pub name: String,
    pub username: String,
    pub auth_type: AuthType,
    pub secret: Option<String>,
    pub remember_credential: bool,
    pub private_key_path: Option<String>,
    #[serde(default)]
    pub certificate_path: Option<String>,
    pub agent_key_fingerprint: Option<String>,
    pub note: Option<String>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum SshKeyAlgorithm {
    Ed25519,
    Rsa2048,
    Rsa4096,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GenerateSshKeyRequest {
    pub algorithm: SshKeyAlgorithm,
    pub comment: Option<String>,
    pub passphrase: Option<String>,
    pub output_path: String,
    #[serde(default)]
    pub overwrite: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GeneratedSshKeyInfo {
    pub private_key_path: String,
    pub public_key_path: String,
    pub algorithm: String,
    pub fingerprint_sha256: String,
    pub public_key_openssh: String,
    pub encrypted: bool,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeployPublicKeyRequest {
    pub session_id: String,
    pub public_key_path: Option<String>,
    pub public_key_openssh: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeployPublicKeyResult {
    pub remote_path: String,
    pub fingerprint_sha256: String,
    pub already_present: bool,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum SshConfigImportConflictPolicy {
    Skip,
    Overwrite,
    Rename,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SshConfigImportWarning {
    pub code: String,
    pub line: usize,
    pub host_alias: Option<String>,
    pub message: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SshConfigImportTunnel {
    pub name: String,
    pub kind: TunnelKind,
    pub bind_host: String,
    pub bind_port: u16,
    pub target_host: Option<String>,
    pub target_port: Option<u16>,
    pub non_loopback: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SshConfigImportEntry {
    pub alias: String,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub auth_type: AuthType,
    pub private_key_path: Option<String>,
    pub identity_file_missing: bool,
    pub jump_host_aliases: Vec<String>,
    pub forward_agent: bool,
    pub compression: bool,
    pub timeout_seconds: u64,
    pub startup_command: Option<String>,
    pub send_env: Vec<SendEnvEntry>,
    pub tunnels: Vec<SshConfigImportTunnel>,
    pub conflicts_with_connection_id: Option<String>,
    pub conflicts_with_name: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SshConfigImportPreview {
    pub source_path: String,
    pub entries: Vec<SshConfigImportEntry>,
    pub warnings: Vec<SshConfigImportWarning>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitSshConfigImportRequest {
    pub source_path: Option<String>,
    pub selected_aliases: Vec<String>,
    pub target_group_id: String,
    pub conflict_policy: SshConfigImportConflictPolicy,
    #[serde(default)]
    pub allow_risky_forward_agent: bool,
    #[serde(default)]
    pub allow_non_loopback_tunnels: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SshConfigImportResult {
    pub imported_connections: usize,
    pub overwritten_connections: usize,
    pub skipped_connections: usize,
    pub imported_tunnels: usize,
    pub warnings: Vec<SshConfigImportWarning>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionGroup {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_group_id: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionProfile {
    pub id: String,
    pub name: String,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub auth_type: AuthType,
    pub credential_ref: Option<String>,
    pub private_key_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub certificate_path: Option<String>,
    #[serde(default)]
    pub agent_key_fingerprint: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity_id: Option<String>,
    #[serde(default)]
    pub proxy: Option<ProxyProfile>,
    #[serde(default)]
    pub jump_host_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub environment_tag: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(default)]
    pub favorite: bool,
    #[serde(default)]
    pub forward_agent: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub startup_command: Option<String>,
    #[serde(default = "default_term_type")]
    pub term_type: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub send_env: Vec<SendEnvEntry>,
    #[serde(default)]
    pub encoding: TerminalEncoding,
    #[serde(default)]
    pub compression: bool,
    #[serde(default)]
    pub algorithm_policy: SshAlgorithmPolicy,
    pub group_id: String,
    pub note: Option<String>,
    pub timeout_seconds: u64,
    pub last_connected_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveConnectionRequest {
    pub id: Option<String>,
    pub name: String,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub auth_type: AuthType,
    pub secret: Option<String>,
    pub remember_credential: bool,
    pub private_key_path: Option<String>,
    #[serde(default)]
    pub certificate_path: Option<String>,
    pub agent_key_fingerprint: Option<String>,
    #[serde(default)]
    pub identity_id: Option<String>,
    pub proxy: Option<SaveProxyRequest>,
    #[serde(default)]
    pub jump_host_ids: Vec<String>,
    #[serde(default)]
    pub environment_tag: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub favorite: bool,
    #[serde(default)]
    pub forward_agent: bool,
    #[serde(default)]
    pub startup_command: Option<String>,
    #[serde(default = "default_term_type")]
    pub term_type: String,
    #[serde(default)]
    pub send_env: Vec<SendEnvEntry>,
    #[serde(default)]
    pub encoding: TerminalEncoding,
    #[serde(default)]
    pub compression: bool,
    #[serde(default)]
    pub algorithm_policy: SshAlgorithmPolicy,
    pub group_id: String,
    pub note: Option<String>,
    pub timeout_seconds: u64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecentTarget {
    pub display_target: String,
    pub last_used_at: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionAssetSnapshot {
    pub schema_version: u16,
    pub default_group_id: String,
    pub groups: Vec<ConnectionGroup>,
    pub connections: Vec<ConnectionProfile>,
    pub recent_targets: Vec<RecentTarget>,
    pub tunnels: Vec<TunnelProfile>,
    #[serde(default)]
    pub identities: Vec<IdentityProfile>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum TunnelKind {
    Local,
    Remote,
    Dynamic,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum TunnelStartPolicy {
    Manual,
    WithConnection,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TunnelProfile {
    pub id: String,
    pub name: String,
    pub connection_id: String,
    pub kind: TunnelKind,
    pub bind_host: String,
    pub bind_port: u16,
    pub target_host: Option<String>,
    pub target_port: Option<u16>,
    pub start_policy: TunnelStartPolicy,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveTunnelRequest {
    pub id: Option<String>,
    pub name: String,
    pub connection_id: String,
    pub kind: TunnelKind,
    pub bind_host: String,
    pub bind_port: u16,
    pub target_host: Option<String>,
    pub target_port: Option<u16>,
    pub start_policy: TunnelStartPolicy,
    pub allow_non_loopback: bool,
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum TunnelStatus {
    Starting,
    Running,
    Stopping,
    Stopped,
    Failed,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TunnelRuntimeState {
    pub runtime_id: String,
    pub profile_id: String,
    pub session_id: String,
    pub status: TunnelStatus,
    pub bound_port: u16,
    pub active_connections: u32,
    pub bytes_up: u64,
    pub bytes_down: u64,
    pub last_error: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TunnelStatusPayload {
    pub tunnel: TunnelRuntimeState,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetTransferSummary {
    pub connections: usize,
    pub groups: usize,
    #[serde(default)]
    pub identities: usize,
    pub duplicate_names: usize,
    pub regenerated_ids: usize,
    pub path: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowState {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub maximized: bool,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupNameRequest {
    pub id: Option<String>,
    pub name: String,
    #[serde(default)]
    pub parent_group_id: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostKeyInspection {
    pub host: String,
    pub port: u16,
    pub algorithm: String,
    pub fingerprint_sha256: String,
    pub status: HostKeyStatus,
    pub previous_fingerprint_sha256: Option<String>,
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum HostKeyStatus {
    Trusted,
    Unknown,
    Changed,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostKeyApproval {
    pub fingerprint_sha256: String,
    pub action: HostKeyAction,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeepaliveSettings {
    pub enabled: bool,
    pub seconds: u64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedSessionRequest {
    pub connection_id: String,
    pub temporary_secret: Option<String>,
    pub approval: HostKeyApproval,
    pub keepalive: Option<KeepaliveSettings>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReconnectSavedSessionRequest {
    pub session_id: String,
    pub connection_id: String,
    pub temporary_secret: Option<String>,
    pub approval: HostKeyApproval,
    pub keepalive: Option<KeepaliveSettings>,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum HostKeyAction {
    UseTrusted,
    TrustNew,
    ReplaceChanged,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionTestResult {
    pub elapsed_millis: u128,
    pub host_key: HostKeyInspection,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionProgressPayload {
    pub operation_id: String,
    pub status: SessionStatus,
    pub message: String,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum SerialDataBits {
    Five,
    Six,
    Seven,
    #[default]
    Eight,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum SerialStopBits {
    #[default]
    One,
    Two,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum SerialParity {
    #[default]
    None,
    Odd,
    Even,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum SerialFlowControl {
    #[default]
    None,
    Software,
    Hardware,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SerialPortInfo {
    pub port_name: String,
    pub description: Option<String>,
    pub device_path: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SerialProfile {
    pub id: String,
    pub name: String,
    pub port_name: String,
    pub baud_rate: u32,
    pub data_bits: SerialDataBits,
    pub stop_bits: SerialStopBits,
    pub parity: SerialParity,
    pub flow_control: SerialFlowControl,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SerialProfileSnapshot {
    pub schema_version: u16,
    pub profiles: Vec<SerialProfile>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveSerialProfileRequest {
    pub id: Option<String>,
    pub name: String,
    pub port_name: String,
    pub baud_rate: u32,
    #[serde(default)]
    pub data_bits: SerialDataBits,
    #[serde(default)]
    pub stop_bits: SerialStopBits,
    #[serde(default)]
    pub parity: SerialParity,
    #[serde(default)]
    pub flow_control: SerialFlowControl,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartSerialSessionRequest {
    pub profile_id: Option<String>,
    pub title: Option<String>,
    pub port_name: String,
    pub baud_rate: u32,
    #[serde(default)]
    pub data_bits: SerialDataBits,
    #[serde(default)]
    pub stop_bits: SerialStopBits,
    #[serde(default)]
    pub parity: SerialParity,
    #[serde(default)]
    pub flow_control: SerialFlowControl,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum ContainerRuntimeKind {
    Docker,
    Kubernetes,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ContainerTarget {
    pub id: String,
    pub runtime: ContainerRuntimeKind,
    pub name: String,
    pub subtitle: String,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub namespace: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pod_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub container_name: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ContainerDiscoveryResult {
    pub docker_available: bool,
    pub docker_error: Option<String>,
    pub kubernetes_available: bool,
    pub kubernetes_error: Option<String>,
    pub targets: Vec<ContainerTarget>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartContainerSessionRequest {
    pub runtime: ContainerRuntimeKind,
    pub target_id: String,
    pub namespace: Option<String>,
    pub pod_name: Option<String>,
    pub container_name: Option<String>,
    pub shell: String,
    pub title: Option<String>,
    pub columns: u16,
    pub rows: u16,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DetachedSessionTransfer {
    pub pane_id: String,
    pub session_id: String,
    pub title: String,
    pub backend: SessionBackendKind,
    pub status: SessionStatus,
    pub started_at: String,
    pub reconnect_source_json: serde_json::Value,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DetachTabRequest {
    pub tab_json: serde_json::Value,
    pub title: String,
    pub sessions: Vec<DetachedSessionTransfer>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DetachedWindowInfo {
    pub label: String,
    pub title: String,
    pub session_count: usize,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MergeTabRequest {
    pub window_label: String,
    pub tab_json: serde_json::Value,
    pub sessions: Vec<DetachedSessionTransfer>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrayActionPayload {
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_id: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::{AuthType, ConnectionRequest, SendEnvEntry, SshAlgorithmPolicy, TerminalEncoding};

    #[test]
    fn connection_encoding_matches_frontend_and_reads_legacy_utf8() {
        for (input, expected, output) in [
            ("utf-8", TerminalEncoding::Utf8, "utf-8"),
            ("utf8", TerminalEncoding::Utf8, "utf-8"),
            ("gbk", TerminalEncoding::Gbk, "gbk"),
            ("gb18030", TerminalEncoding::Gb18030, "gb18030"),
        ] {
            let request: ConnectionRequest = serde_json::from_value(serde_json::json!({
                "name": "test", "host": "localhost", "port": 22, "username": "user",
                "authType": "password", "columns": 80, "rows": 24, "timeoutSeconds": 15,
                "encoding": input
            }))
            .unwrap();
            assert_eq!(request.encoding, expected);
            assert_eq!(serde_json::to_value(request.encoding).unwrap(), output);
        }
        assert!(serde_json::from_str::<TerminalEncoding>(r#""utf-16""#).is_err());
    }

    fn request() -> ConnectionRequest {
        ConnectionRequest {
            name: "test".to_owned(),
            host: "example.com".to_owned(),
            port: 22,
            username: "user".to_owned(),
            auth_type: AuthType::Password,
            password: Some("secret".to_owned()),
            private_key_path: None,
            certificate_path: None,
            private_key_passphrase: None,
            agent_key_fingerprint: None,
            proxy: None,
            jump_hosts: Vec::new(),
            columns: 80,
            rows: 24,
            timeout_seconds: 15,
            keepalive_enabled: true,
            keepalive_seconds: 30,
            forward_agent: false,
            startup_command: None,
            term_type: "xterm-256color".to_owned(),
            send_env: Vec::new(),
            encoding: TerminalEncoding::Utf8,
            compression: false,
            algorithm_policy: SshAlgorithmPolicy::Strict,
        }
    }

    #[test]
    fn keepalive_interval_is_validated_only_when_enabled() {
        let mut enabled = request();
        enabled.keepalive_seconds = 4;
        assert_eq!(
            enabled.validate(),
            Err("SSH keepalive 间隔必须为 5～300 秒")
        );

        let mut disabled = request();
        disabled.keepalive_enabled = false;
        disabled.keepalive_seconds = 0;
        assert!(disabled.validate().is_ok());
    }

    #[test]
    fn term_type_startup_command_and_send_env_are_validated() {
        let mut bad_term = request();
        bad_term.term_type = "xterm;rm -rf".to_owned();
        assert!(bad_term.validate().is_err());

        let mut bad_env = request();
        bad_env.send_env.push(SendEnvEntry {
            name: "1BAD".to_owned(),
            value: "ok".to_owned(),
        });
        assert!(bad_env.validate().is_err());

        let mut bad_env_value = request();
        bad_env_value.send_env.push(SendEnvEntry {
            name: "LANG".to_owned(),
            value: "zh_CN\nBAD".to_owned(),
        });
        assert!(bad_env_value.validate().is_err());

        let mut valid = request();
        valid.term_type = "xterm-256color".to_owned();
        valid.startup_command = Some("  cd /srv/app  ".to_owned());
        valid.send_env.push(SendEnvEntry {
            name: "LC_ALL".to_owned(),
            value: "en_US.UTF-8".to_owned(),
        });
        assert!(valid.validate().is_ok());
        assert_eq!(valid.startup_command.as_deref(), Some("cd /srv/app"));
    }
}
