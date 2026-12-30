use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

use tokio::{runtime::Handle, sync::mpsc, task::JoinHandle};

use crate::{
    assets::AssetStore,
    authentication::AuthenticationBroker,
    connection_pool::ConnectionPool,
    credentials::{self, CredentialVault},
    diagnostics::DiagnosticLog,
    error::AppError,
    known_hosts::KnownHostsStore,
    local_pty::LocalProfileStore,
    models::{
        AuthenticationPromptPayload, ConnectionProgressPayload, RemoteWatchStatusPayload,
        SessionOutputPayload, SessionStatusPayload, TransferConflictPromptPayload,
        TransferProgressPayload,
    },
    quick_commands::QuickCommandStore,
    remote_watch::RemoteWatchRegistry,
    session::{OperationRegistry, SessionRegistry},
    session_log::SessionLogRegistry,
    settings::SettingsStore,
    transfer_registry::{
        SftpBookmarkStore, TransferConflictBroker, TransferLimiter, TransferRegistry,
    },
    workspace::WorkspaceStore,
};

#[derive(Clone, Debug)]
pub enum CoreEvent {
    SessionOutput(SessionOutputPayload),
    SessionStatus(SessionStatusPayload),
    ConnectionProgress(ConnectionProgressPayload),
    AuthenticationPrompt(AuthenticationPromptPayload),
    TransferProgress(TransferProgressPayload),
    TransferConflict(TransferConflictPromptPayload),
    RemoteWatchStatus(RemoteWatchStatusPayload),
}

pub trait EventSink: Send + Sync {
    fn emit(&self, event: CoreEvent);
}

#[derive(Default)]
pub struct NoopEventSink;

impl EventSink for NoopEventSink {
    fn emit(&self, _event: CoreEvent) {}
}

pub struct ChannelEventSink {
    sender: mpsc::Sender<CoreEvent>,
    dropped: AtomicU64,
}

impl ChannelEventSink {
    pub fn new(capacity: usize) -> (Arc<Self>, mpsc::Receiver<CoreEvent>) {
        let (sender, receiver) = mpsc::channel(capacity.max(1));
        (
            Arc::new(Self {
                sender,
                dropped: AtomicU64::new(0),
            }),
            receiver,
        )
    }

    pub fn dropped_count(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }
}

impl EventSink for ChannelEventSink {
    fn emit(&self, event: CoreEvent) {
        if self.sender.try_send(event).is_err() {
            self.dropped.fetch_add(1, Ordering::Relaxed);
        }
    }
}

pub struct CoreServices {
    pub data_dir: PathBuf,
    pub download_dir: PathBuf,
    pub tokio_handle: Handle,
    pub sessions: SessionRegistry,
    pub operations: OperationRegistry,
    pub assets: AssetStore,
    pub known_hosts: KnownHostsStore,
    pub auth_broker: AuthenticationBroker,
    pub pool: ConnectionPool,
    pub transfers: TransferRegistry,
    pub transfer_limiter: TransferLimiter,
    pub conflict_broker: TransferConflictBroker,
    pub remote_watch: RemoteWatchRegistry,
    pub local_profiles: LocalProfileStore,
    pub sftp_bookmarks: SftpBookmarkStore,
    pub settings: SettingsStore,
    pub workspace: WorkspaceStore,
    pub quick_commands: QuickCommandStore,
    pub session_logs: SessionLogRegistry,
    pub diagnostics: DiagnosticLog,
    pub events: Arc<dyn EventSink>,
}

impl CoreServices {
    pub fn new(
        data_dir: PathBuf,
        download_dir: PathBuf,
        events: Arc<dyn EventSink>,
        tokio_handle: Handle,
    ) -> Arc<Self> {
        Self::new_with_vault(
            data_dir,
            download_dir,
            credentials::system_vault(),
            events,
            tokio_handle,
        )
    }

