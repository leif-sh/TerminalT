mod assets;
mod authentication;
mod connection_pool;
mod containers;
mod credentials;
mod desktop_integration;
mod diagnostics;
mod error;
mod known_hosts;
mod local_pty;
mod metrics;
mod models;
mod network;
mod quick_commands;
mod remote_watch;
mod serial;
mod session;
mod session_log;
mod settings;
mod ssh_client;
mod ssh_config_import;
mod ssh_keys;
mod transfer_registry;
mod tunnel;
mod updater;
mod window_manager;
mod workspace;

use chrono::Utc;
use error::AppError;
use models::{
    AgentIdentityInfo, AssetTransferSummary, AuthType, AuthenticationPromptResponse,
    BatchExecRequest, BatchExecResult, CastRecordingData, CommitSshConfigImportRequest,
    ConnectionAssetSnapshot, ConnectionGroup, ConnectionProfile, ConnectionProgressPayload,
    ConnectionRequest, ConnectionTestResult, ContainerDiscoveryResult, DeployPublicKeyRequest,
    DeployPublicKeyResult, DetachTabRequest, DetachedWindowInfo, DetectedLocalShell,
    GenerateSshKeyRequest, GeneratedSshKeyInfo, GroupNameRequest, HealthResponse, HostKeyAction,
    HostKeyApproval, HostKeyInspection, HostKeyStatus, IdentityProfile, JumpHostRequest,
    KeepaliveSettings, LocalDirectoryListing, LocalProfileSnapshot, LocalTerminalProfile,
    MergeTabRequest, ProcessSignal, ReconnectSavedSessionRequest, RemoteDirectoryListing,
    RemoteExecHostResult, RemoteExecStatus, RemoteProcessList, RemoteWatchConflictAction,
    RemoteWatchEntry, SaveConnectionRequest, SaveIdentityRequest, SaveLocalProfileRequest,
    SaveSerialProfileRequest, SaveSftpBookmarkRequest, SaveTunnelRequest, SavedSessionRequest,
    ScrollbackExportSummary, SerialPortInfo, SerialProfile, SerialProfileSnapshot,
    SessionBackendKind, SessionLogFormat, SessionLogStatus, SessionOutputPayload, SessionState,
    SessionStatus, SessionStatusPayload, SftpBookmark, SshAlgorithmPolicy, SshConfigImportPreview,
    SshConfigImportResult, StartContainerSessionRequest, StartLocalSessionRequest,
    StartSerialSessionRequest, StartSessionLogRequest, TransferConflictPolicy,
    TransferConflictResponse, TransferDirection, TransferTask, TunnelProfile, TunnelRuntimeState,
    WindowState,
};
use session::{OperationRegistry, SessionRegistry};
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::{sync::oneshot, time};
use uuid::Uuid;

#[tauri::command]
fn load_settings(
    app: AppHandle,
    store: State<'_, settings::SettingsStore>,
    limiter: State<'_, transfer_registry::TransferLimiter>,
) -> Result<settings::AppSettings, AppError> {
    let download = app
        .path()
        .download_dir()
        .map_err(|error| AppError::asset_storage("无法确定系统下载目录", error.to_string()))?;
    let loaded = store.load(&download)?;
    limiter.set_max_concurrency(usize::from(loaded.transfer_max_concurrency));
    Ok(loaded)
}

#[tauri::command]
fn save_settings(
    app: AppHandle,
    store: State<'_, settings::SettingsStore>,
    limiter: State<'_, transfer_registry::TransferLimiter>,
    settings: settings::AppSettings,
) -> Result<(), AppError> {
    store.save(&settings)?;
    limiter.set_max_concurrency(usize::from(settings.transfer_max_concurrency));
    desktop_integration::sync_desktop_integration(&app, &settings)?;
    Ok(())
}

#[tauri::command]
fn save_window_state(
    store: State<'_, settings::SettingsStore>,
    state: WindowState,
) -> Result<(), AppError> {
    store.save_window(&state)
}

#[tauri::command]
fn load_workspace(
    store: State<'_, workspace::WorkspaceStore>,
) -> Result<workspace::WorkspaceLoadResult, AppError> {
    store.load()
}

#[tauri::command]
fn save_workspace(
    store: State<'_, workspace::WorkspaceStore>,
    snapshot: workspace::WorkspaceSnapshot,
) -> Result<(), AppError> {
    store.save(&snapshot)
}

#[tauri::command]
fn load_quick_commands(
    store: State<'_, quick_commands::QuickCommandStore>,
) -> Result<quick_commands::QuickCommandSnapshot, AppError> {
    store.load()
}

#[tauri::command]
fn save_quick_commands(
    store: State<'_, quick_commands::QuickCommandStore>,
    snapshot: quick_commands::QuickCommandSnapshot,
) -> Result<quick_commands::QuickCommandSnapshot, AppError> {
    store.save(snapshot)
}

#[tauri::command]
fn export_quick_commands(
    store: State<'_, quick_commands::QuickCommandStore>,
    path: String,
) -> Result<quick_commands::QuickCommandTransferSummary, AppError> {
    store.export_to(std::path::Path::new(&path))
}

#[tauri::command]
fn import_quick_commands(
    store: State<'_, quick_commands::QuickCommandStore>,
    path: String,
    replace: Option<bool>,
) -> Result<quick_commands::QuickCommandTransferSummary, AppError> {
    store.import_from(std::path::Path::new(&path), replace.unwrap_or(false))
}

#[tauri::command]
fn diagnostics_path(store: State<'_, diagnostics::DiagnosticLog>) -> String {
    store.directory()
}

#[tauri::command]
fn clear_diagnostics(store: State<'_, diagnostics::DiagnosticLog>) -> Result<(), AppError> {
    store.clear()
}

#[tauri::command]
fn export_diagnostics(
    store: State<'_, diagnostics::DiagnosticLog>,
    path: String,
) -> Result<diagnostics::LogExportSummary, AppError> {
    store.export_filtered(std::path::Path::new(&path))
}

const IPC_PROTOCOL_VERSION: u16 = 1;
const SESSION_OUTPUT_EVENT: &str = "session-output";
const SESSION_STATUS_EVENT: &str = "session-status";
const CONNECTION_PROGRESS_EVENT: &str = "connection-progress";

#[tauri::command]
fn health_check() -> HealthResponse {
    HealthResponse {
        status: "ok",
        protocol_version: IPC_PROTOCOL_VERSION,
        app_version: env!("CARGO_PKG_VERSION"),
    }
}

