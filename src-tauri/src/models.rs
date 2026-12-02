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
    pub modified_at: Option<String>,
    pub permission_mode: Option<u32>,
    pub version: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerMetricsSnapshot {
    pub session_id: String,
    pub captured_at: String,
    pub uptime_seconds: Option<u64>,
    pub load: Option<[f64; 3]>,
    pub memory: Option<MetricMemory>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MetricMemory {
    pub total: u64,
    pub used: u64,
    pub available: u64,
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

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum TransferStatus {
    Queued,
    Scanning,
    Running,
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
    pub status: TransferStatus,
    pub error: Option<String>,
    pub errors: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferProgressPayload {
    pub task: TransferTask,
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
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionGroup {
    pub id: String,
    pub name: String,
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
    #[serde(default)]
    pub agent_key_fingerprint: Option<String>,
    #[serde(default)]
    pub proxy: Option<ProxyProfile>,
    #[serde(default)]
    pub jump_host_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub environment_tag: Option<String>,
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
    pub agent_key_fingerprint: Option<String>,
    pub proxy: Option<SaveProxyRequest>,
    #[serde(default)]
    pub jump_host_ids: Vec<String>,
    #[serde(default)]
    pub environment_tag: Option<String>,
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

#[cfg(test)]
mod tests {
    use super::{AuthType, ConnectionRequest};

    fn request() -> ConnectionRequest {
        ConnectionRequest {
            name: "test".to_owned(),
            host: "example.com".to_owned(),
            port: 22,
            username: "user".to_owned(),
            auth_type: AuthType::Password,
            password: Some("secret".to_owned()),
            private_key_path: None,
            private_key_passphrase: None,
            agent_key_fingerprint: None,
            proxy: None,
            jump_hosts: Vec::new(),
            columns: 80,
            rows: 24,
            timeout_seconds: 15,
            keepalive_enabled: true,
            keepalive_seconds: 30,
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
}