    pub fn new_with_vault(
        data_dir: PathBuf,
        download_dir: PathBuf,
        vault: Arc<dyn CredentialVault>,
        events: Arc<dyn EventSink>,
        tokio_handle: Handle,
    ) -> Arc<Self> {
        let settings = SettingsStore::new(data_dir.join("settings.json"));
        let transfer_limiter = TransferLimiter::default();
        if let Ok(loaded) = settings.load(&download_dir) {
            transfer_limiter.set_max_concurrency(usize::from(loaded.transfer_max_concurrency));
        }

        let logs_dir = data_dir.join("logs");
        let diagnostics = DiagnosticLog::new(logs_dir.clone());
        diagnostics.record(
            "core-start",
            None,
            &format!(
                "version={} platform={}",
                env!("CARGO_PKG_VERSION"),
                std::env::consts::OS
            ),
        );

        let transfers =
            TransferRegistry::new_with_handle(data_dir.join("transfers.json"), &tokio_handle);

        Arc::new(Self {
            assets: AssetStore::new(data_dir.join("connections.json"), vault),
            known_hosts: KnownHostsStore::new(data_dir.join("known_hosts.json")),
            sessions: SessionRegistry::default(),
            operations: OperationRegistry::default(),
            auth_broker: AuthenticationBroker::default(),
            pool: ConnectionPool::default(),
            transfers,
            transfer_limiter,
            conflict_broker: TransferConflictBroker::default(),
            remote_watch: RemoteWatchRegistry::new(data_dir.join("remote-edit-temp")),
            local_profiles: LocalProfileStore::new(data_dir.join("local-profiles.json")),
            sftp_bookmarks: SftpBookmarkStore::new(data_dir.join("sftp-bookmarks.json")),
            settings,
            workspace: WorkspaceStore::new(data_dir.join("workspace.json")),
            quick_commands: QuickCommandStore::new(data_dir.join("quick-commands.json")),
            session_logs: SessionLogRegistry::new(data_dir.clone(), logs_dir),
            diagnostics,
            events,
            data_dir,
            download_dir,
            tokio_handle,
        })
    }

    pub fn known_hosts_path(&self) -> PathBuf {
        self.data_dir.join("known_hosts.json")
    }

    pub fn emit(&self, event: CoreEvent) {
        self.events.emit(event);
    }

    pub fn spawn<F>(&self, future: F) -> JoinHandle<F::Output>
    where
        F: std::future::Future + Send + 'static,
        F::Output: Send + 'static,
    {
        self.tokio_handle.spawn(future)
    }

    pub fn spawn_blocking<F, R>(&self, f: F) -> JoinHandle<R>
    where
        F: FnOnce() -> R + Send + 'static,
        R: Send + 'static,
    {
        self.tokio_handle.spawn_blocking(f)
    }

    pub async fn shutdown_bounded(&self, step_timeout: Duration) -> Result<(), AppError> {
        let started = Instant::now();
        let mut failures = Vec::new();
        if let Err(error) = self.operations.cancel_all() {
            failures.push(error.code.to_owned());
        }
        if let Err(error) = self.conflict_broker.cancel_all() {
            failures.push(error.code.to_owned());
        }
        match self.remote_watch.shutdown_bounded(step_timeout).await {
            Ok(true) => {}
            Ok(false) => failures.push("REMOTE-WATCH-SHUTDOWN-TIMEOUT".to_owned()),
            Err(error) => failures.push(error.code.to_owned()),
        }
        match self.sessions.close_all_bounded(step_timeout).await {
            Ok(true) => {}
            Ok(false) => failures.push("SESSION-SHUTDOWN-TIMEOUT".to_owned()),
            Err(error) => failures.push(error.code.to_owned()),
        }
        match self.session_logs.stop_all_bounded(step_timeout).await {
            Ok(true) => {}
            Ok(false) => failures.push("SESSION-LOG-SHUTDOWN-TIMEOUT".to_owned()),
            Err(error) => failures.push(error.code.to_owned()),
        }
        match self.pool.shutdown_all_bounded(step_timeout).await {
            Ok(true) => {}
            Ok(false) => failures.push("POOL-SHUTDOWN-TIMEOUT".to_owned()),
            Err(error) => failures.push(error.code.to_owned()),
        }
        self.diagnostics.record(
            "runtime-shutdown",
            failures.first().map(String::as_str),
            &format!(
                "duration_ms={} failures={}",
                started.elapsed().as_millis(),
                failures.len()
            ),
        );
        if failures.is_empty() {
            Ok(())
        } else {
            Err(AppError::new(
                "RUNTIME-SHUTDOWN-INCOMPLETE",
                "internal",
                "部分活动任务未能在超时内关闭",
                Some(failures.join(",")),
                true,
            ))
        }
    }
}