fn validate_external_url(url: &str) -> Result<(), AppError> {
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

#[tauri::command]
fn open_external_url(url: String) -> Result<(), AppError> {
    validate_external_url(&url)?;
    open_validated_external_url(&url)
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

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct UpdateRuntimeSummary {
    sessions: usize,
    transfers: usize,
    tunnels: usize,
}

#[tauri::command]
fn update_runtime_summary(
    sessions: State<'_, SessionRegistry>,
    transfers: State<'_, transfer_registry::TransferRegistry>,
    tunnels: State<'_, tunnel::TunnelRegistry>,
) -> Result<UpdateRuntimeSummary, AppError> {
    Ok(UpdateRuntimeSummary {
        sessions: sessions.size()?,
        transfers: transfers.active_count()?,
        tunnels: tunnels.active_count()?,
    })
}

#[tauri::command]
async fn check_for_update(
    app: AppHandle,
    store: State<'_, updater::UpdateStore>,
) -> Result<Option<updater::UpdateCandidate>, AppError> {
    store.check(&app).await
}

#[tauri::command]
async fn download_update(
    app: AppHandle,
    store: State<'_, updater::UpdateStore>,
) -> Result<(), AppError> {
    store.download(&app).await
}

#[tauri::command]
fn cancel_update(store: State<'_, updater::UpdateStore>) {
    store.cancel();
}

#[tauri::command]
async fn install_update(
    app: AppHandle,
    store: State<'_, updater::UpdateStore>,
    exit_state: State<'_, desktop_integration::AppExitState>,
) -> Result<(), AppError> {
    let (update, bytes) = store.take_prepared()?;
    exit_state.mark_exiting();
    shutdown_runtime(&app, true).await?;
    updater::install(update, bytes, &app)
}

fn current_language(app: &AppHandle) -> String {
    let Some(download) = app.path().download_dir().ok() else {
        return "zh-CN".to_owned();
    };
    app.try_state::<settings::SettingsStore>()
        .and_then(|store| store.load(&download).ok())
        .map(|s| s.language)
        .unwrap_or_else(|| "zh-CN".to_owned())
}

#[tauri::command]
fn list_connection_assets(
    store: State<'_, assets::AssetStore>,
) -> Result<ConnectionAssetSnapshot, AppError> {
    store.snapshot()
}

#[tauri::command]
fn save_connection_profile(
    app: AppHandle,
    store: State<'_, assets::AssetStore>,
    request: SaveConnectionRequest,
) -> Result<ConnectionProfile, AppError> {
    let profile = store.save_connection(request)?;
    desktop_integration::rebuild_tray_menu(&app, &current_language(&app));
    Ok(profile)
}

#[tauri::command]
fn copy_connection_profile(
    app: AppHandle,
    store: State<'_, assets::AssetStore>,
    connection_id: String,
) -> Result<ConnectionProfile, AppError> {
    let profile = store.copy_connection(&connection_id)?;
    desktop_integration::rebuild_tray_menu(&app, &current_language(&app));
    Ok(profile)
}

#[tauri::command]
fn delete_connection_profile(
    app: AppHandle,
    store: State<'_, assets::AssetStore>,
    connection_id: String,
) -> Result<(), AppError> {
    store.delete_connection(&connection_id)?;
    desktop_integration::rebuild_tray_menu(&app, &current_language(&app));
    Ok(())
}

#[tauri::command]
fn save_identity_profile(
    store: State<'_, assets::AssetStore>,
    request: SaveIdentityRequest,
) -> Result<IdentityProfile, AppError> {
    store.save_identity(request)
}

#[tauri::command]
fn delete_identity_profile(
    store: State<'_, assets::AssetStore>,
    identity_id: String,
) -> Result<(), AppError> {
    store.delete_identity(&identity_id)
}

#[tauri::command]
fn toggle_connection_favorite(
    app: AppHandle,
    store: State<'_, assets::AssetStore>,
    connection_id: String,
    favorite: bool,
) -> Result<ConnectionProfile, AppError> {
    let profile = store.toggle_connection_favorite(&connection_id, favorite)?;
    desktop_integration::rebuild_tray_menu(&app, &current_language(&app));
    Ok(profile)
}

#[tauri::command]
fn list_serial_ports() -> Result<Vec<SerialPortInfo>, AppError> {
    serial::list_serial_ports()
}

#[tauri::command]
fn list_serial_profiles(
    store: State<'_, serial::SerialProfileStore>,
) -> Result<SerialProfileSnapshot, AppError> {
    store.load()
}

#[tauri::command]
fn save_serial_profile(
    store: State<'_, serial::SerialProfileStore>,
    request: SaveSerialProfileRequest,
) -> Result<SerialProfile, AppError> {
    store.save_profile(request)
}

#[tauri::command]
fn delete_serial_profile(
    store: State<'_, serial::SerialProfileStore>,
    profile_id: String,
) -> Result<(), AppError> {
    store.delete_profile(&profile_id)
}

#[tauri::command]
async fn start_serial_session(
    app: AppHandle,
    sessions: State<'_, SessionRegistry>,
    store: State<'_, serial::SerialProfileStore>,
    diagnostics: State<'_, diagnostics::DiagnosticLog>,
    request: StartSerialSessionRequest,
) -> Result<SessionState, AppError> {
    let config = serial::build_serial_open_config(request, &store)?;
    serial::spawn_serial_session(app, &sessions, &diagnostics, config).await
}

#[tauri::command]
async fn detect_container_targets() -> ContainerDiscoveryResult {
    containers::detect_container_targets().await
}

#[tauri::command]
async fn start_container_session(
    app: AppHandle,
    request: StartContainerSessionRequest,
) -> Result<SessionState, AppError> {
    containers::start_container_session(app, request).await
}

#[tauri::command]
fn detach_workspace_tab(
    app: AppHandle,
    registry: State<'_, window_manager::DetachedWindowRegistry>,
    request: DetachTabRequest,
) -> Result<DetachedWindowInfo, AppError> {
    window_manager::detach_tab(&app, &registry, request)
}

#[tauri::command]
fn take_detached_tab_payload(
    registry: State<'_, window_manager::DetachedWindowRegistry>,
    window_label: String,
) -> Result<Option<DetachTabRequest>, AppError> {
    registry.take_payload(&window_label)
}

#[tauri::command]
fn merge_detached_tab(
    app: AppHandle,
    registry: State<'_, window_manager::DetachedWindowRegistry>,
    request: MergeTabRequest,
) -> Result<(), AppError> {
    window_manager::merge_tab(&app, &registry, request)
}

#[tauri::command]
fn list_detached_windows(
    registry: State<'_, window_manager::DetachedWindowRegistry>,
) -> Result<Vec<DetachedWindowInfo>, AppError> {
    registry.list()
}

#[tauri::command]
fn toggle_fullscreen(app: AppHandle, window_label: Option<String>) -> Result<bool, AppError> {
    let label = window_label.as_deref().unwrap_or("main");
    let window = app.get_webview_window(label).ok_or_else(|| {
        AppError::desktop(
            "DESKTOP-WINDOW-NOT-FOUND",
            "找不到指定的终端窗口",
            format!("window {label} not found"),
            false,
        )
    })?;
    let current = window.is_fullscreen().unwrap_or(false);
    let next = !current;
    window.set_fullscreen(next).map_err(|error| {
        AppError::desktop(
            "DESKTOP-WINDOW-FAILED",
            "无法切换全屏状态",
            error.to_string(),
            false,
        )
    })?;
    Ok(next)
}

#[tauri::command]
fn get_fullscreen(app: AppHandle, window_label: Option<String>) -> Result<bool, AppError> {
    let label = window_label.as_deref().unwrap_or("main");
    let window = app.get_webview_window(label).ok_or_else(|| {
        AppError::desktop(
            "DESKTOP-WINDOW-NOT-FOUND",
            "找不到指定的终端窗口",
            format!("window {label} not found"),
            false,
        )
    })?;
    Ok(window.is_fullscreen().unwrap_or(false))
}

#[tauri::command]
fn trigger_quake_toggle(app: AppHandle, exit_state: State<'_, desktop_integration::AppExitState>) {
    desktop_integration::toggle_main_window(&app, exit_state.is_quake_mode());
}

#[tauri::command]
fn move_connections_to_group(
    store: State<'_, assets::AssetStore>,
    connection_ids: Vec<String>,
    target_group_id: String,
) -> Result<usize, AppError> {
    store.move_connections_to_group(&connection_ids, &target_group_id)
}

#[tauri::command]
fn delete_connections_batch(
    store: State<'_, assets::AssetStore>,
    connection_ids: Vec<String>,
) -> Result<usize, AppError> {
    store.delete_connections_batch(&connection_ids)
}

#[tauri::command]
async fn generate_ssh_key(request: GenerateSshKeyRequest) -> Result<GeneratedSshKeyInfo, AppError> {
    ssh_keys::generate_ssh_key(request).await
}

#[tauri::command]
async fn deploy_ssh_public_key(
    registry: State<'_, SessionRegistry>,
    request: DeployPublicKeyRequest,
) -> Result<DeployPublicKeyResult, AppError> {
    let (public_key_line, fingerprint_sha256) = ssh_keys::load_and_validate_public_key(
        request.public_key_path.as_deref(),
        request.public_key_openssh.as_deref(),
    )?;
    registry
        .deploy_public_key(&request.session_id, public_key_line, fingerprint_sha256)
        .await
}

#[tauri::command]
fn preview_ssh_config_import(
    store: State<'_, assets::AssetStore>,
    path: Option<String>,
) -> Result<SshConfigImportPreview, AppError> {
    let resolved = path
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(std::path::Path::new);
    ssh_config_import::preview_import(&store, resolved)
}

#[tauri::command]
fn commit_ssh_config_import(
    store: State<'_, assets::AssetStore>,
    request: CommitSshConfigImportRequest,
) -> Result<SshConfigImportResult, AppError> {
    ssh_config_import::commit_import(&store, request)
}

#[tauri::command]
fn save_tunnel_profile(
    store: State<'_, assets::AssetStore>,
    request: SaveTunnelRequest,
) -> Result<TunnelProfile, AppError> {
    store.save_tunnel(request)
}

#[tauri::command]
fn copy_tunnel_profile(
    store: State<'_, assets::AssetStore>,
    tunnel_id: String,
) -> Result<TunnelProfile, AppError> {
    store.copy_tunnel(&tunnel_id)
}

#[tauri::command]
fn delete_tunnel_profile(
    store: State<'_, assets::AssetStore>,
    tunnel_id: String,
) -> Result<(), AppError> {
    store.delete_tunnel(&tunnel_id)
}

#[tauri::command]
fn list_runtime_tunnels(
    registry: State<'_, tunnel::TunnelRegistry>,
) -> Result<Vec<TunnelRuntimeState>, AppError> {
    registry.list()
}

#[tauri::command]
async fn start_tunnel(
    sessions: State<'_, SessionRegistry>,
    store: State<'_, assets::AssetStore>,
    session_id: String,
    tunnel_id: String,
) -> Result<TunnelRuntimeState, AppError> {
    let profile = store.tunnel(&tunnel_id)?;
    sessions.start_tunnel(&session_id, profile).await
}

#[tauri::command]
fn stop_tunnel(
    registry: State<'_, tunnel::TunnelRegistry>,
    runtime_id: String,
) -> Result<TunnelRuntimeState, AppError> {
    registry.stop(&runtime_id)
}

#[tauri::command]
fn save_connection_group(
    store: State<'_, assets::AssetStore>,
    request: GroupNameRequest,
) -> Result<ConnectionGroup, AppError> {
    store.save_group(request)
}

#[tauri::command]
fn delete_connection_group(
    store: State<'_, assets::AssetStore>,
    group_id: String,
) -> Result<(), AppError> {
    store.delete_group(&group_id)
}

#[tauri::command]
fn record_recent_target(
    store: State<'_, assets::AssetStore>,
    target: String,
) -> Result<(), AppError> {
    store.record_recent_target(&target)
}

#[tauri::command]
fn clear_recent_targets(store: State<'_, assets::AssetStore>) -> Result<(), AppError> {
    store.clear_recent_targets()
}

#[tauri::command]
fn export_connection_assets(
    store: State<'_, assets::AssetStore>,
    path: String,
) -> Result<AssetTransferSummary, AppError> {
    store.export_to(std::path::Path::new(&path))
}

#[tauri::command]
fn import_connection_assets(
    store: State<'_, assets::AssetStore>,
    path: String,
) -> Result<AssetTransferSummary, AppError> {
    store.import_from(std::path::Path::new(&path))
}

#[tauri::command]
fn list_host_keys(app: AppHandle) -> Result<Vec<known_hosts::HostKeyRecord>, AppError> {
    known_hosts::KnownHostsStore::new(known_hosts_path(&app)?).list()
}

#[tauri::command]
fn delete_host_key(app: AppHandle, host: String, port: u16) -> Result<(), AppError> {
    known_hosts::KnownHostsStore::new(known_hosts_path(&app)?).delete(&host, port)
}

#[tauri::command]
fn clear_host_keys(app: AppHandle) -> Result<(), AppError> {
    known_hosts::KnownHostsStore::new(known_hosts_path(&app)?).clear()
}

#[tauri::command]
fn create_mock_session(
    app: AppHandle,
    registry: State<'_, SessionRegistry>,
) -> Result<SessionState, AppError> {
    let session_id = Uuid::new_v4().to_string();
    let started_at = Utc::now().to_rfc3339();
    let (cancellation, cancellation_receiver) = oneshot::channel();
    let (completion, completion_receiver) = oneshot::channel();
    registry.insert_mock(session_id.clone(), cancellation, completion_receiver)?;

    let task_session_id = session_id.clone();
    let task_app = app.clone();
    tauri::async_runtime::spawn(async move {
        run_mock_session(task_app, task_session_id, cancellation_receiver).await;
        let _ = completion.send(());
    });

    Ok(SessionState {
        id: session_id,
        title: "架构验证会话".to_owned(),
        status: SessionStatus::Connected,
        started_at,
        backend: SessionBackendKind::Ssh,
    })
}

async fn run_mock_session(app: AppHandle, session_id: String, cancellation: oneshot::Receiver<()>) {
    time::sleep(time::Duration::from_millis(100)).await;
    let status = SessionStatusPayload {
        session_id: session_id.clone(),
        status: SessionStatus::Connected,
        message: None,
        reason_code: None,
        retryable: false,
        intentional: false,
    };
    if let Err(error) = app.emit(SESSION_STATUS_EVENT, status) {
        log::warn!("failed to emit mock session status: {error}");
        return;
    }

    let welcome = concat!(
        "\u{1b}[38;2;50;215;168mTerminalT mock session ready.\u{1b}[0m\r\n",
        "IPC protocol v1 · UTF-8: 中文 / 🚀\r\n",
        "\u{1b}[36mterminalt\u{1b}[0m $ "
    );
    if let Err(error) = emit_output(&app, &session_id, welcome.as_bytes().to_vec()) {
        log::warn!("{}: {}", error.code, error.message);
        return;
    }

    let _ = cancellation.await;
}

#[tauri::command]
fn write_mock_session(
    app: AppHandle,
    registry: State<'_, SessionRegistry>,
    session_id: String,
    data: Vec<u8>,
) -> Result<(), AppError> {
    if !registry.contains(&session_id)? {
        return Err(AppError::session_not_found(&session_id));
    }

    emit_output(&app, &session_id, data.clone())?;
    if data.as_slice() == b"\r" {
        emit_output(&app, &session_id, b"\n\x1b[36mterminalt\x1b[0m $ ".to_vec())?;
    }
    Ok(())
}

#[tauri::command]
fn write_session(
    registry: State<'_, SessionRegistry>,
    session_id: String,
    data: Vec<u8>,
) -> Result<(), AppError> {
    registry.write_data(&session_id, data)
}

#[tauri::command]
fn detect_local_shells() -> Vec<DetectedLocalShell> {
    local_pty::detect_local_shells()
}

#[tauri::command]
fn list_local_profiles(
    store: State<'_, local_pty::LocalProfileStore>,
) -> Result<LocalProfileSnapshot, AppError> {
    store.load()
}

#[tauri::command]
fn save_local_profile(
    store: State<'_, local_pty::LocalProfileStore>,
    request: SaveLocalProfileRequest,
) -> Result<LocalTerminalProfile, AppError> {
    store.save_profile(request)
}

#[tauri::command]
fn delete_local_profile(
    store: State<'_, local_pty::LocalProfileStore>,
    profile_id: String,
) -> Result<(), AppError> {
    store.delete_profile(&profile_id)
}

#[tauri::command]
fn set_default_local_profile(
    store: State<'_, local_pty::LocalProfileStore>,
    profile_id: Option<String>,
) -> Result<LocalProfileSnapshot, AppError> {
    store.set_default_profile(profile_id)
}

#[tauri::command]
async fn start_local_session(
    app: AppHandle,
    store: State<'_, local_pty::LocalProfileStore>,
    request: StartLocalSessionRequest,
) -> Result<SessionState, AppError> {
    local_pty::start_local_session(app, &store, request).await
}

#[tauri::command]
async fn restart_local_session(
    app: AppHandle,
    store: State<'_, local_pty::LocalProfileStore>,
    session_id: String,
    request: StartLocalSessionRequest,
) -> Result<SessionState, AppError> {
    local_pty::restart_local_session(app, &store, session_id, request).await
}

#[tauri::command]
fn resize_mock_session(
    registry: State<'_, SessionRegistry>,
    session_logs: State<'_, session_log::SessionLogRegistry>,
    session_id: String,
    columns: u16,
    rows: u16,
) -> Result<(), AppError> {
    registry.resize(&session_id, columns, rows)?;
    session_logs.record_resize(&session_id, columns, rows);
    Ok(())
}

#[tauri::command]
fn resize_session(
    registry: State<'_, SessionRegistry>,
    session_logs: State<'_, session_log::SessionLogRegistry>,
    session_id: String,
    columns: u16,
    rows: u16,
) -> Result<(), AppError> {
    registry.resize(&session_id, columns, rows)?;
    session_logs.record_resize(&session_id, columns, rows);
    Ok(())
}

#[tauri::command]
fn close_mock_session(
    app: AppHandle,
    registry: State<'_, SessionRegistry>,
    session_id: String,
) -> Result<(), AppError> {
    registry.close(&session_id)?;
    let payload = SessionStatusPayload {
        session_id,
        status: SessionStatus::Disconnected,
        message: Some("会话已关闭".to_owned()),
        reason_code: Some("USER-CLOSED"),
        retryable: false,
        intentional: true,
    };
    app.emit(SESSION_STATUS_EVENT, payload)
        .map_err(|error| AppError::event_delivery_failed(SESSION_STATUS_EVENT, error))
}

#[tauri::command]
fn close_session(registry: State<'_, SessionRegistry>, session_id: String) -> Result<(), AppError> {
    registry.close(&session_id)
}

#[tauri::command]
async fn list_remote_directory(
    registry: State<'_, SessionRegistry>,
    session_id: String,
    path: Option<String>,
    cursor: Option<String>,
) -> Result<RemoteDirectoryListing, AppError> {
    let path = path.unwrap_or_else(|| ".".to_owned());
    if path.len() > 4096 || path.contains('\0') {
        return Err(AppError::validation("远端路径无效"));
    }
    if cursor
        .as_ref()
        .is_some_and(|value| value.parse::<usize>().is_err())
    {
        return Err(AppError::validation("目录加载游标无效"));
    }
    registry
        .list_remote_directory(&session_id, path, cursor)
        .await
}

fn validate_remote_name(name: &str) -> Result<String, AppError> {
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

fn validate_remote_path(path: &str) -> Result<String, AppError> {
    let path = path.trim();
    if !path.starts_with('/') || path.len() > 4096 || path.contains('\0') {
        return Err(AppError::validation("远端路径无效"));
    }
    Ok(path.to_owned())
}

fn validate_destructive_remote_path(path: &str) -> Result<String, AppError> {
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

#[tauri::command]
async fn create_remote_directory(
    registry: State<'_, SessionRegistry>,
    session_id: String,
    parent_path: String,
    name: String,
) -> Result<(), AppError> {
    let name = validate_remote_name(&name)?;
    let parent_path = validate_remote_path(&parent_path)?;
    registry
        .create_remote_directory(&session_id, parent_path, name)
        .await
}

#[tauri::command]
async fn rename_remote_entry(
    registry: State<'_, SessionRegistry>,
    session_id: String,
    path: String,
    new_name: String,
) -> Result<(), AppError> {
    let new_name = validate_remote_name(&new_name)?;
    let path = validate_remote_path(&path)?;
    registry
        .rename_remote_entry(&session_id, path, new_name)
        .await
}

#[tauri::command]
async fn delete_remote_entries(
    registry: State<'_, SessionRegistry>,
    session_id: String,
    paths: Vec<String>,
    recursive: bool,
) -> Result<(), AppError> {
    if paths.is_empty() || paths.len() > 5000 {
        return Err(AppError::validation("请选择 1～5000 个远端对象"));
    }
    let paths = paths
        .iter()
        .map(|path| validate_destructive_remote_path(path))
        .collect::<Result<Vec<_>, AppError>>()?;
    registry
        .delete_remote_entries(&session_id, paths, recursive)
        .await
}

#[tauri::command]
async fn change_remote_permissions(
    registry: State<'_, SessionRegistry>,
    session_id: String,
    paths: Vec<String>,
    mode: u32,
    recursive: bool,
) -> Result<(), AppError> {
    if paths.is_empty() || paths.len() > 5000 || mode > 0o7777 {
        return Err(AppError::validation("权限或远端对象数量无效"));
    }
    let paths = paths
        .iter()
        .map(|path| validate_remote_path(path))
        .collect::<Result<Vec<_>, AppError>>()?;
    registry
        .change_remote_permissions(&session_id, paths, mode, recursive)
        .await
}

#[tauri::command]
async fn create_remote_symlink(
    registry: State<'_, SessionRegistry>,
    session_id: String,
    parent_path: String,
    name: String,
    target_path: String,
) -> Result<(), AppError> {
    let name = validate_remote_name(&name)?;
    let parent_path = validate_remote_path(&parent_path)?;
    let target_path = target_path.trim().to_owned();
    if target_path.is_empty() || target_path.len() > 4096 || target_path.contains('\0') {
        return Err(AppError::validation("软链接目标路径无效"));
    }
    registry
        .create_remote_symlink(&session_id, parent_path, name, target_path)
        .await
}

#[tauri::command]
async fn change_remote_ownership(
    registry: State<'_, SessionRegistry>,
    session_id: String,
    paths: Vec<String>,
    uid: Option<u32>,
    gid: Option<u32>,
    recursive: bool,
) -> Result<(), AppError> {
    if paths.is_empty() || paths.len() > 5000 || (uid.is_none() && gid.is_none()) {
        return Err(AppError::validation("属主参数或远端对象数量无效"));
    }
    let paths = paths
        .iter()
        .map(|path| validate_remote_path(path))
        .collect::<Result<Vec<_>, AppError>>()?;
    registry
        .change_remote_ownership(&session_id, paths, uid, gid, recursive)
        .await
}

#[tauri::command]
async fn read_remote_text(
    registry: State<'_, SessionRegistry>,
    session_id: String,
    path: String,
) -> Result<models::RemoteTextFile, AppError> {
    registry.read_remote_text(&session_id, path).await
}

#[tauri::command]
async fn save_remote_text(
    registry: State<'_, SessionRegistry>,
    session_id: String,
    path: String,
    content: String,
    expected_version: String,
    overwrite: bool,
) -> Result<models::RemoteTextFile, AppError> {
    registry
        .save_remote_text(&session_id, path, content, expected_version, overwrite)
        .await
}

#[tauri::command]
async fn collect_server_metrics(
    registry: State<'_, SessionRegistry>,
    session_id: String,
) -> Result<models::ServerMetricsSnapshot, AppError> {
    registry.collect_metrics(&session_id).await
}

#[tauri::command]
async fn list_remote_processes(
    registry: State<'_, SessionRegistry>,
    session_id: String,
    limit: Option<u16>,
) -> Result<RemoteProcessList, AppError> {
    registry
        .list_remote_processes(&session_id, limit.unwrap_or(100))
        .await
}

#[tauri::command]
async fn signal_remote_process(
    registry: State<'_, SessionRegistry>,
    diagnostics: State<'_, diagnostics::DiagnosticLog>,
    session_id: String,
    pid: u32,
    signal: ProcessSignal,
) -> Result<(), AppError> {
    let result = registry
        .signal_remote_process(&session_id, pid, signal)
        .await;
    let code = result.as_ref().err().map(|e| e.code);
    diagnostics.record(
        "remote-process-signal",
        code,
        &format!("session={session_id} pid={pid} signal={signal:?}"),
    );
    result
}

#[tauri::command]
async fn batch_exec_remote_commands(
    app: AppHandle,
    operations: State<'_, OperationRegistry>,
    diagnostics: State<'_, diagnostics::DiagnosticLog>,
    request: BatchExecRequest,
) -> Result<BatchExecResult, AppError> {
    if request.operation_id.trim().is_empty() || request.operation_id.len() > 128 {
        return Err(AppError::operations(
            "BATCH-EXEC-INVALID",
            "批量执行操作 ID 无效",
            "invalid operation_id",
            false,
        ));
    }
    if request.command.trim().is_empty()
        || request.command.len() > 16_384
        || request.command.contains('\0')
    {
        return Err(AppError::operations(
            "BATCH-EXEC-INVALID",
            "批量执行命令不能为空、包含 NUL 字符或超过 16 KiB 上限",
            "invalid command payload",
            false,
        ));
    }
    if request.session_ids.is_empty() || request.session_ids.len() > 50 {
        return Err(AppError::operations(
            "BATCH-EXEC-INVALID",
            "请选择 1～50 个目标会话",
            "session_ids count must be 1..=50",
            false,
        ));
    }
    let mut seen = std::collections::HashSet::new();
    let mut session_ids = Vec::with_capacity(request.session_ids.len());
    for id in &request.session_ids {
        let trimmed = id.trim();
        if trimmed.is_empty() || trimmed.len() > 128 {
            return Err(AppError::operations(
                "BATCH-EXEC-INVALID",
                "存在无效的会话 ID",
                "empty or oversized session id",
                false,
            ));
        }
        if seen.insert(trimmed.to_owned()) {
            session_ids.push(trimmed.to_owned());
        }
    }

    let timeout_secs = request.timeout_seconds.unwrap_or(30).clamp(1, 300);
    let max_output_bytes = request
        .max_output_bytes
        .unwrap_or(256 * 1024)
        .clamp(4 * 1024, 1024 * 1024);
    let timeout = time::Duration::from_secs(timeout_secs);

    let cancel_rx = operations.register(request.operation_id.clone())?;
    let (cancel_tx, cancel_watch) = tokio::sync::watch::channel(false);
    let cancel_watcher = tauri::async_runtime::spawn(async move {
        let _ = cancel_rx.await;
        let _ = cancel_tx.send(true);
    });

    let started = std::time::Instant::now();
    let semaphore = std::sync::Arc::new(tokio::sync::Semaphore::new(20));
    let mut join_set = tokio::task::JoinSet::new();
    let command = std::sync::Arc::new(request.command);

    for (index, sid) in session_ids.iter().enumerate() {
        let app_handle = app.clone();
        let session_id = sid.clone();
        let cmd = std::sync::Arc::clone(&command);
        let sem = std::sync::Arc::clone(&semaphore);
        let mut watch_rx = cancel_watch.clone();
        join_set.spawn(async move {
            let _permit = match sem.acquire_owned().await {
                Ok(p) => p,
                Err(_) => {
                    return (
                        index,
                        RemoteExecHostResult {
                            session_id,
                            status: RemoteExecStatus::Cancelled,
                            exit_code: None,
                            stdout: String::new(),
                            stderr: String::new(),
                            truncated: false,
                            duration_ms: 0,
                            error_code: Some("OPERATION-CANCELLED".to_owned()),
                            error_message: Some("操作已取消".to_owned()),
                        },
                    );
                }
            };
            if *watch_rx.borrow() {
                return (
                    index,
                    RemoteExecHostResult {
                        session_id,
                        status: RemoteExecStatus::Cancelled,
                        exit_code: None,
                        stdout: String::new(),
                        stderr: String::new(),
                        truncated: false,
                        duration_ms: 0,
                        error_code: Some("OPERATION-CANCELLED".to_owned()),
                        error_message: Some("操作已取消".to_owned()),
                    },
                );
            }

            let (host_cancel_tx, host_cancel_rx) = oneshot::channel();
            let forwarder = tauri::async_runtime::spawn(async move {
                if watch_rx.changed().await.is_ok() && *watch_rx.borrow() {
                    let _ = host_cancel_tx.send(());
                }
            });

            let result = app_handle
                .state::<SessionRegistry>()
                .exec_remote_command(
                    &session_id,
                    (*cmd).clone(),
                    timeout,
                    max_output_bytes,
                    host_cancel_rx,
                )
                .await;
            forwarder.abort();

            let host_result = match result {
                Ok(r) => r,
                Err(err) => {
                    let status = match err.code {
                        "SESSION-NOT-FOUND" => RemoteExecStatus::Disconnected,
                        "LOCAL-PTY-UNSUPPORTED" => RemoteExecStatus::Unsupported,
                        "OPERATION-CANCELLED" => RemoteExecStatus::Cancelled,
                        _ => RemoteExecStatus::Failed,
                    };
                    RemoteExecHostResult {
                        session_id,
                        status,
                        exit_code: None,
                        stdout: String::new(),
                        stderr: String::new(),
                        truncated: false,
                        duration_ms: 0,
                        error_code: Some(err.code.to_owned()),
                        error_message: Some(err.message),
                    }
                }
            };
            (index, host_result)
        });
    }

    let mut ordered: Vec<Option<RemoteExecHostResult>> = vec![None; session_ids.len()];
    while let Some(joined) = join_set.join_next().await {
        if let Ok((index, host_result)) = joined {
            if index < ordered.len() {
                ordered[index] = Some(host_result);
            }
        }
    }
    let _ = operations.finish(&request.operation_id);
    cancel_watcher.abort();
    let _ = cancel_watch.has_changed();

    let results: Vec<RemoteExecHostResult> = ordered
        .into_iter()
        .enumerate()
        .map(|(index, item)| {
            item.unwrap_or_else(|| RemoteExecHostResult {
                session_id: session_ids[index].clone(),
                status: RemoteExecStatus::Failed,
                exit_code: None,
                stdout: String::new(),
                stderr: String::new(),
                truncated: false,
                duration_ms: 0,
                error_code: Some("BATCH-EXEC-FAILED".to_owned()),
                error_message: Some("执行任务未能完成".to_owned()),
            })
        })
        .collect();

    let total = results.len();
    let succeeded = results
        .iter()
        .filter(|item| item.status == RemoteExecStatus::Succeeded)
        .count();
    let failed = total.saturating_sub(succeeded);
    let duration_ms = started.elapsed().as_millis() as u64;

    diagnostics.record(
        "batch-exec",
        None,
        &format!(
            "operation={} total={} succeeded={} failed={} duration_ms={}",
            request.operation_id, total, succeeded, failed, duration_ms
        ),
    );

    Ok(BatchExecResult {
        operation_id: request.operation_id,
        total,
        succeeded,
        failed,
        duration_ms,
        results,
    })
}

#[tauri::command]
fn start_session_log(
    registry: State<'_, session_log::SessionLogRegistry>,
    request: StartSessionLogRequest,
) -> Result<SessionLogStatus, AppError> {
    registry.start(request)
}

#[tauri::command]
async fn stop_session_log(
    registry: State<'_, session_log::SessionLogRegistry>,
    session_id: String,
    format: SessionLogFormat,
) -> Result<SessionLogStatus, AppError> {
    registry.stop(&session_id, format).await
}

#[tauri::command]
fn list_session_logs(
    registry: State<'_, session_log::SessionLogRegistry>,
    session_id: Option<String>,
) -> Result<Vec<SessionLogStatus>, AppError> {
    registry.list(session_id.as_deref())
}

#[tauri::command]
fn export_session_scrollback(
    registry: State<'_, session_log::SessionLogRegistry>,
    path: String,
    content: String,
) -> Result<ScrollbackExportSummary, AppError> {
    registry.export_scrollback(&path, &content)
}

#[tauri::command]
async fn read_cast_recording(path: String) -> Result<CastRecordingData, AppError> {
    tauri::async_runtime::spawn_blocking(move || session_log::read_cast_recording(&path))
        .await
        .map_err(|error| {
            AppError::session_log(
                "SESSION-LOG-IO-FAILED",
                "读取 .cast 录制任务失败",
                error.to_string(),
                false,
            )
        })?
}

#[tauri::command]
async fn start_transfer(
    registry: State<'_, SessionRegistry>,
    session_id: String,
    direction: TransferDirection,
    sources: Vec<String>,
    target_directory: String,
    conflict_policy: TransferConflictPolicy,
    bandwidth_limit_kbps: Option<u64>,
) -> Result<TransferTask, AppError> {
    if sources.is_empty()
        || sources.len() > 5000
        || sources
            .iter()
            .any(|source| source.trim().is_empty() || source.len() > 4096 || source.contains('\0'))
        || target_directory.trim().is_empty()
        || target_directory.len() > 4096
        || target_directory.contains('\0')
    {
        return Err(AppError::validation("传输源、目标或批量数量无效"));
    }
    if matches!(direction, TransferDirection::Upload) {
        validate_remote_path(&target_directory)?;
    } else {
        for source in &sources {
            validate_remote_path(source)?;
        }
    }
    let limit = bandwidth_limit_kbps.unwrap_or(0).min(1_000_000);
    registry
        .start_transfer(
            &session_id,
            direction,
            sources,
            target_directory,
            conflict_policy,
            limit,
        )
        .await
}

#[tauri::command]
fn pause_transfer(
    registry: State<'_, SessionRegistry>,
    session_id: String,
    task_id: String,
) -> Result<(), AppError> {
    registry.pause_transfer(&session_id, task_id)
}

#[tauri::command]
fn resume_transfer(
    registry: State<'_, SessionRegistry>,
    session_id: String,
    task_id: String,
) -> Result<(), AppError> {
    registry.resume_transfer(&session_id, task_id)
}

#[tauri::command]
fn pause_all_transfers(
    registry: State<'_, SessionRegistry>,
    session_id: String,
) -> Result<(), AppError> {
    registry.pause_all_transfers(&session_id)
}

#[tauri::command]
fn resume_all_transfers(
    registry: State<'_, SessionRegistry>,
    session_id: String,
) -> Result<(), AppError> {
    registry.resume_all_transfers(&session_id)
}

#[tauri::command]
fn set_transfer_bandwidth_limit(
    registry: State<'_, SessionRegistry>,
    session_id: String,
    task_id: String,
    bandwidth_limit_kbps: u64,
) -> Result<(), AppError> {
    registry.set_transfer_bandwidth_limit(&session_id, task_id, bandwidth_limit_kbps.min(1_000_000))
}

#[tauri::command]
fn set_transfer_concurrency(
    limiter: State<'_, transfer_registry::TransferLimiter>,
    max_concurrency: u8,
) -> Result<(), AppError> {
    if !(1..=8).contains(&max_concurrency) {
        return Err(AppError::validation("并发传输上限必须为 1～8"));
    }
    limiter.set_max_concurrency(usize::from(max_concurrency));
    Ok(())
}

#[tauri::command]
fn respond_transfer_conflict(
    broker: State<'_, transfer_registry::TransferConflictBroker>,
    response: TransferConflictResponse,
) -> Result<(), AppError> {
    broker.respond(response)
}

#[tauri::command]
async fn list_local_directory(
    app: AppHandle,
    path: Option<String>,
) -> Result<LocalDirectoryListing, AppError> {
    let fallback = app.path().download_dir().ok();
    remote_watch::list_local_directory(path, fallback).await
}

#[tauri::command]
async fn create_local_directory(parent_path: String, name: String) -> Result<(), AppError> {
    remote_watch::create_local_directory(parent_path, name).await
}

#[tauri::command]
fn list_sftp_bookmarks(
    store: State<'_, transfer_registry::SftpBookmarkStore>,
    connection_id: Option<String>,
) -> Result<Vec<SftpBookmark>, AppError> {
    store.list(connection_id.as_deref())
}

#[tauri::command]
fn save_sftp_bookmark(
    store: State<'_, transfer_registry::SftpBookmarkStore>,
    request: SaveSftpBookmarkRequest,
) -> Result<SftpBookmark, AppError> {
    store.save(request)
}

#[tauri::command]
fn delete_sftp_bookmark(
    store: State<'_, transfer_registry::SftpBookmarkStore>,
    bookmark_id: String,
) -> Result<(), AppError> {
    store.delete(&bookmark_id)
}

#[tauri::command]
async fn open_remote_in_external_editor(
    app: AppHandle,
    watches: State<'_, remote_watch::RemoteWatchRegistry>,
    settings_store: State<'_, settings::SettingsStore>,
    session_id: String,
    remote_path: String,
) -> Result<RemoteWatchEntry, AppError> {
    let editor_command = app
        .path()
        .download_dir()
        .ok()
        .and_then(|dir| settings_store.load(&dir).ok())
        .map(|s| s.external_editor_command)
        .unwrap_or_default();
    let host: std::sync::Arc<dyn remote_watch::RemoteWatchHost> =
        std::sync::Arc::new(remote_watch::TauriRemoteWatchHost::new(app));
    watches
        .open_in_external_editor(host, session_id, remote_path, editor_command, true)
        .await
}

#[tauri::command]
fn list_remote_watches(
    watches: State<'_, remote_watch::RemoteWatchRegistry>,
    session_id: Option<String>,
) -> Result<Vec<RemoteWatchEntry>, AppError> {
    watches.list(session_id.as_deref())
}

#[tauri::command]
async fn resolve_remote_watch_conflict(
    watches: State<'_, remote_watch::RemoteWatchRegistry>,
    watch_id: String,
    action: RemoteWatchConflictAction,
) -> Result<RemoteWatchEntry, AppError> {
    watches.resolve_conflict(&watch_id, action).await
}

#[tauri::command]
async fn close_remote_watch(
    app: AppHandle,
    watches: State<'_, remote_watch::RemoteWatchRegistry>,
    watch_id: String,
) -> Result<(), AppError> {
    let host: std::sync::Arc<dyn remote_watch::RemoteWatchHost> =
        std::sync::Arc::new(remote_watch::TauriRemoteWatchHost::new(app));
    watches.close_watch(Some(&host), &watch_id).await
}

#[tauri::command]
fn cancel_transfer(
    registry: State<'_, SessionRegistry>,
    session_id: String,
    task_id: String,
) -> Result<(), AppError> {
    registry.cancel_transfer(&session_id, task_id)
}

#[tauri::command]
fn list_transfer_tasks(
    registry: State<'_, transfer_registry::TransferRegistry>,
    session_id: String,
) -> Result<Vec<TransferTask>, AppError> {
    registry.list(&session_id)
}

#[tauri::command]
fn clear_completed_transfers(
    registry: State<'_, transfer_registry::TransferRegistry>,
    session_id: String,
) -> Result<(), AppError> {
    registry.clear_finished(&session_id)
}

#[allow(clippy::too_many_arguments)]
#[tauri::command]
async fn inspect_ssh_host_key(
    app: AppHandle,
    operations: State<'_, OperationRegistry>,
    operation_id: String,
    host: String,
    port: u16,
    timeout_seconds: u64,
    proxy: Option<models::ProxyRequest>,
    compression: Option<bool>,
    algorithm_policy: Option<SshAlgorithmPolicy>,
) -> Result<HostKeyInspection, AppError> {
    let host = host.trim().to_owned();
    if host.is_empty() {
        return Err(AppError::validation("请输入主机地址"));
    }
    if !(5..=60).contains(&timeout_seconds) {
        return Err(AppError::validation("连接超时必须为 5～60 秒"));
    }
    emit_progress(
        &app,
        &operation_id,
        SessionStatus::HostKeyCheck,
        "正在获取服务器指纹",
    );
    let cancellation = operations.register(operation_id.clone())?;
    let known_hosts_path = known_hosts_path(&app)?;
    let result = tokio::select! {
        result = ssh_client::inspect_host_key(
            &host,
            port,
            time::Duration::from_secs(timeout_seconds),
            known_hosts_path,
            proxy.as_ref(),
            compression.unwrap_or(false),
            algorithm_policy.unwrap_or_default(),
        ) => result,
        _ = cancellation => Err(AppError::cancelled()),
    };
    operations.finish(&operation_id)?;
    result
}

#[tauri::command]
async fn inspect_saved_ssh_host_key(
    app: AppHandle,
    operations: State<'_, OperationRegistry>,
    store: State<'_, assets::AssetStore>,
    operation_id: String,
    connection_id: String,
    temporary_secret: Option<String>,
    keepalive: Option<KeepaliveSettings>,
) -> Result<HostKeyInspection, AppError> {
    let request =
        prepare_saved_connection(&app, &store, &connection_id, temporary_secret, keepalive)?;
    emit_progress(
        &app,
        &operation_id,
        SessionStatus::HostKeyCheck,
        "正在验证网络路径并获取目标指纹",
    );
    let cancellation = operations.register(operation_id.clone())?;
    let result = tokio::select! {
        result = ssh_client::inspect_route_host_key(
            app.clone(), operation_id.clone(), request, known_hosts_path(&app)?,
        ) => result,
        _ = cancellation => Err(AppError::cancelled()),
    };
    operations.finish(&operation_id)?;
    result
}

#[tauri::command]
async fn test_ssh_connection(
    app: AppHandle,
    operations: State<'_, OperationRegistry>,
    operation_id: String,
    request: ConnectionRequest,
    approval: HostKeyApproval,
) -> Result<ConnectionTestResult, AppError> {
    emit_progress(
        &app,
        &operation_id,
        SessionStatus::Connecting,
        "正在建立 SSH 连接",
    );
    emit_progress(
        &app,
        &operation_id,
        SessionStatus::Authenticating,
        "正在验证认证信息",
    );
    let cancellation = operations.register(operation_id.clone())?;
    let known_hosts_path = known_hosts_path(&app)?;
    let result = tokio::select! {
        result = ssh_client::test_connection(
            app.clone(),
            operation_id.clone(),
            request,
            approval,
            known_hosts_path,
        ) => result,
        _ = cancellation => Err(AppError::cancelled()),
    };
    operations.finish(&operation_id)?;
    if result.is_err() {
        emit_progress(&app, &operation_id, SessionStatus::Failed, "连接测试失败");
    }
    result
}

#[tauri::command]
async fn connect_ssh(
    app: AppHandle,
    operations: State<'_, OperationRegistry>,
    operation_id: String,
    request: ConnectionRequest,
    approval: HostKeyApproval,
) -> Result<SessionState, AppError> {
    connect_ssh_with_pool_key(app, operations, operation_id, request, approval, None).await
}

async fn connect_ssh_with_pool_key(
    app: AppHandle,
    operations: State<'_, OperationRegistry>,
    operation_id: String,
    request: ConnectionRequest,
    approval: HostKeyApproval,
    pool_key: Option<String>,
) -> Result<SessionState, AppError> {
    let setup_timeout = connection_setup_timeout(&request);
    emit_progress(
        &app,
        &operation_id,
        SessionStatus::Connecting,
        "正在建立 SSH 连接",
    );
    emit_progress(
        &app,
        &operation_id,
        SessionStatus::Authenticating,
        "正在认证并创建远程 Shell",
    );
    let cancellation = operations.register(operation_id.clone())?;
    let known_hosts_path = known_hosts_path(&app)?;
    let result = tokio::select! {
        result = time::timeout(
            setup_timeout,
            async {
                match pool_key {
                    Some(pool_key) => ssh_client::start_pooled_session(
                        app.clone(), operation_id.clone(), request, approval, known_hosts_path, pool_key,
                    ).await,
                    None => ssh_client::start_session(
                        app.clone(), operation_id.clone(), request, approval, known_hosts_path,
                    ).await,
                }
            },
        ) => result.map_err(|_| AppError::ssh(
            "CONNECTION-TIMEOUT",
            "连接超时，请检查主机、端口和防火墙",
            "SSH session setup exceeded the configured timeout",
            true,
        ))?,
        _ = cancellation => Err(AppError::cancelled()),
    };
    operations.finish(&operation_id)?;
    if result.is_err() {
        emit_progress(
            &app,
            &operation_id,
            SessionStatus::Failed,
            "SSH 会话建立失败",
        );
    }
    result
}

#[tauri::command]
async fn test_saved_connection(
    app: AppHandle,
    operations: State<'_, OperationRegistry>,
    store: State<'_, assets::AssetStore>,
    operation_id: String,
    request: SavedSessionRequest,
) -> Result<ConnectionTestResult, AppError> {
    let connection = prepare_saved_connection(
        &app,
        &store,
        &request.connection_id,
        request.temporary_secret,
        request.keepalive,
    )?;
    test_ssh_connection(app, operations, operation_id, connection, request.approval).await
}

#[tauri::command]
async fn connect_saved_connection(
    app: AppHandle,
    operations: State<'_, OperationRegistry>,
    store: State<'_, assets::AssetStore>,
    operation_id: String,
    request: SavedSessionRequest,
) -> Result<SessionState, AppError> {
    let connection = prepare_saved_connection(
        &app,
        &store,
        &request.connection_id,
        request.temporary_secret,
        request.keepalive,
    )?;
    let pool_key = saved_pool_key(
        &request.connection_id,
        &connection,
        &request.approval.fingerprint_sha256,
    );
    let session = connect_ssh_with_pool_key(
        app.clone(),
        operations,
        operation_id,
        connection,
        request.approval,
        Some(pool_key),
    )
    .await?;
    for tunnel in store.automatic_tunnels(&request.connection_id)? {
        if let Err(error) = app
            .state::<SessionRegistry>()
            .start_tunnel(&session.id, tunnel)
            .await
        {
            log::warn!(
                "automatic tunnel start failed: {}: {}",
                error.code,
                error.message
            );
        }
    }
    if let Err(error) = store.mark_connected(&request.connection_id) {
        log::warn!("failed to update last-connected timestamp: {}", error.code);
    }
    Ok(session)
}

#[tauri::command]
async fn reconnect_ssh(
    app: AppHandle,
    operations: State<'_, OperationRegistry>,
    operation_id: String,
    session_id: String,
    request: ConnectionRequest,
    approval: HostKeyApproval,
) -> Result<SessionState, AppError> {
    reconnect_ssh_with_pool_key(
        app,
        operations,
        operation_id,
        session_id,
        request,
        approval,
        None,
    )
    .await
}

async fn reconnect_ssh_with_pool_key(
    app: AppHandle,
    operations: State<'_, OperationRegistry>,
    operation_id: String,
    session_id: String,
    request: ConnectionRequest,
    approval: HostKeyApproval,
    pool_key: Option<String>,
) -> Result<SessionState, AppError> {
    let setup_timeout = connection_setup_timeout(&request);
    emit_progress(
        &app,
        &operation_id,
        SessionStatus::Connecting,
        "正在建立新的 SSH 会话",
    );
    let cancellation = operations.register(operation_id.clone())?;
    let known_hosts_path = known_hosts_path(&app)?;
    let result = tokio::select! {
        result = time::timeout(
            setup_timeout,
            async {
                match pool_key {
                    Some(pool_key) => ssh_client::reconnect_pooled_session(
                        app.clone(), operation_id.clone(), request, approval, known_hosts_path,
                        session_id, pool_key,
                    ).await,
                    None => ssh_client::reconnect_session(
                        app.clone(), operation_id.clone(), request, approval, known_hosts_path,
                        session_id,
                    ).await,
                }
            },
        ) => result.map_err(|_| AppError::ssh(
            "CONNECTION-TIMEOUT",
            "重新连接超时，请检查网络和服务器状态",
            "SSH reconnect setup exceeded the configured timeout",
            true,
        ))?,
        _ = cancellation => Err(AppError::cancelled()),
    };
    operations.finish(&operation_id)?;
    if result.is_err() {
        emit_progress(&app, &operation_id, SessionStatus::Failed, "重新连接失败");
    }
    result
}

#[tauri::command]
async fn reconnect_saved_connection(
    app: AppHandle,
    operations: State<'_, OperationRegistry>,
    store: State<'_, assets::AssetStore>,
    operation_id: String,
    request: ReconnectSavedSessionRequest,
) -> Result<SessionState, AppError> {
    let connection = prepare_saved_connection(
        &app,
        &store,
        &request.connection_id,
        request.temporary_secret,
        request.keepalive,
    )?;
    let pool_key = saved_pool_key(
        &request.connection_id,
        &connection,
        &request.approval.fingerprint_sha256,
    );
    let session = reconnect_ssh_with_pool_key(
        app,
        operations,
        operation_id,
        request.session_id,
        connection,
        request.approval,
        Some(pool_key),
    )
    .await?;
    if let Err(error) = store.mark_connected(&request.connection_id) {
        log::warn!("failed to update last-connected timestamp: {}", error.code);
    }
    Ok(session)
}

#[tauri::command]
async fn auto_reconnect_saved_connection(
    app: AppHandle,
    operations: State<'_, OperationRegistry>,
    store: State<'_, assets::AssetStore>,
    operation_id: String,
    session_id: String,
    connection_id: String,
    keepalive: Option<KeepaliveSettings>,
) -> Result<SessionState, AppError> {
    let connection = prepare_saved_connection(&app, &store, &connection_id, None, keepalive)?;
    if requires_interactive_authentication(&connection) {
        return Err(AppError::workspace(
            "RECONNECT-NOT-ALLOWED",
            "该连接需要交互认证，请手动重新连接",
            "keyboard-interactive authentication cannot run during automatic reconnect",
            false,
        ));
    }
    let cancellation = operations.register(operation_id.clone())?;
    let inspection = tokio::select! {
        result = ssh_client::inspect_route_host_key(
            app.clone(), operation_id.clone(), connection.clone(), known_hosts_path(&app)?,
        ) => result,
        _ = cancellation => Err(AppError::cancelled()),
    };
    operations.finish(&operation_id)?;
    let inspection = inspection?;
    if inspection.status != HostKeyStatus::Trusted {
        return Err(AppError::workspace(
            "RECONNECT-NOT-ALLOWED",
            "自动重连已停止，需要重新确认主机密钥",
            format!("host key status is {:?}", inspection.status),
            false,
        ));
    }
    let approval = HostKeyApproval {
        fingerprint_sha256: inspection.fingerprint_sha256,
        action: HostKeyAction::UseTrusted,
    };
    let pool_key = saved_pool_key(&connection_id, &connection, &approval.fingerprint_sha256);
    let session = reconnect_ssh_with_pool_key(
        app,
        operations,
        operation_id,
        session_id,
        connection,
        approval,
        Some(pool_key),
    )
    .await?;
    if let Err(error) = store.mark_connected(&connection_id) {
        log::warn!("failed to update last-connected timestamp: {}", error.code);
    }
    Ok(session)
}

fn requires_interactive_authentication(connection: &ConnectionRequest) -> bool {
    connection.auth_type == AuthType::KeyboardInteractive
        || connection
            .jump_hosts
            .iter()
            .any(|jump| requires_interactive_authentication(&jump.connection))
}

fn apply_keepalive(request: &mut ConnectionRequest, settings: Option<KeepaliveSettings>) {
    if let Some(settings) = settings {
        request.keepalive_enabled = settings.enabled;
        request.keepalive_seconds = settings.seconds;
    }
}

fn prepare_saved_connection(
    app: &AppHandle,
    store: &assets::AssetStore,
    connection_id: &str,
    temporary_secret: Option<String>,
    keepalive: Option<KeepaliveSettings>,
) -> Result<ConnectionRequest, AppError> {
    let mut route = store.connection_route_requests(connection_id, temporary_secret)?;
    let mut target = route
        .pop()
        .ok_or_else(|| AppError::asset_not_found("connection", connection_id))?;
    let trusted = known_hosts::KnownHostsStore::new(known_hosts_path(app)?)
        .list()?
        .into_iter()
        .map(|record| ((record.host, record.port), record.fingerprint_sha256))
        .collect::<std::collections::HashMap<_, _>>();
    let mut jump_hosts = Vec::with_capacity(route.len());
    for mut connection in route {
        apply_keepalive(&mut connection, keepalive);
        let expected_fingerprint = trusted
            .get(&(connection.host.clone(), connection.port))
            .cloned()
            .ok_or_else(|| {
                AppError::ssh(
                    "JUMP-HOST-FAILED",
                    format!("请先单独连接并信任跳板“{}”的服务器指纹", connection.name),
                    format!(
                        "jump host {}:{} has no trusted host key",
                        connection.host, connection.port
                    ),
                    false,
                )
            })?;
        jump_hosts.push(JumpHostRequest {
            connection,
            expected_fingerprint,
        });
    }
    apply_keepalive(&mut target, keepalive);
    target.jump_hosts = jump_hosts;
    Ok(target)
}

fn saved_pool_key(
    connection_id: &str,
    request: &ConnectionRequest,
    target_fingerprint: &str,
) -> String {
    use std::fmt::Write as _;

    let mut key = format!("saved:{connection_id}:target-key={target_fingerprint}");
    for jump in &request.jump_hosts {
        append_connection_pool_key(&mut key, &jump.connection);
        let _ = write!(key, ":host-key={}", jump.expected_fingerprint);
    }
    append_connection_pool_key(&mut key, request);
    key
}

fn append_connection_pool_key(key: &mut String, request: &ConnectionRequest) {
    use std::fmt::Write as _;

    let _ = write!(
        key,
        ":{}:{}:{}:{:?}:{:?}:{}:{}:{}:{}:{:?}",
        request.host,
        request.port,
        request.username,
        request.auth_type,
        request.proxy.as_ref().map(|proxy| (
            proxy.proxy_type,
            proxy.host.as_str(),
            proxy.port,
            proxy.username.as_deref()
        )),
        request.keepalive_enabled,
        request.keepalive_seconds,
        request.forward_agent,
        request.compression,
        request.algorithm_policy,
    );
}

fn connection_setup_timeout(request: &ConnectionRequest) -> time::Duration {
    std::iter::once(request)
        .chain(request.jump_hosts.iter().map(|jump| &jump.connection))
        .map(|connection| match connection.auth_type {
            models::AuthType::KeyboardInteractive => time::Duration::from_secs(150),
            _ => time::Duration::from_secs(connection.timeout_seconds),
        })
        .sum()
}

#[tauri::command]
fn respond_authentication_prompt(
    broker: State<'_, authentication::AuthenticationBroker>,
    response: AuthenticationPromptResponse,
) -> Result<(), AppError> {
    broker.respond(response)
}

#[tauri::command]
async fn list_ssh_agent_identities() -> Result<Vec<AgentIdentityInfo>, AppError> {
    ssh_client::list_agent_identities().await
}

#[tauri::command]
fn cancel_operation(
    operations: State<'_, OperationRegistry>,
    authentication: State<'_, authentication::AuthenticationBroker>,
    operation_id: String,
) -> Result<(), AppError> {
    authentication.cancel_operation(&operation_id)?;
    operations.cancel(&operation_id)
}

fn known_hosts_path(app: &AppHandle) -> Result<std::path::PathBuf, AppError> {
    app.path()
        .app_data_dir()
        .map(|path| path.join("known_hosts.json"))
        .map_err(|error| AppError::storage("无法确定服务器指纹存储位置", error.to_string()))
}

fn emit_progress(app: &AppHandle, operation_id: &str, status: SessionStatus, message: &str) {
    let _ = app.emit(
        CONNECTION_PROGRESS_EVENT,
        ConnectionProgressPayload {
            operation_id: operation_id.to_owned(),
            status,
            message: message.to_owned(),
        },
    );
}

fn emit_output(app: &AppHandle, session_id: &str, data: Vec<u8>) -> Result<(), AppError> {
    app.emit(
        SESSION_OUTPUT_EVENT,
        SessionOutputPayload {
            session_id: session_id.to_owned(),
            data,
        },
    )
    .map_err(|error| AppError::event_delivery_failed(SESSION_OUTPUT_EVENT, error))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let app = tauri::Builder::default()
        .manage(SessionRegistry::default())
        .manage(connection_pool::ConnectionPool::default())
        .manage(tunnel::TunnelRegistry::default())
        .manage(OperationRegistry::default())
        .manage(authentication::AuthenticationBroker::default())
        .manage(transfer_registry::TransferLimiter::default())
        .manage(transfer_registry::TransferConflictBroker::default())
        .manage(updater::UpdateStore::default())
        .manage(desktop_integration::AppExitState::default())
        .manage(desktop_integration::GlobalHotkeyManager::default())
        .manage(window_manager::DetachedWindowRegistry::default())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(|app| {
            let data_dir = app.path().app_data_dir()?;
            let asset_path = data_dir.join("connections.json");
            app.manage(assets::AssetStore::new(
                asset_path,
                credentials::system_vault(),
            ));
            let settings_store = settings::SettingsStore::new(data_dir.join("settings.json"));
            let mut initial_settings = settings::AppSettings::default();
            if let Ok(download_dir) = app.path().download_dir() {
                if let Ok(loaded_settings) = settings_store.load(&download_dir) {
                    app.state::<transfer_registry::TransferLimiter>()
                        .set_max_concurrency(usize::from(loaded_settings.transfer_max_concurrency));
                    initial_settings = loaded_settings;
                }
            }
            app.manage(settings_store);
            app.manage(workspace::WorkspaceStore::new(
                data_dir.join("workspace.json"),
            ));
            app.manage(quick_commands::QuickCommandStore::new(
                data_dir.join("quick-commands.json"),
            ));
            app.manage(transfer_registry::TransferRegistry::new(
                data_dir.join("transfers.json"),
            ));
            app.manage(transfer_registry::SftpBookmarkStore::new(
                data_dir.join("sftp-bookmarks.json"),
            ));
            app.manage(remote_watch::RemoteWatchRegistry::new(
                data_dir.join("remote-edit-temp"),
            ));
            app.manage(local_pty::LocalProfileStore::new(
                data_dir.join("local-profiles.json"),
            ));
            app.manage(serial::SerialProfileStore::new(
                data_dir.join("serial-profiles.json"),
            ));
            let logs_dir = data_dir.join("logs");
            app.manage(session_log::SessionLogRegistry::new(
                data_dir.clone(),
                logs_dir.clone(),
            ));
            let diagnostics = diagnostics::DiagnosticLog::new(logs_dir);
            diagnostics.record(
                "application-start",
                None,
                &format!(
                    "version={} platform={}",
                    env!("CARGO_PKG_VERSION"),
                    std::env::consts::OS
                ),
            );
            app.manage(diagnostics);
            if let Err(error) =
                desktop_integration::setup_system_tray(app.handle(), &initial_settings.language)
            {
                log::warn!("Tray setup skipped: {}: {}", error.code, error.message);
            }
            if let Err(error) =
                desktop_integration::sync_desktop_integration(app.handle(), &initial_settings)
            {
                log::warn!(
                    "Initial desktop integration sync warning: {}: {}",
                    error.code,
                    error.message
                );
            }
            if let Some(main_window) = app.get_webview_window("main") {
                let main_handle = app.handle().clone();
                let window_clone = main_window.clone();
                main_window.on_window_event(move |event| {
                    if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                        if main_handle
                            .state::<desktop_integration::AppExitState>()
                            .should_minimize_to_tray()
                        {
                            api.prevent_close();
                            let _ = window_clone.hide();
                        }
                    }
                });
            }
            if let Some(state) = app.state::<settings::SettingsStore>().load_window() {
                if let Some(window) = app.get_webview_window("main") {
                    let visible = window.available_monitors()?.iter().any(|monitor| {
                        let position = monitor.position();
                        let size = monitor.size();
                        state.x < position.x + size.width as i32
                            && state.y < position.y + size.height as i32
                            && state.x + state.width as i32 > position.x
                            && state.y + state.height as i32 > position.y
                    });
                    if visible {
                        let _ = window.set_position(tauri::PhysicalPosition::new(state.x, state.y));
                        let _ =
                            window.set_size(tauri::PhysicalSize::new(state.width, state.height));
                        if state.maximized {
                            let _ = window.maximize();
                        }
                    }
                }
            }
            if cfg!(debug_assertions) {
                app.handle().plugin(
                    tauri_plugin_log::Builder::default()
                        .level(log::LevelFilter::Info)
                        .build(),
                )?;
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            health_check,
            open_external_url,
            update_runtime_summary,
            check_for_update,
            download_update,
            cancel_update,
            install_update,
            load_settings,
            save_settings,
            save_window_state,
            load_workspace,
            save_workspace,
            load_quick_commands,
            save_quick_commands,
            export_quick_commands,
            import_quick_commands,
            diagnostics_path,
            clear_diagnostics,
            export_diagnostics,
            list_connection_assets,
            save_connection_profile,
            copy_connection_profile,
            delete_connection_profile,
            save_identity_profile,
            delete_identity_profile,
            toggle_connection_favorite,
            move_connections_to_group,
            delete_connections_batch,
            generate_ssh_key,
            deploy_ssh_public_key,
            preview_ssh_config_import,
            commit_ssh_config_import,
            save_tunnel_profile,
            copy_tunnel_profile,
            delete_tunnel_profile,
            list_runtime_tunnels,
            start_tunnel,
            stop_tunnel,
            save_connection_group,
            delete_connection_group,
            record_recent_target,
            clear_recent_targets,
            export_connection_assets,
            import_connection_assets,
            list_host_keys,
            delete_host_key,
            clear_host_keys,
            create_mock_session,
            write_mock_session,
            resize_mock_session,
            close_mock_session,
            write_session,
            resize_session,
            close_session,
            detect_local_shells,
            list_local_profiles,
            save_local_profile,
            delete_local_profile,
            set_default_local_profile,
            start_local_session,
            restart_local_session,
            list_serial_ports,
            list_serial_profiles,
            save_serial_profile,
            delete_serial_profile,
            start_serial_session,
            detect_container_targets,
            start_container_session,
            detach_workspace_tab,
            take_detached_tab_payload,
            merge_detached_tab,
            list_detached_windows,
            toggle_fullscreen,
            get_fullscreen,
            trigger_quake_toggle,
            list_remote_directory,
            create_remote_directory,
            rename_remote_entry,
            delete_remote_entries,
            change_remote_permissions,
            create_remote_symlink,
            change_remote_ownership,
            read_remote_text,
            save_remote_text,
            collect_server_metrics,
            list_remote_processes,
            signal_remote_process,
            batch_exec_remote_commands,
            start_session_log,
            stop_session_log,
            list_session_logs,
            export_session_scrollback,
            read_cast_recording,
            start_transfer,
            pause_transfer,
            resume_transfer,
            pause_all_transfers,
            resume_all_transfers,
            set_transfer_bandwidth_limit,
            set_transfer_concurrency,
            respond_transfer_conflict,
            cancel_transfer,
            list_transfer_tasks,
            clear_completed_transfers,
            list_local_directory,
            create_local_directory,
            list_sftp_bookmarks,
            save_sftp_bookmark,
            delete_sftp_bookmark,
            open_remote_in_external_editor,
            list_remote_watches,
            resolve_remote_watch_conflict,
            close_remote_watch,
            inspect_ssh_host_key,
            inspect_saved_ssh_host_key,
            test_ssh_connection,
            connect_ssh,
            test_saved_connection,
            connect_saved_connection,
            reconnect_ssh,
            reconnect_saved_connection,
            auto_reconnect_saved_connection,
            respond_authentication_prompt,
            list_ssh_agent_identities,
            cancel_operation,
        ])
        .build(tauri::generate_context!())
        .expect("failed to build TerminalT application");

    app.run(|app_handle, event| {
        if matches!(event, tauri::RunEvent::ExitRequested { .. }) {
            if let Err(error) = tauri::async_runtime::block_on(shutdown_runtime(app_handle, false))
            {
                log::error!("{}: {}", error.code, error.message);
            }
        }
    });
}

async fn shutdown_runtime(app: &AppHandle, for_update: bool) -> Result<(), AppError> {
    let started = std::time::Instant::now();
    app.state::<desktop_integration::AppExitState>()
        .mark_exiting();
    app.state::<desktop_integration::GlobalHotkeyManager>()
        .shutdown_bounded();
    window_manager::close_all_detached_windows(
        app,
        &app.state::<window_manager::DetachedWindowRegistry>(),
    );
    let mut failures = Vec::new();
    if let Err(error) = app.state::<OperationRegistry>().cancel_all() {
        failures.push(error.code.to_owned());
    }
    if let Err(error) = app
        .state::<transfer_registry::TransferConflictBroker>()
        .cancel_all()
    {
        failures.push(error.code.to_owned());
    }
    match app
        .state::<remote_watch::RemoteWatchRegistry>()
        .shutdown_bounded(time::Duration::from_secs(2))
        .await
    {
        Ok(true) => {}
        Ok(false) => failures.push("REMOTE-WATCH-SHUTDOWN-TIMEOUT".to_owned()),
        Err(error) => failures.push(error.code.to_owned()),
    }
    match app
        .state::<tunnel::TunnelRegistry>()
        .stop_all_bounded(time::Duration::from_secs(2))
        .await
    {
        Ok(true) => {}
        Ok(false) => failures.push("TUNNEL-SHUTDOWN-TIMEOUT".to_owned()),
        Err(error) => failures.push(error.code.to_owned()),
    }
    match app
        .state::<SessionRegistry>()
        .close_all_bounded(time::Duration::from_secs(2))
        .await
    {
        Ok(true) => {}
        Ok(false) => failures.push("SESSION-SHUTDOWN-TIMEOUT".to_owned()),
        Err(error) => failures.push(error.code.to_owned()),
    }
    match app
        .state::<session_log::SessionLogRegistry>()
        .stop_all_bounded(time::Duration::from_secs(2))
        .await
    {
        Ok(true) => {}
        Ok(false) => failures.push("SESSION-LOG-SHUTDOWN-TIMEOUT".to_owned()),
        Err(error) => failures.push(error.code.to_owned()),
    }
    match app
        .state::<connection_pool::ConnectionPool>()
        .shutdown_all_bounded(time::Duration::from_secs(2))
        .await
    {
        Ok(true) => {}
        Ok(false) => failures.push("POOL-SHUTDOWN-TIMEOUT".to_owned()),
        Err(error) => failures.push(error.code.to_owned()),
    }
    let purpose = if for_update { "update" } else { "exit" };
    app.state::<diagnostics::DiagnosticLog>().record(
        "runtime-shutdown",
        failures.first().map(String::as_str),
        &format!(
            "purpose={purpose} duration_ms={} failures={}",
            started.elapsed().as_millis(),
            failures.len()
        ),
    );
    if failures.is_empty() {
        Ok(())
    } else {
        Err(AppError::update(
            "UPDATE-INSTALL-FAILED",
            "活动任务未能安全关闭，已停止安装",
            failures.join(","),
            true,
        ))
    }
}

#[cfg(test)]
mod sftp_validation_tests {
    use super::{validate_destructive_remote_path, validate_remote_name, validate_remote_path};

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
}

#[cfg(test)]
mod external_url_tests {
    use super::validate_external_url;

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
}