pub fn validate_remote_name(name: &str) -> Result<String, AppError> {
    let name = name.trim();
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.contains(['/', '\\', '\0'])
        || name.len() > 255
    {
        return Err(AppError::validation(
            "名称不能为空、包含路径分隔符或超过 255 个字符",
        ));
    }
    Ok(name.to_owned())
}

pub fn validate_remote_path(path: &str) -> Result<String, AppError> {
    let path = path.trim();
    if !path.starts_with('/') || path.len() > 4096 || path.contains('\0') {
        return Err(AppError::validation("远端路径无效"));
    }
    Ok(path.to_owned())
}

pub fn validate_destructive_remote_path(path: &str) -> Result<String, AppError> {
    let path = validate_remote_path(path)?;
    let slash_count = path.matches('/').count();
    if path == "/"
        || path == "/root"
        || slash_count < 2
        || (path.starts_with("/home/") && slash_count == 2)
    {
        return Err(AppError::sftp(
            "SFTP-PATH-ESCAPE",
            "禁止删除根目录或顶级入口",
            path,
        ));
    }
    Ok(path)
}

pub fn validate_external_url(url: &str) -> Result<(), AppError> {
    if url != url.trim() || !(10..=2048).contains(&url.len()) {
        return Err(AppError::validation("外部链接长度无效或包含首尾空白"));
    }
    let lower = url.to_ascii_lowercase();
    let rest = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"))
        .ok_or_else(|| AppError::validation("仅支持打开 http:// 或 https:// 外部链接"))?;
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if host.is_empty() || host.starts_with(':') {
        return Err(AppError::validation("外部链接缺少有效主机名"));
    }
    if url.bytes().any(|byte| {
        byte.is_ascii_control()
            || byte.is_ascii_whitespace()
            || matches!(
                byte,
                b'"' | b'\'' | b'\\' | b'<' | b'>' | b'`' | b'|' | b'&' | b';' | b'$'
            )
    }) || lower.contains("%0a")
        || lower.contains("%0d")
    {
        return Err(AppError::validation("外部链接包含不安全字符"));
    }
    Ok(())
}

pub fn open_external_url(url: &str) -> Result<(), AppError> {
    validate_external_url(url)?;
    open_validated_external_url(url)
}

#[cfg(windows)]
fn open_validated_external_url(url: &str) -> Result<(), AppError> {
    use std::iter::once;
    use windows_sys::Win32::UI::Shell::ShellExecuteW;

    let operation: Vec<u16> = "open".encode_utf16().chain(once(0)).collect();
    let target: Vec<u16> = url.encode_utf16().chain(once(0)).collect();
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            operation.as_ptr(),
            target.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            1,
        )
    };
    if (result as isize) <= 32 {
        return Err(AppError::validation("无法在系统默认浏览器中打开链接"));
    }
    Ok(())
}

#[cfg(not(windows))]
fn open_validated_external_url(_url: &str) -> Result<(), AppError> {
    Err(AppError::validation("当前平台暂不支持打开外部链接"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::SessionStatus;
    use std::collections::HashMap;
    use std::sync::Mutex;
    use tempfile::TempDir;
    use zeroize::Zeroizing;

    #[derive(Default)]
    struct MemoryVault {
        entries: Mutex<HashMap<String, String>>,
    }

    impl CredentialVault for MemoryVault {
        fn set(&self, reference: &str, secret: &str) -> Result<(), AppError> {
            self.entries
                .lock()
                .map_err(|_| AppError::validation("vault poisoned"))?
                .insert(reference.to_owned(), secret.to_owned());
            Ok(())
        }

        fn get(&self, reference: &str) -> Result<Option<Zeroizing<String>>, AppError> {
            Ok(self
                .entries
                .lock()
                .map_err(|_| AppError::validation("vault poisoned"))?
                .get(reference)
                .cloned()
                .map(Zeroizing::new))
        }

        fn delete(&self, reference: &str) -> Result<(), AppError> {
            self.entries
                .lock()
                .map_err(|_| AppError::validation("vault poisoned"))?
                .remove(reference);
            Ok(())
        }
    }

    #[test]
    fn remote_names_reject_path_components() {
        assert!(validate_remote_name("日志 2026").is_ok());
        assert!(validate_remote_name("../secret").is_err());
        assert!(validate_remote_name("a\\b").is_err());
        assert!(validate_remote_name("..").is_err());
    }

    #[test]
    fn mutating_operations_require_absolute_remote_paths() {
        assert!(validate_remote_path("/home/user").is_ok());
        assert!(validate_remote_path("relative/path").is_err());
        assert!(validate_remote_path("/bad\0path").is_err());
    }

    #[test]
    fn destructive_operations_protect_root_entries() {
        assert!(validate_destructive_remote_path("/").is_err());
        assert!(validate_destructive_remote_path("/home").is_err());
        assert!(validate_destructive_remote_path("/home/user").is_err());
        assert!(validate_destructive_remote_path("/home/user/file").is_ok());
        assert!(validate_destructive_remote_path("/tmp/file").is_ok());
    }

    #[test]
    fn external_url_validation_allows_safe_http_and_https_only() {
        assert!(validate_external_url("https://example.com/docs?page=1#top").is_ok());
        assert!(validate_external_url("http://127.0.0.1:8080/health").is_ok());
        assert!(validate_external_url("file:///C:/Windows/System32/cmd.exe").is_err());
        assert!(validate_external_url("javascript:alert(1)").is_err());
        assert!(validate_external_url("ms-msdt:/id").is_err());
        assert!(validate_external_url("https://example.com/a\nb").is_err());
        assert!(validate_external_url("https://example.com/a%0d%0ab").is_err());
        assert!(
            validate_external_url(&format!("https://example.com/{}", "a".repeat(2050))).is_err()
        );
    }

    #[test]
    fn channel_event_sink_drops_excess_events_without_blocking() {
        let (sink, mut receiver) = ChannelEventSink::new(1);
        let event = CoreEvent::ConnectionProgress(ConnectionProgressPayload {
            operation_id: "op-1".to_owned(),
            status: SessionStatus::Connecting,
            message: "connecting".to_owned(),
        });
        sink.emit(event.clone());
        sink.emit(event);
        assert_eq!(sink.dropped_count(), 1);
        assert!(receiver.try_recv().is_ok());
    }

    #[test]
    fn core_services_can_be_constructed_on_non_tokio_thread_and_shutdown_cleanly() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let data_dir = TempDir::new().unwrap();
        let download_dir = TempDir::new().unwrap();
        let (sink, _rx) = ChannelEventSink::new(16);

        // Explicitly construct outside rt.enter() to mimic GPUI UI thread
        let core = CoreServices::new_with_vault(
            data_dir.path().to_path_buf(),
            download_dir.path().to_path_buf(),
            Arc::new(MemoryVault::default()),
            sink,
            rt.handle().clone(),
        );
        assert_eq!(
            core.known_hosts_path(),
            data_dir.path().join("known_hosts.json")
        );

        let result = rt.block_on(core.shutdown_bounded(Duration::from_secs(2)));
        assert!(result.is_ok());
    }
}
