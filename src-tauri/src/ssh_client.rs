use std::{
    borrow::Cow,
    io::SeekFrom,
    path::PathBuf,
    sync::{
        atomic::{AtomicU64, AtomicUsize, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

use russh::{
    cipher,
    client::{self, ChannelOpenHandle, KeyboardInteractiveAuthResponse},
    compression, kex,
    keys::{agent::AgentIdentity, load_secret_key, ssh_key, PrivateKeyWithHashAlg},
    mac, ChannelMsg, ChannelOpenFailure, Disconnect, Preferred,
};
use russh_sftp::{
    client::SftpSession,
    protocol::{FileType, OpenFlags},
};
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Emitter, Manager};
use tokio::{
    io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt},
    sync::{mpsc, oneshot, watch},
    task::JoinSet,
};
use zeroize::Zeroizing;

use crate::{
    connection_pool::{ConnectionLease, ConnectionPool, PooledConnection},
    error::AppError,
    known_hosts::{HostKeyIdentity, KnownHostsStore},
    models::{
        AgentIdentityInfo, AuthType, AuthenticationPromptField, AuthenticationPromptPayload,
        ConnectionProgressPayload, ConnectionRequest, ConnectionTestResult, DeployPublicKeyResult,
        HostKeyApproval, HostKeyInspection, JumpHostRequest, RemoteDirectoryEntry,
        RemoteDirectoryListing, RemoteEntryKind, RemoteTextFile, SessionOutputPayload,
        SessionState, SessionStatus, SessionStatusPayload, SshAlgorithmPolicy, TerminalEncoding,
        TransferConflictAction, TransferConflictPolicy, TransferConflictPromptPayload,
        TransferDirection, TransferProgressPayload, TransferStatus, TransferTask,
    },
    network,
    remote_watch::{RemoteWatchHost, RemoteWatchRegistry, TauriRemoteWatchHost},
    session::{SessionCommand, SessionRegistry},
    transfer_registry::{TransferConflictBroker, TransferLimiter, TransferPermit},
    tunnel::{self, RemoteForwardTable},
};

const SESSION_OUTPUT_EVENT: &str = "session-output";
const SESSION_STATUS_EVENT: &str = "session-status";
const TRANSFER_PROGRESS_EVENT: &str = "transfer-progress";
const TRANSFER_CONFLICT_EVENT: &str = "transfer-conflict";
const AUTHENTICATION_PROMPT_EVENT: &str = "authentication-prompt";
const CONNECTION_PROGRESS_EVENT: &str = "connection-progress";
const INTERACTIVE_AUTH_TIMEOUT: Duration = Duration::from_secs(120);
const CONFLICT_PROMPT_TIMEOUT: Duration = Duration::from_secs(300);
const MAX_INTERACTIVE_ROUNDS: usize = 16;
const MAX_INTERACTIVE_PROMPTS: usize = 16;
const MAX_AGENT_FORWARD_CHANNELS: usize = 16;
const MAX_AUTHORIZED_KEYS_BYTES: u64 = 1024 * 1024;

#[derive(Clone)]
pub(crate) enum AgentForwardEndpoint {
    System,
    #[cfg(test)]
    LoopbackTcp(std::net::SocketAddr),
}

pub(crate) struct AgentForwardState {
    enabled: bool,
    endpoint: AgentForwardEndpoint,
    shutdown_tx: watch::Sender<bool>,
    active_channels: Arc<AtomicUsize>,
}

impl AgentForwardState {
    pub(crate) fn new(enabled: bool, endpoint: AgentForwardEndpoint) -> Arc<Self> {
        let (shutdown_tx, _) = watch::channel(false);
        Arc::new(Self {
            enabled,
            endpoint,
            shutdown_tx,
            active_channels: Arc::new(AtomicUsize::new(0)),
        })
    }

    pub(crate) fn shutdown(&self) {
        let _ = self.shutdown_tx.send(true);
    }

    fn is_accepting(&self) -> bool {
        self.enabled && !*self.shutdown_tx.borrow()
    }
}

struct AgentChannelSlotGuard {
    active_channels: Arc<AtomicUsize>,
}

impl Drop for AgentChannelSlotGuard {
    fn drop(&mut self) {
        self.active_channels.fetch_sub(1, Ordering::AcqRel);
    }
}

enum AgentForwardStream {
    #[cfg(windows)]
    NamedPipe(tokio::net::windows::named_pipe::NamedPipeClient),
    #[cfg(unix)]
    Unix(tokio::net::UnixStream),
    #[cfg(test)]
    Tcp(tokio::net::TcpStream),
}

async fn connect_agent_forward_stream(
    endpoint: &AgentForwardEndpoint,
) -> Result<AgentForwardStream, AppError> {
    match endpoint {
        AgentForwardEndpoint::System => connect_system_agent_raw_stream().await,
        #[cfg(test)]
        AgentForwardEndpoint::LoopbackTcp(address) => {
            let stream = tokio::time::timeout(
                Duration::from_secs(3),
                tokio::net::TcpStream::connect(*address),
            )
            .await
            .map_err(|_| {
                AppError::agent_forward(
                    "AGENT-FORWARD-UNAVAILABLE",
                    "连接测试 Agent 超时",
                    "loopback agent connection timed out",
                    true,
                )
            })?
            .map_err(|error| {
                AppError::agent_forward(
                    "AGENT-FORWARD-UNAVAILABLE",
                    "无法连接测试 Agent",
                    error.to_string(),
                    true,
                )
            })?;
            Ok(AgentForwardStream::Tcp(stream))
        }
    }
}

#[cfg(windows)]
async fn connect_system_agent_raw_stream() -> Result<AgentForwardStream, AppError> {
    use tokio::net::windows::named_pipe::ClientOptions;

    const PIPE_PATH: &str = r"\\.\pipe\openssh-ssh-agent";
    const ERROR_PIPE_BUSY: i32 = 231;

    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        match ClientOptions::new().open(PIPE_PATH) {
            Ok(client) => return Ok(AgentForwardStream::NamedPipe(client)),
            Err(error)
                if error.raw_os_error() == Some(ERROR_PIPE_BUSY) && Instant::now() < deadline =>
            {
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
            Err(error) => {
                return Err(AppError::agent_forward(
                    "AGENT-FORWARD-UNAVAILABLE",
                    "无法连接系统 SSH Agent 管道",
                    error.to_string(),
                    true,
                ));
            }
        }
    }
}

#[cfg(unix)]
async fn connect_system_agent_raw_stream() -> Result<AgentForwardStream, AppError> {
    let socket = std::env::var("SSH_AUTH_SOCK").map_err(|_| {
        AppError::agent_forward(
            "AGENT-FORWARD-UNAVAILABLE",
            "未配置 SSH_AUTH_SOCK 环境变量",
            "SSH_AUTH_SOCK is unset",
            false,
        )
    })?;
    let stream = tokio::time::timeout(
        Duration::from_secs(3),
        tokio::net::UnixStream::connect(socket),
    )
    .await
    .map_err(|_| {
        AppError::agent_forward(
            "AGENT-FORWARD-UNAVAILABLE",
            "连接系统 SSH Agent 超时",
            "unix agent socket timed out",
            true,
        )
    })?
    .map_err(|error| {
        AppError::agent_forward(
            "AGENT-FORWARD-UNAVAILABLE",
            "无法连接系统 SSH Agent",
            error.to_string(),
            true,
        )
    })?;
    Ok(AgentForwardStream::Unix(stream))
}

async fn bridge_agent_forward_channel(
    channel: russh::Channel<client::Msg>,
    mut stream: AgentForwardStream,
    mut shutdown_rx: watch::Receiver<bool>,
    _slot_guard: AgentChannelSlotGuard,
) {
    let mut channel_stream = channel.into_stream();
    let copy_future = async {
        match &mut stream {
            #[cfg(windows)]
            AgentForwardStream::NamedPipe(pipe) => {
                let _ = tokio::io::copy_bidirectional(&mut channel_stream, pipe).await;
            }
            #[cfg(unix)]
            AgentForwardStream::Unix(unix) => {
                let _ = tokio::io::copy_bidirectional(&mut channel_stream, unix).await;
            }
            #[cfg(test)]
            AgentForwardStream::Tcp(tcp) => {
                let _ = tokio::io::copy_bidirectional(&mut channel_stream, tcp).await;
            }
        }
    };
    tokio::select! {
        _ = copy_future => {}
        _ = shutdown_rx.changed() => {}
    }
}

pub(crate) struct TerminalCodec {
    encoding: TerminalEncoding,
    decoder: Option<encoding_rs::Decoder>,
}

impl TerminalCodec {
    pub(crate) fn new(encoding: TerminalEncoding) -> Self {
        let decoder = match encoding {
            TerminalEncoding::Utf8 => None,
            TerminalEncoding::Gbk => Some(encoding_rs::GBK.new_decoder()),
            TerminalEncoding::Gb18030 => Some(encoding_rs::GB18030.new_decoder()),
        };
        Self { encoding, decoder }
    }

    pub(crate) fn decode_output(&mut self, bytes: &[u8], last: bool) -> Vec<u8> {
        let Some(decoder) = self.decoder.as_mut() else {
            return bytes.to_vec();
        };
        if bytes.is_empty() && !last {
            return Vec::new();
        }
        let max_len = decoder
            .max_utf8_buffer_length(bytes.len())
            .unwrap_or(bytes.len().saturating_mul(4).saturating_add(16));
        let mut decoded = String::with_capacity(max_len);
        let (_, _, _) = decoder.decode_to_string(bytes, &mut decoded, last);
        decoded.into_bytes()
    }

    pub(crate) fn encode_input(&self, bytes: &[u8]) -> Vec<u8> {
        let target = match self.encoding {
            TerminalEncoding::Utf8 => return bytes.to_vec(),
            TerminalEncoding::Gbk => encoding_rs::GBK,
            TerminalEncoding::Gb18030 => encoding_rs::GB18030,
        };
        let Ok(text) = std::str::from_utf8(bytes) else {
            return bytes.to_vec();
        };
        let (encoded, _, _) = target.encode(text);
        encoded.into_owned()
    }
}

#[derive(Clone, Copy)]
struct AuthenticationContext<'a> {
    app: &'a AppHandle,
    operation_id: &'a str,
}

#[derive(Clone)]
struct ProbeHandler {
    captured_key: Arc<Mutex<Option<ssh_key::PublicKey>>>,
}

impl client::Handler for ProbeHandler {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        server_public_key: &ssh_key::PublicKey,
    ) -> Result<bool, Self::Error> {
        if let Ok(mut captured_key) = self.captured_key.lock() {
            *captured_key = Some(server_public_key.clone());
        }
        Ok(true)
    }

    async fn server_channel_open_agent_forward(
        &mut self,
        _channel: russh::Channel<client::Msg>,
        reply: ChannelOpenHandle,
        _session: &mut client::Session,
    ) -> Result<(), Self::Error> {
        reply
            .reject(ChannelOpenFailure::AdministrativelyProhibited)
            .await;
        Ok(())
    }
}

#[derive(Clone)]
pub(crate) struct VerifiedHandler {
    expected_fingerprint: String,
    captured_key: Arc<Mutex<Option<ssh_key::PublicKey>>>,
    remote_forwards: RemoteForwardTable,
    agent_forward: Arc<AgentForwardState>,
}

impl client::Handler for VerifiedHandler {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        server_public_key: &ssh_key::PublicKey,
    ) -> Result<bool, Self::Error> {
        let fingerprint = server_public_key
            .fingerprint(russh::keys::HashAlg::Sha256)
            .to_string();
        if let Ok(mut captured_key) = self.captured_key.lock() {
            *captured_key = Some(server_public_key.clone());
        }
        Ok(fingerprint == self.expected_fingerprint)
    }

    async fn server_channel_open_forwarded_tcpip(
        &mut self,
        channel: russh::Channel<client::Msg>,
        connected_address: &str,
        connected_port: u32,
        _originator_address: &str,
        _originator_port: u32,
        reply: ChannelOpenHandle,
        _session: &mut client::Session,
    ) -> Result<(), Self::Error> {
        let target = self.remote_forwards.lock().ok().and_then(|forwards| {
            forwards
                .get(&(connected_address.to_owned(), connected_port))
                .or_else(|| {
                    forwards
                        .iter()
                        .find(|((_, port), _)| *port == connected_port)
                        .map(|(_, target)| target)
                })
                .cloned()
        });
        if let Some(target) = target {
            reply.accept().await;
            tauri::async_runtime::spawn(tunnel::bridge_remote_channel(channel, target));
        } else {
            reply
                .reject(ChannelOpenFailure::AdministrativelyProhibited)
                .await;
        }
        Ok(())
    }

    async fn server_channel_open_agent_forward(
        &mut self,
        channel: russh::Channel<client::Msg>,
        reply: ChannelOpenHandle,
        _session: &mut client::Session,
    ) -> Result<(), Self::Error> {
        if !self.agent_forward.is_accepting() {
            reply
                .reject(ChannelOpenFailure::AdministrativelyProhibited)
                .await;
            return Ok(());
        }
        let current = self
            .agent_forward
            .active_channels
            .fetch_add(1, Ordering::AcqRel);
        if current >= MAX_AGENT_FORWARD_CHANNELS {
            self.agent_forward
                .active_channels
                .fetch_sub(1, Ordering::AcqRel);
            reply.reject(ChannelOpenFailure::ResourceShortage).await;
            return Ok(());
        }
        let slot_guard = AgentChannelSlotGuard {
            active_channels: Arc::clone(&self.agent_forward.active_channels),
        };
        let stream = match connect_agent_forward_stream(&self.agent_forward.endpoint).await {
            Ok(stream) => stream,
            Err(error) => {
                log::warn!("agent forward channel open failed: {}", error.code);
                reply.reject(ChannelOpenFailure::ConnectFailed).await;
                return Ok(());
            }
        };
        reply.accept().await;
        let shutdown_rx = self.agent_forward.shutdown_tx.subscribe();
        tokio::spawn(bridge_agent_forward_channel(
            channel,
            stream,
            shutdown_rx,
            slot_guard,
        ));
        Ok(())
    }
}

pub async fn inspect_host_key(
    host: &str,
    port: u16,
    timeout: Duration,
    known_hosts_path: PathBuf,
    proxy: Option<&crate::models::ProxyRequest>,
    compression: bool,
    algorithm_policy: SshAlgorithmPolicy,
) -> Result<HostKeyInspection, AppError> {
    let captured_key = Arc::new(Mutex::new(None));
    let handler = ProbeHandler {
        captured_key: Arc::clone(&captured_key),
    };
    let config = Arc::new(client_config(None, compression, algorithm_policy));
    let connection = if let Some(proxy) = proxy {
        let stream = network::connect_target(host, port, Some(proxy), timeout).await?;
        tokio::time::timeout(timeout, client::connect_stream(config, stream, handler))
            .await
            .map_err(|_| connection_timeout())?
            .map_err(map_connect_error)?
    } else {
        tokio::time::timeout(
            timeout,
            client::connect(config, (host.to_owned(), port), handler),
        )
        .await
        .map_err(|_| connection_timeout())?
        .map_err(map_connect_error)?
    };
    let _ = connection
        .disconnect(Disconnect::ByApplication, "host key inspected", "")
        .await;

    let key = captured_key
        .lock()
        .map_err(|_| {
            AppError::ssh(
                "HOST-KEY-READ-FAILED",
                "无法读取服务器指纹",
                "host key capture lock was poisoned",
                true,
            )
        })?
        .clone()
        .ok_or_else(|| {
            AppError::ssh(
                "HOST-KEY-MISSING",
                "服务器未提供可验证的主机密钥",
                "SSH handshake completed without a captured server key",
                false,
            )
        })?;
    let identity = HostKeyIdentity::from_public_key(&key).map_err(map_russh_error)?;
    KnownHostsStore::new(known_hosts_path).inspect(host, port, &identity)
}

pub async fn inspect_route_host_key(
    app: AppHandle,
    operation_id: String,
    mut request: ConnectionRequest,
    known_hosts_path: PathBuf,
) -> Result<HostKeyInspection, AppError> {
    request.validate().map_err(AppError::validation)?;
    let authentication_context = AuthenticationContext {
        app: &app,
        operation_id: &operation_id,
    };
    let jumps = std::mem::take(&mut request.jump_hosts);
    let mut upstream = connect_jump_chain(jumps, Some(authentication_context)).await?;
    emit_route_progress(
        &app,
        &operation_id,
        SessionStatus::HostKeyCheck,
        "正在获取目标服务器指纹",
    );
    let result = inspect_host_key_over_route(&request, upstream.last(), &known_hosts_path).await;
    disconnect_upstream(&mut upstream, "route inspection complete").await;
    result
}

pub async fn test_connection(
    app: AppHandle,
    operation_id: String,
    mut request: ConnectionRequest,
    approval: HostKeyApproval,
    known_hosts_path: PathBuf,
) -> Result<ConnectionTestResult, AppError> {
    request.validate().map_err(AppError::validation)?;
    let started_at = Instant::now();
    let host = request.host.clone();
    let port = request.port;
    let timeout = authentication_timeout(&request);
    let (handle, identity, _, _, mut upstream) = tokio::time::timeout(
        timeout,
        connect_route_authenticated(
            &mut request,
            &approval.fingerprint_sha256,
            Some(AuthenticationContext {
                app: &app,
                operation_id: &operation_id,
            }),
        ),
    )
    .await
    .map_err(|_| connection_timeout())??;

    KnownHostsStore::new(known_hosts_path.clone()).approve(
        &host,
        port,
        &identity,
        approval.action,
    )?;
    let inspection = KnownHostsStore::new(known_hosts_path).inspect(&host, port, &identity)?;
    let _ = handle
        .disconnect(Disconnect::ByApplication, "connection test complete", "")
        .await;
    disconnect_upstream(&mut upstream, "connection test complete").await;

    Ok(ConnectionTestResult {
        elapsed_millis: started_at.elapsed().as_millis(),
        host_key: inspection,
    })
}

pub async fn start_session(
    app: AppHandle,
    operation_id: String,
    request: ConnectionRequest,
    approval: HostKeyApproval,
    known_hosts_path: PathBuf,
) -> Result<SessionState, AppError> {
    start_session_with_id(
        app,
        operation_id,
        request,
        approval,
        known_hosts_path,
        None,
        None,
    )
    .await
}

pub async fn start_pooled_session(
    app: AppHandle,
    operation_id: String,
    request: ConnectionRequest,
    approval: HostKeyApproval,
    known_hosts_path: PathBuf,
    pool_key: String,
) -> Result<SessionState, AppError> {
    start_session_with_id(
        app,
        operation_id,
        request,
        approval,
        known_hosts_path,
        None,
        Some(pool_key),
    )
    .await
}

pub async fn reconnect_session(
    app: AppHandle,
    operation_id: String,
    request: ConnectionRequest,
    approval: HostKeyApproval,
    known_hosts_path: PathBuf,
    session_id: String,
) -> Result<SessionState, AppError> {
    start_session_with_id(
        app,
        operation_id,
        request,
        approval,
        known_hosts_path,
        Some(session_id),
        None,
    )
    .await
}

pub async fn reconnect_pooled_session(
    app: AppHandle,
    operation_id: String,
    request: ConnectionRequest,
    approval: HostKeyApproval,
    known_hosts_path: PathBuf,
    session_id: String,
    pool_key: String,
) -> Result<SessionState, AppError> {
    start_session_with_id(
        app,
        operation_id,
        request,
        approval,
        known_hosts_path,
        Some(session_id),
        Some(pool_key),
    )
    .await
}

async fn start_session_with_id(
    app: AppHandle,
    operation_id: String,
    mut request: ConnectionRequest,
    approval: HostKeyApproval,
    known_hosts_path: PathBuf,
    session_id: Option<String>,
    pool_key: Option<String>,
) -> Result<SessionState, AppError> {
    request.validate().map_err(AppError::validation)?;
    let timeout = authentication_timeout(&request);
    let title = request.name.clone();
    let host = request.host.clone();
    let port = request.port;
    let columns = request.columns;
    let rows = request.rows;
    let pool = app.state::<ConnectionPool>();
    let mut lease = if let Some(key) = pool_key.as_deref() {
        pool.acquire(key)?
    } else {
        None
    };
    let mut channel = match lease.as_ref() {
        Some(existing_lease) => match existing_lease.handle().channel_open_session().await {
            Ok(channel) => Some(channel),
            Err(_) => {
                if let Some(key) = pool_key.as_deref() {
                    pool.invalidate(key)?;
                }
                lease = None;
                None
            }
        },
        None => None,
    };
    if lease.is_none() {
        let (handle, identity, remote_forwards, agent_forward, upstream) = tokio::time::timeout(
            timeout,
            connect_route_authenticated(
                &mut request,
                &approval.fingerprint_sha256,
                Some(AuthenticationContext {
                    app: &app,
                    operation_id: &operation_id,
                }),
            ),
        )
        .await
        .map_err(|_| connection_timeout())??;
        KnownHostsStore::new(known_hosts_path).approve(&host, port, &identity, approval.action)?;
        let connection = PooledConnection::new(handle, remote_forwards, agent_forward, upstream);
        let acquired = if let Some(key) = pool_key {
            pool.adopt(key, connection)?
        } else {
            pool.standalone(connection)
        };
        channel = Some(
            acquired
                .handle()
                .channel_open_session()
                .await
                .map_err(map_russh_error)?,
        );
        lease = Some(acquired);
    }
    let lease = lease.ok_or_else(|| {
        AppError::ssh(
            "CONNECTION-POOL-UNAVAILABLE",
            "无法取得 SSH 连接租约",
            "connection lease was absent after acquisition",
            true,
        )
    })?;
    let channel = channel.ok_or_else(|| {
        AppError::ssh(
            "SSH-CHANNEL-FAILED",
            "无法打开远程终端通道",
            "session channel was absent after connection acquisition",
            true,
        )
    })?;
    channel
        .request_pty(
            true,
            &request.term_type,
            u32::from(columns),
            u32::from(rows),
            0,
            0,
            &[],
        )
        .await
        .map_err(map_russh_error)?;
    for entry in &request.send_env {
        if let Err(error) = channel.set_env(false, &entry.name, &entry.value).await {
            log::warn!(
                "SSH set_env ignored for variable {} on {}:{}: {error}",
                entry.name,
                request.host,
                request.port
            );
        }
    }
    if request.forward_agent {
        channel.agent_forward(true).await.map_err(|error| {
            AppError::agent_forward(
                "AGENT-FORWARD-REQUEST-FAILED",
                "服务器拒绝或未能启用 SSH Agent 转发",
                error.to_string(),
                true,
            )
        })?;
    }
    channel.request_shell(true).await.map_err(map_russh_error)?;

    let codec = TerminalCodec::new(request.encoding);
    let startup_command = request.startup_command.take();

    let session_id = session_id.unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    let (commands_tx, commands_rx) = mpsc::channel(128);
    let (completion_tx, completion_rx) = tokio::sync::oneshot::channel();
    app.state::<SessionRegistry>()
        .insert_ssh(session_id.clone(), commands_tx, completion_rx)?;

    let task_app = app.clone();
    let task_session_id = session_id.clone();
    tauri::async_runtime::spawn(async move {
        run_session(
            task_app,
            task_session_id,
            channel,
            commands_rx,
            lease,
            codec,
            startup_command,
        )
        .await;
        let _ = completion_tx.send(());
    });

    Ok(SessionState {
        id: session_id,
        title,
        status: SessionStatus::Connected,
        started_at: chrono::Utc::now().to_rfc3339(),
        backend: crate::models::SessionBackendKind::Ssh,
    })
}

#[cfg(test)]
async fn connect_authenticated(
    request: &mut ConnectionRequest,
    expected_fingerprint: &str,
    authentication_context: Option<AuthenticationContext<'_>>,
) -> Result<
    (
        client::Handle<VerifiedHandler>,
        HostKeyIdentity,
        RemoteForwardTable,
        Arc<AgentForwardState>,
    ),
    AppError,
> {
    connect_authenticated_over_stream(
        request,
        expected_fingerprint,
        authentication_context,
        None,
        AgentForwardEndpoint::System,
        true,
    )
    .await
}

async fn connect_route_authenticated(
    request: &mut ConnectionRequest,
    expected_fingerprint: &str,
    authentication_context: Option<AuthenticationContext<'_>>,
) -> Result<
    (
        client::Handle<VerifiedHandler>,
        HostKeyIdentity,
        RemoteForwardTable,
        Arc<AgentForwardState>,
        Vec<client::Handle<VerifiedHandler>>,
    ),
    AppError,
> {
    let jumps = std::mem::take(&mut request.jump_hosts);
    let mut upstream = connect_jump_chain(jumps, authentication_context).await?;
    let stream = match upstream.last() {
        Some(handle) => match stream_from_upstream(handle, request).await {
            Ok(stream) => Some(stream),
            Err(error) => {
                disconnect_upstream(&mut upstream, "target route failed").await;
                return Err(error);
            }
        },
        None => None,
    };
    match connect_authenticated_over_stream(
        request,
        expected_fingerprint,
        authentication_context,
        stream,
        AgentForwardEndpoint::System,
        true,
    )
    .await
    {
        Ok((handle, identity, forwards, agent_forward)) => {
            Ok((handle, identity, forwards, agent_forward, upstream))
        }
        Err(error) => {
            disconnect_upstream(&mut upstream, "target connection failed").await;
            Err(error)
        }
    }
}

async fn connect_authenticated_over_stream(
    request: &mut ConnectionRequest,
    expected_fingerprint: &str,
    authentication_context: Option<AuthenticationContext<'_>>,
    stream: Option<network::BoxedNetworkStream>,
    agent_endpoint: AgentForwardEndpoint,
    allow_agent_forward: bool,
) -> Result<
    (
        client::Handle<VerifiedHandler>,
        HostKeyIdentity,
        RemoteForwardTable,
        Arc<AgentForwardState>,
    ),
    AppError,
> {
    let captured_key = Arc::new(Mutex::new(None));
    let remote_forwards = RemoteForwardTable::default();
    let agent_forward =
        AgentForwardState::new(allow_agent_forward && request.forward_agent, agent_endpoint);
    let handler = VerifiedHandler {
        expected_fingerprint: expected_fingerprint.to_owned(),
        captured_key: Arc::clone(&captured_key),
        remote_forwards: Arc::clone(&remote_forwards),
        agent_forward: Arc::clone(&agent_forward),
    };
    let keepalive = request
        .keepalive_enabled
        .then(|| Duration::from_secs(request.keepalive_seconds));
    let config = Arc::new(client_config(
        keepalive,
        request.compression,
        request.algorithm_policy,
    ));
    let connection = async {
        if let Some(stream) = stream {
            client::connect_stream(config, stream, handler)
                .await
                .map_err(map_connect_error)
        } else if let Some(proxy) = request.proxy.as_ref() {
            let stream = network::connect_target(
                &request.host,
                request.port,
                Some(proxy),
                Duration::from_secs(request.timeout_seconds),
            )
            .await?;
            client::connect_stream(config, stream, handler)
                .await
                .map_err(map_connect_error)
        } else {
            client::connect(config, (request.host.clone(), request.port), handler)
                .await
                .map_err(map_connect_error)
        }
    };
    let mut handle = connection.await.map_err(|error| {
        let actual = captured_key
            .lock()
            .ok()
            .and_then(|key| key.clone())
            .map(|key| key.fingerprint(russh::keys::HashAlg::Sha256).to_string());
        if actual
            .as_deref()
            .is_some_and(|value| value != expected_fingerprint)
        {
            AppError::ssh(
                "HOST-KEY-CHANGED",
                "服务器身份与确认时不一致，连接已阻止",
                "server host key changed between inspection and connection",
                false,
            )
        } else {
            error
        }
    })?;

    let key = captured_key
        .lock()
        .map_err(|_| {
            AppError::ssh(
                "HOST-KEY-READ-FAILED",
                "无法读取服务器指纹",
                "host key capture lock was poisoned",
                true,
            )
        })?
        .clone()
        .ok_or_else(|| {
            AppError::ssh(
                "HOST-KEY-MISSING",
                "服务器未提供可验证的主机密钥",
                "SSH handshake completed without a captured server key",
                false,
            )
        })?;
    let identity = HostKeyIdentity::from_public_key(&key).map_err(map_russh_error)?;

    let authentication = match request.auth_type {
        AuthType::Password => {
            let password = Zeroizing::new(request.password.take().unwrap_or_default());
            handle
                .authenticate_password(request.username.clone(), password.as_str())
                .await
                .map_err(map_russh_error)?
        }
        AuthType::PrivateKey => {
            let path = request.private_key_path.take().unwrap_or_default();
            let cert_path = request
                .certificate_path
                .take()
                .map(|value| value.trim().to_owned())
                .filter(|value| !value.is_empty());
            let passphrase = request.private_key_passphrase.take().map(Zeroizing::new);
            let (key, cert) = tokio::task::spawn_blocking(move || {
                let key = load_secret_key(path, passphrase.as_ref().map(|value| value.as_str()))
                    .map_err(map_private_key_error)?;
                let cert = if let Some(cert_file) = cert_path {
                    Some(load_openssh_user_certificate(&cert_file)?)
                } else {
                    None
                };
                Ok::<_, AppError>((key, cert))
            })
            .await
            .map_err(|error| {
                AppError::ssh(
                    "PRIVATE-KEY-READ-FAILED",
                    "无法读取所选私钥",
                    error.to_string(),
                    true,
                )
            })??;
            if let Some(certificate) = cert {
                handle
                    .authenticate_openssh_cert(request.username.clone(), Arc::new(key), certificate)
                    .await
                    .map_err(map_russh_error)?
            } else {
                let hash_algorithm = handle
                    .best_supported_rsa_hash()
                    .await
                    .map_err(map_russh_error)?
                    .flatten();
                handle
                    .authenticate_publickey(
                        request.username.clone(),
                        PrivateKeyWithHashAlg::new(Arc::new(key), hash_algorithm),
                    )
                    .await
                    .map_err(map_russh_error)?
            }
        }
        AuthType::KeyboardInteractive => {
            authenticate_keyboard_interactive(&mut handle, request, authentication_context).await?
        }
        AuthType::Agent => {
            authenticate_with_agent(
                &mut handle,
                &request.username,
                request.agent_key_fingerprint.as_deref(),
                authentication_context,
            )
            .await?
        }
    };

    if !authentication.success() {
        let remaining = format!("authentication rejected: {authentication:?}");
        return Err(AppError::ssh(
            "AUTHENTICATION-FAILED",
            "认证失败，请检查用户名和凭据",
            remaining,
            true,
        ));
    }

    Ok((handle, identity, remote_forwards, agent_forward))
}

async fn connect_jump_chain(
    jumps: Vec<JumpHostRequest>,
    authentication_context: Option<AuthenticationContext<'_>>,
) -> Result<Vec<client::Handle<VerifiedHandler>>, AppError> {
    let total = jumps.len();
    let mut upstream = Vec::with_capacity(total);
    for (index, mut jump) in jumps.into_iter().enumerate() {
        if let Some(context) = authentication_context {
            emit_route_progress(
                context.app,
                context.operation_id,
                SessionStatus::Connecting,
                &format!(
                    "正在连接第 {}/{} 跳：{}",
                    index + 1,
                    total,
                    jump.connection.name
                ),
            );
        }
        let stream = match upstream.last() {
            Some(handle) => match stream_from_upstream(handle, &jump.connection).await {
                Ok(stream) => Some(stream),
                Err(error) => {
                    disconnect_upstream(&mut upstream, "jump route failed").await;
                    return Err(map_jump_error(index, total, &jump.connection, error));
                }
            },
            None => None,
        };
        match connect_authenticated_over_stream(
            &mut jump.connection,
            &jump.expected_fingerprint,
            authentication_context,
            stream,
            AgentForwardEndpoint::System,
            false,
        )
        .await
        {
            Ok((handle, _, _, _)) => upstream.push(handle),
            Err(error) => {
                disconnect_upstream(&mut upstream, "jump authentication failed").await;
                return Err(map_jump_error(index, total, &jump.connection, error));
            }
        }
    }
    Ok(upstream)
}

async fn stream_from_upstream(
    upstream: &client::Handle<VerifiedHandler>,
    request: &ConnectionRequest,
) -> Result<network::BoxedNetworkStream, AppError> {
    let (connect_host, connect_port) = request
        .proxy
        .as_ref()
        .map(|proxy| (proxy.host.as_str(), proxy.port))
        .unwrap_or((request.host.as_str(), request.port));
    let channel = upstream
        .channel_open_direct_tcpip(connect_host, u32::from(connect_port), "127.0.0.1", 0)
        .await
        .map_err(|error| {
            AppError::ssh(
                "JUMP-HOST-FAILED",
                "跳板服务器无法连接下一节点",
                error.to_string(),
                true,
            )
        })?;
    network::connect_over_stream(
        Box::pin(channel.into_stream()),
        &request.host,
        request.port,
        request.proxy.as_ref(),
        Duration::from_secs(request.timeout_seconds),
    )
    .await
}

async fn inspect_host_key_over_route(
    request: &ConnectionRequest,
    upstream: Option<&client::Handle<VerifiedHandler>>,
    known_hosts_path: &std::path::Path,
) -> Result<HostKeyInspection, AppError> {
    let upstream = match upstream {
        Some(upstream) => upstream,
        None => {
            return inspect_host_key(
                &request.host,
                request.port,
                Duration::from_secs(request.timeout_seconds),
                known_hosts_path.to_path_buf(),
                request.proxy.as_ref(),
                request.compression,
                request.algorithm_policy,
            )
            .await
        }
    };
    let captured_key = Arc::new(Mutex::new(None));
    let stream = stream_from_upstream(upstream, request).await?;
    let handle = tokio::time::timeout(
        Duration::from_secs(request.timeout_seconds),
        client::connect_stream(
            Arc::new(client_config(
                None,
                request.compression,
                request.algorithm_policy,
            )),
            stream,
            ProbeHandler {
                captured_key: Arc::clone(&captured_key),
            },
        ),
    )
    .await
    .map_err(|_| connection_timeout())?
    .map_err(map_connect_error)?;
    let _ = handle
        .disconnect(Disconnect::ByApplication, "host key inspected", "")
        .await;
    let key = captured_key
        .lock()
        .map_err(|_| {
            AppError::ssh(
                "HOST-KEY-READ-FAILED",
                "无法读取服务器指纹",
                "host key capture lock was poisoned",
                true,
            )
        })?
        .clone()
        .ok_or_else(|| {
            AppError::ssh(
                "HOST-KEY-MISSING",
                "服务器未提供可验证的主机密钥",
                "SSH handshake completed without a captured server key",
                false,
            )
        })?;
    let identity = HostKeyIdentity::from_public_key(&key).map_err(map_russh_error)?;
    KnownHostsStore::new(known_hosts_path.to_path_buf()).inspect(
        &request.host,
        request.port,
        &identity,
    )
}

async fn disconnect_upstream(upstream: &mut Vec<client::Handle<VerifiedHandler>>, reason: &str) {
    while let Some(handle) = upstream.pop() {
        let _ = handle
            .disconnect(Disconnect::ByApplication, reason, "")
            .await;
    }
}

fn map_jump_error(
    index: usize,
    total: usize,
    request: &ConnectionRequest,
    error: AppError,
) -> AppError {
    AppError::ssh(
        "JUMP-HOST-FAILED",
        format!("第 {}/{} 跳“{}”连接失败", index + 1, total, request.name),
        format!(
            "jump {}/{} target={}:{} cause={} details={}",
            index + 1,
            total,
            request.host,
            request.port,
            error.code,
            error.technical_details.as_deref().unwrap_or("none")
        ),
        error.retryable,
    )
}

fn emit_route_progress(app: &AppHandle, operation_id: &str, status: SessionStatus, message: &str) {
    let _ = app.emit(
        CONNECTION_PROGRESS_EVENT,
        ConnectionProgressPayload {
            operation_id: operation_id.to_owned(),
            status,
            message: message.to_owned(),
        },
    );
}

fn authentication_timeout(request: &ConnectionRequest) -> Duration {
    std::iter::once(request)
        .chain(request.jump_hosts.iter().map(|jump| &jump.connection))
        .map(|connection| match connection.auth_type {
            AuthType::KeyboardInteractive => INTERACTIVE_AUTH_TIMEOUT + Duration::from_secs(30),
            _ => Duration::from_secs(connection.timeout_seconds),
        })
        .sum()
}

async fn authenticate_keyboard_interactive(
    handle: &mut client::Handle<VerifiedHandler>,
    request: &ConnectionRequest,
    context: Option<AuthenticationContext<'_>>,
) -> Result<russh::client::AuthResult, AppError> {
    let context = context.ok_or_else(|| {
        AppError::ssh(
            "AUTH-INTERACTIVE-UNAVAILABLE",
            "当前环境无法显示服务器认证请求",
            "keyboard-interactive authentication requires an application event context",
            false,
        )
    })?;
    let mut response = handle
        .authenticate_keyboard_interactive_start(request.username.clone(), None)
        .await
        .map_err(map_russh_error)?;

    for _ in 0..MAX_INTERACTIVE_ROUNDS {
        match response {
            KeyboardInteractiveAuthResponse::Success => {
                return Ok(russh::client::AuthResult::Success)
            }
            KeyboardInteractiveAuthResponse::Failure { .. } => {
                return Err(AppError::ssh(
                    "AUTH-INTERACTIVE-REJECTED",
                    "服务器拒绝了交互式认证",
                    "keyboard-interactive authentication was rejected",
                    true,
                ))
            }
            KeyboardInteractiveAuthResponse::InfoRequest {
                name,
                instructions,
                prompts,
            } => {
                if prompts.len() > MAX_INTERACTIVE_PROMPTS {
                    return Err(AppError::ssh(
                        "AUTH-INTERACTIVE-LIMIT",
                        "服务器返回的认证问题过多",
                        format!("received {} prompts in one round", prompts.len()),
                        false,
                    ));
                }
                let answer_ids = (0..prompts.len())
                    .map(|index| format!("answer-{index}"))
                    .collect::<Vec<_>>();
                let broker = context
                    .app
                    .state::<crate::authentication::AuthenticationBroker>();
                let pending = broker.register(context.operation_id, answer_ids.clone())?;
                let payload = AuthenticationPromptPayload {
                    operation_id: context.operation_id.to_owned(),
                    prompt_id: pending.prompt_id().to_owned(),
                    connection_title: request.name.clone(),
                    target: format!("{}@{}:{}", request.username, request.host, request.port),
                    name,
                    instructions,
                    prompts: prompts
                        .into_iter()
                        .zip(answer_ids)
                        .map(|(prompt, id)| AuthenticationPromptField {
                            id,
                            text: prompt.prompt,
                            echo: prompt.echo,
                        })
                        .collect(),
                };
                context
                    .app
                    .emit(AUTHENTICATION_PROMPT_EVENT, payload)
                    .map_err(|error| {
                        AppError::event_delivery_failed(AUTHENTICATION_PROMPT_EVENT, error)
                    })?;
                let answers = tokio::time::timeout(INTERACTIVE_AUTH_TIMEOUT, pending.wait())
                    .await
                    .map_err(|_| {
                        AppError::ssh(
                            "AUTH-INTERACTIVE-TIMEOUT",
                            "等待认证输入超时，请重新连接",
                            "keyboard-interactive prompt timed out",
                            true,
                        )
                    })??;
                response = handle
                    .authenticate_keyboard_interactive_respond(answers)
                    .await
                    .map_err(map_russh_error)?;
            }
        }
    }
    Err(AppError::ssh(
        "AUTH-INTERACTIVE-LIMIT",
        "服务器认证轮次过多，连接已停止",
        "keyboard-interactive authentication exceeded the round limit",
        false,
    ))
}

fn load_openssh_user_certificate(path: &str) -> Result<ssh_key::Certificate, AppError> {
    if path.contains(['\0', '\r', '\n']) {
        return Err(AppError::ssh(
            "AUTH-CERT-INVALID",
            "SSH 证书路径无效",
            "certificate path contains control characters",
            false,
        ));
    }
    let metadata = std::fs::metadata(path).map_err(|error| {
        AppError::ssh(
            "AUTH-CERT-INVALID",
            "无法读取所选 SSH 证书文件",
            error.to_string(),
            false,
        )
    })?;
    if !metadata.is_file() || metadata.len() > 64 * 1024 {
        return Err(AppError::ssh(
            "AUTH-CERT-INVALID",
            "SSH 证书文件无效或超过 64 KB 上限",
            format!("invalid cert file size={}", metadata.len()),
            false,
        ));
    }
    let text = std::fs::read_to_string(path).map_err(|error| {
        AppError::ssh(
            "AUTH-CERT-INVALID",
            "无法读取 OpenSSH 证书文本",
            error.to_string(),
            false,
        )
    })?;
    let cert = ssh_key::Certificate::from_openssh(text.trim()).map_err(|error| {
        AppError::ssh(
            "AUTH-CERT-INVALID",
            "SSH 证书格式无效，请选择标准 OpenSSH 公钥证书（-cert.pub）",
            error.to_string(),
            false,
        )
    })?;
    if cert.cert_type() != ssh_key::certificate::CertType::User {
        return Err(AppError::ssh(
            "AUTH-CERT-INVALID",
            "仅支持 OpenSSH 用户证书（User Certificate）",
            format!("unexpected certificate type: {:?}", cert.cert_type()),
            false,
        ));
    }
    Ok(cert)
}

pub(crate) fn classify_agent_algorithm(algorithm: &str) -> (bool, bool) {
    let lower = algorithm.trim().to_ascii_lowercase();
    let is_certificate = lower.ends_with("-cert-v01@openssh.com");
    let is_hardware_key = lower.starts_with("sk-");
    (is_certificate, is_hardware_key)
}

fn agent_identity_fingerprint(identity: &AgentIdentity) -> String {
    match identity {
        AgentIdentity::PublicKey { key, .. } => {
            key.fingerprint(russh::keys::HashAlg::Sha256).to_string()
        }
        AgentIdentity::Certificate { certificate, .. } => {
            ssh_key::PublicKey::from(certificate.public_key().clone())
                .fingerprint(russh::keys::HashAlg::Sha256)
                .to_string()
        }
    }
}

async fn authenticate_with_agent(
    handle: &mut client::Handle<VerifiedHandler>,
    username: &str,
    preferred_fingerprint: Option<&str>,
    context: Option<AuthenticationContext<'_>>,
) -> Result<russh::client::AuthResult, AppError> {
    let mut agent = connect_system_agent().await?;
    let mut identities = agent.request_identities().await.map_err(map_agent_error)?;
    if let Some(preferred) = preferred_fingerprint {
        identities.sort_by_key(|identity| agent_identity_fingerprint(identity) != preferred);
    }
    let hash_algorithm = handle
        .best_supported_rsa_hash()
        .await
        .map_err(map_russh_error)?
        .flatten();
    let mut attempted = false;
    for identity in identities {
        attempted = true;
        let algorithm = match &identity {
            AgentIdentity::PublicKey { key, .. } => key.algorithm().to_string(),
            AgentIdentity::Certificate { certificate, .. } => certificate.algorithm().to_string(),
        };
        let (_, is_hardware_key) = classify_agent_algorithm(&algorithm);
        if is_hardware_key {
            if let Some(ctx) = context {
                emit_route_progress(
                    ctx.app,
                    ctx.operation_id,
                    SessionStatus::Authenticating,
                    "正在请求 FIDO2/U2F 硬件安全密钥签名，请按设备提示触碰确认…",
                );
            }
        }
        let result = match identity {
            AgentIdentity::PublicKey { key, .. } => handle
                .authenticate_publickey_with(username.to_owned(), key, hash_algorithm, &mut agent)
                .await
                .map_err(|error| {
                    AppError::ssh(
                        "AUTH-AGENT-SIGN-FAILED",
                        if is_hardware_key {
                            "FIDO2/U2F 硬件密钥签名未完成或被取消"
                        } else {
                            "SSH Agent 未能完成签名"
                        },
                        error.to_string(),
                        true,
                    )
                })?,
            AgentIdentity::Certificate { certificate, .. } => handle
                .authenticate_certificate_with(
                    username.to_owned(),
                    certificate,
                    hash_algorithm,
                    &mut agent,
                )
                .await
                .map_err(|error| {
                    AppError::ssh(
                        "AUTH-AGENT-SIGN-FAILED",
                        if is_hardware_key {
                            "FIDO2/U2F 证书签名未完成或被取消"
                        } else {
                            "SSH Agent 证书未能完成签名"
                        },
                        error.to_string(),
                        true,
                    )
                })?,
        };
        if result.success() {
            return Ok(result);
        }
    }
    Err(AppError::ssh(
        if attempted {
            "AUTH-AGENT-REJECTED"
        } else {
            "AUTH-AGENT-NO-KEYS"
        },
        if attempted {
            "服务器未接受 SSH Agent 中的密钥或证书"
        } else {
            "SSH Agent 中没有可用密钥"
        },
        "no SSH agent identity authenticated successfully",
        true,
    ))
}

pub async fn list_agent_identities() -> Result<Vec<AgentIdentityInfo>, AppError> {
    let mut agent = connect_system_agent().await?;
    let identities = agent.request_identities().await.map_err(map_agent_error)?;
    Ok(identities
        .into_iter()
        .map(|identity| match identity {
            AgentIdentity::PublicKey { key, comment } => {
                let algorithm = key.algorithm().to_string();
                let (is_certificate, is_hardware_key) = classify_agent_algorithm(&algorithm);
                AgentIdentityInfo {
                    fingerprint_sha256: key.fingerprint(russh::keys::HashAlg::Sha256).to_string(),
                    algorithm,
                    comment,
                    is_certificate,
                    is_hardware_key,
                }
            }
            AgentIdentity::Certificate {
                certificate,
                comment,
            } => {
                let algorithm = certificate.algorithm().to_string();
                let (_, is_hardware_key) = classify_agent_algorithm(&algorithm);
                AgentIdentityInfo {
                    fingerprint_sha256: ssh_key::PublicKey::from(certificate.public_key().clone())
                        .fingerprint(russh::keys::HashAlg::Sha256)
                        .to_string(),
                    algorithm,
                    comment,
                    is_certificate: true,
                    is_hardware_key,
                }
            }
        })
        .collect())
}

#[cfg(windows)]
async fn connect_system_agent() -> Result<
    russh::keys::agent::client::AgentClient<
        Box<dyn russh::keys::agent::client::AgentStream + Send + Unpin>,
    >,
    AppError,
> {
    tokio::time::timeout(
        Duration::from_secs(3),
        russh::keys::agent::client::AgentClient::connect_named_pipe(r"\\.\pipe\openssh-ssh-agent"),
    )
    .await
    .map_err(|_| agent_unavailable("SSH agent named-pipe connection timed out".to_owned()))?
    .map(|agent| agent.dynamic())
    .map_err(map_agent_error)
}

#[cfg(unix)]
async fn connect_system_agent() -> Result<
    russh::keys::agent::client::AgentClient<
        Box<dyn russh::keys::agent::client::AgentStream + Send + Unpin>,
    >,
    AppError,
> {
    russh::keys::agent::client::AgentClient::connect_env()
        .await
        .map(|agent| agent.dynamic())
        .map_err(map_agent_error)
}

fn map_agent_error(error: russh::keys::Error) -> AppError {
    agent_unavailable(error.to_string())
}

fn agent_unavailable(details: String) -> AppError {
    AppError::ssh(
        "AUTH-AGENT-UNAVAILABLE",
        "无法连接系统 SSH Agent，请确认 OpenSSH Authentication Agent 服务已启动",
        details,
        true,
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TransferSignal {
    Running,
    Paused,
    Cancelled,
}

struct TransferControl {
    signal: watch::Sender<TransferSignal>,
    bandwidth_limit_kbps: Arc<AtomicU64>,
}

async fn run_session(
    app: AppHandle,
    session_id: String,
    channel: russh::Channel<client::Msg>,
    mut commands: mpsc::Receiver<SessionCommand>,
    lease: ConnectionLease,
    mut codec: TerminalCodec,
    startup_command: Option<String>,
) {
    app.state::<crate::diagnostics::DiagnosticLog>().record(
        "ssh-session-start",
        None,
        &format!("session={session_id}"),
    );
    let handle = lease.handle();
    let (sftp_commands, sftp_receiver) = mpsc::channel(8);
    let sftp_worker =
        tauri::async_runtime::spawn(run_sftp_worker(Arc::clone(&handle), sftp_receiver));
    let mut transfer_controls = std::collections::HashMap::<String, TransferControl>::new();
    let mut transfer_handles = JoinSet::new();
    let metrics_state = Arc::new(Mutex::new(crate::metrics::MetricsSessionState::default()));
    let exec_limiter = Arc::new(tokio::sync::Semaphore::new(8));
    let mut exec_handles = JoinSet::new();
    let (mut reader, writer) = channel.split();
    if let Some(command) = startup_command {
        let mut normalized = command.replace("\r\n", "\n");
        if !normalized.ends_with('\n') {
            normalized.push('\n');
        }
        let encoded = codec.encode_input(normalized.as_bytes());
        if let Err(error) = writer.data_bytes(encoded).await {
            log::warn!("failed to send startup command for session {session_id}: {error}");
        }
    }
    let mut output_buffer = Vec::with_capacity(64 * 1024);
    let mut output_flush = tokio::time::interval(Duration::from_millis(16));
    output_flush.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    output_flush.tick().await;
    let (final_message, reason_code, retryable, intentional) = loop {
        tokio::select! {
            _ = output_flush.tick(), if !output_buffer.is_empty() => {
                if let Err(error) = emit_terminal_output(&app, &session_id, std::mem::take(&mut output_buffer)) {
                    break (format!("终端数据发送失败：{}", error.message), "TERMINAL-OUTPUT-FAILED", false, false);
                }
            }
            command = commands.recv() => match command {
                Some(SessionCommand::Data(data)) => {
                    let encoded = codec.encode_input(&data);
                    if let Err(error) = writer.data_bytes(encoded).await {
                        break (format!("网络写入失败：{error}"), "NETWORK-WRITE-FAILED", true, false);
                    }
                }
                Some(SessionCommand::Resize { columns, rows }) => {
                    if let Err(error) = writer.window_change(u32::from(columns), u32::from(rows), 0, 0).await {
                        log::warn!("PTY resize failed for session {session_id}: {error}");
                    }
                }
                Some(SessionCommand::ListRemoteDirectory { path, cursor, response }) => {
                    enqueue_sftp_request(&sftp_commands, SftpRequest::Browse { path, cursor, response });
                }
                Some(SessionCommand::CreateRemoteDirectory { parent_path, name, response }) => {
                    enqueue_sftp_request(&sftp_commands, SftpRequest::CreateDirectory { parent_path, name, response });
                }
                Some(SessionCommand::RenameRemoteEntry { path, new_name, response }) => {
                    enqueue_sftp_request(&sftp_commands, SftpRequest::Rename { path, new_name, response });
                }
                Some(SessionCommand::DeleteRemoteEntry { paths, recursive, response }) => {
                    enqueue_sftp_request(&sftp_commands, SftpRequest::Delete { paths, recursive, response });
                }
                Some(SessionCommand::ChangeRemotePermissions { paths, mode, recursive, response }) => {
                    enqueue_sftp_request(&sftp_commands, SftpRequest::ChangePermissions { paths, mode, recursive, response });
                }
                Some(SessionCommand::CreateRemoteSymlink { parent_path, name, target_path, response }) => {
                    enqueue_sftp_request(&sftp_commands, SftpRequest::CreateSymlink { parent_path, name, target_path, response });
                }
                Some(SessionCommand::ChangeRemoteOwnership { paths, uid, gid, recursive, response }) => {
                    enqueue_sftp_request(&sftp_commands, SftpRequest::ChangeOwnership { paths, uid, gid, recursive, response });
                }
                Some(SessionCommand::ReadRemoteText { path, response }) => enqueue_sftp_request(&sftp_commands, SftpRequest::ReadText { path, response }),
                Some(SessionCommand::SaveRemoteText { path, content, expected_version, overwrite, response }) => enqueue_sftp_request(&sftp_commands, SftpRequest::SaveText { path, content, expected_version, overwrite, response }),
                Some(SessionCommand::CollectMetrics { response }) => {
                    let permit = match Arc::clone(&exec_limiter).try_acquire_owned() {
                        Ok(permit) => permit,
                        Err(_) => {
                            let _ = response.send(Err(AppError::monitor(
                                "MONITOR-COLLECTION-FAILED",
                                "监控与命令并发队列繁忙，请稍后重试",
                                "exec limiter exhausted",
                                true,
                            )));
                            continue;
                        }
                    };
                    let exec_handle = Arc::clone(&handle);
                    let exec_session_id = session_id.clone();
                    let exec_metrics_state = Arc::clone(&metrics_state);
                    exec_handles.spawn(async move {
                        let _permit = permit;
                        let res = crate::metrics::collect_server_metrics(
                            &exec_handle,
                            exec_session_id,
                            exec_metrics_state,
                        )
                        .await;
                        let _ = response.send(res);
                    });
                }
                Some(SessionCommand::ListRemoteProcesses { limit, response }) => {
                    let permit = match Arc::clone(&exec_limiter).try_acquire_owned() {
                        Ok(permit) => permit,
                        Err(_) => {
                            let _ = response.send(Err(AppError::monitor(
                                "MONITOR-PROCESS-LIST-FAILED",
                                "监控与命令并发队列繁忙，请稍后重试",
                                "exec limiter exhausted",
                                true,
                            )));
                            continue;
                        }
                    };
                    let exec_handle = Arc::clone(&handle);
                    let exec_session_id = session_id.clone();
                    exec_handles.spawn(async move {
                        let _permit = permit;
                        let res = crate::metrics::list_remote_processes(
                            &exec_handle,
                            exec_session_id,
                            limit,
                        )
                        .await;
                        let _ = response.send(res);
                    });
                }
                Some(SessionCommand::SignalRemoteProcess { pid, signal, response }) => {
                    let permit = match Arc::clone(&exec_limiter).try_acquire_owned() {
                        Ok(permit) => permit,
                        Err(_) => {
                            let _ = response.send(Err(AppError::monitor(
                                "MONITOR-PROCESS-SIGNAL-FAILED",
                                "监控与命令并发队列繁忙，请稍后重试",
                                "exec limiter exhausted",
                                true,
                            )));
                            continue;
                        }
                    };
                    let exec_handle = Arc::clone(&handle);
                    exec_handles.spawn(async move {
                        let _permit = permit;
                        let res =
                            crate::metrics::signal_remote_process(&exec_handle, pid, signal).await;
                        let _ = response.send(res);
                    });
                }
                Some(SessionCommand::ExecCommand {
                    command,
                    timeout,
                    max_output_bytes,
                    cancel,
                    response,
                }) => {
                    let permit = match Arc::clone(&exec_limiter).try_acquire_owned() {
                        Ok(permit) => permit,
                        Err(_) => {
                            let _ = response.send(Err(AppError::operations(
                                "BATCH-EXEC-FAILED",
                                "会话并发命令队列已满，请稍后重试",
                                "exec limiter exhausted",
                                true,
                            )));
                            continue;
                        }
                    };
                    let exec_handle = Arc::clone(&handle);
                    let exec_session_id = session_id.clone();
                    exec_handles.spawn(async move {
                        let _permit = permit;
                        let res = crate::metrics::execute_remote_command(
                            &exec_handle,
                            exec_session_id,
                            command,
                            timeout,
                            max_output_bytes,
                            cancel,
                        )
                        .await;
                        let _ = response.send(Ok(res));
                    });
                }
                Some(SessionCommand::StartTransfer { direction, sources, target_directory, conflict_policy, bandwidth_limit_kbps, response }) => {
                    let clamped_limit = bandwidth_limit_kbps.min(1_000_000);
                    let task = new_transfer_task(&session_id, direction, sources, target_directory, conflict_policy, clamped_limit);
                    let (signal_tx, signal_rx) = watch::channel(TransferSignal::Running);
                    let limit_atomic = Arc::new(AtomicU64::new(clamped_limit));
                    transfer_controls.insert(
                        task.id.clone(),
                        TransferControl {
                            signal: signal_tx,
                            bandwidth_limit_kbps: Arc::clone(&limit_atomic),
                        },
                    );
                    let _ = response.send(Ok(task.clone()));
                    emit_transfer(&app, task.clone());
                    let transfer_app = app.clone();
                    let transfer_handle = Arc::clone(&handle);
                    let task_id = task.id.clone();
                    transfer_handles.spawn(async move {
                        run_transfer(transfer_app, transfer_handle, task, signal_rx, limit_atomic).await;
                        task_id
                    });
                }
                Some(SessionCommand::PauseTransfer { task_id }) => {
                    if let Some(control) = transfer_controls.get(&task_id) {
                        if *control.signal.borrow() == TransferSignal::Running {
                            let _ = control.signal.send(TransferSignal::Paused);
                        }
                    }
                }
                Some(SessionCommand::ResumeTransfer { task_id }) => {
                    if let Some(control) = transfer_controls.get(&task_id) {
                        if *control.signal.borrow() == TransferSignal::Paused {
                            let _ = control.signal.send(TransferSignal::Running);
                        }
                    }
                }
                Some(SessionCommand::PauseAllTransfers) => {
                    for control in transfer_controls.values() {
                        if *control.signal.borrow() == TransferSignal::Running {
                            let _ = control.signal.send(TransferSignal::Paused);
                        }
                    }
                }
                Some(SessionCommand::ResumeAllTransfers) => {
                    for control in transfer_controls.values() {
                        if *control.signal.borrow() == TransferSignal::Paused {
                            let _ = control.signal.send(TransferSignal::Running);
                        }
                    }
                }
                Some(SessionCommand::SetTransferBandwidthLimit { task_id, bandwidth_limit_kbps }) => {
                    if let Some(control) = transfer_controls.get(&task_id) {
                        control
                            .bandwidth_limit_kbps
                            .store(bandwidth_limit_kbps.min(1_000_000), Ordering::Relaxed);
                    }
                }
                Some(SessionCommand::CancelTransfer { task_id }) => {
                    if let Some(control) = transfer_controls.remove(&task_id) {
                        let _ = control.signal.send(TransferSignal::Cancelled);
                    }
                    let _ = app.state::<TransferConflictBroker>().cancel_task(&task_id);
                }
                Some(SessionCommand::StartTunnel { profile, response }) => {
                    let result = app
                        .state::<crate::tunnel::TunnelRegistry>()
                        .start(
                            app.clone(),
                            session_id.clone(),
                            profile,
                            lease.clone(),
                        )
                        .await;
                    let _ = response.send(result);
                }
                Some(SessionCommand::DeployPublicKey { public_key_line, fingerprint_sha256, response }) => {
                    enqueue_sftp_request(&sftp_commands, SftpRequest::DeployPublicKey { public_key_line, fingerprint_sha256, response });
                }
                Some(SessionCommand::Close) | None => {
                    let _ = writer.close().await;
                    break ("会话已关闭".to_owned(), "USER-CLOSED", false, true);
                }
            },
            completed = transfer_handles.join_next(), if !transfer_handles.is_empty() => {
                if let Some(Ok(task_id)) = completed {
                    transfer_controls.remove(&task_id);
                }
            }
            _completed = exec_handles.join_next(), if !exec_handles.is_empty() => {}
            message = reader.wait() => match message {
                Some(ChannelMsg::Data { data }) | Some(ChannelMsg::ExtendedData { data, .. }) => {
                    let decoded = codec.decode_output(&data, false);
                    output_buffer.extend_from_slice(&decoded);
                    if output_buffer.len() >= 64 * 1024 {
                        if let Err(error) = emit_terminal_output(&app, &session_id, std::mem::take(&mut output_buffer)) {
                            break (format!("终端数据发送失败：{}", error.message), "TERMINAL-OUTPUT-FAILED", false, false);
                        }
                    }
                }
                Some(ChannelMsg::ExitStatus { exit_status }) => {
                    break (format!("远端 Shell 已退出，状态码 {exit_status}"), "REMOTE-SHELL-EXITED", false, false);
                }
                Some(ChannelMsg::Eof) => {
                    break ("远端 Shell 已结束输出".to_owned(), "REMOTE-SHELL-EOF", false, false);
                }
                Some(ChannelMsg::Close) => {
                    break ("服务器已关闭当前会话".to_owned(), "REMOTE-CLOSED", true, false);
                }
                None => {
                    break ("网络连接已中断或服务器已关闭会话".to_owned(), "NETWORK-DISCONNECTED", true, false);
                }
                _ => {}
            }
        }
    };

    let trailing = codec.decode_output(&[], true);
    if !trailing.is_empty() {
        output_buffer.extend_from_slice(&trailing);
    }
    if !output_buffer.is_empty() {
        let _ = emit_terminal_output(&app, &session_id, output_buffer);
    }
    drop(sftp_commands);
    sftp_worker.abort();
    let _ = sftp_worker.await;
    exec_handles.abort_all();
    while exec_handles.join_next().await.is_some() {}
    if let Some(logs) = app.try_state::<crate::session_log::SessionLogRegistry>() {
        logs.stop_session(&session_id);
    }
    for (_, control) in transfer_controls.drain() {
        let _ = control.signal.send(TransferSignal::Cancelled);
    }
    let _ = app
        .state::<TransferConflictBroker>()
        .cancel_session(&session_id);
    let watch_host: Arc<dyn RemoteWatchHost> = Arc::new(TauriRemoteWatchHost::new(app.clone()));
    let _ = app
        .state::<RemoteWatchRegistry>()
        .close_session(Some(&watch_host), &session_id)
        .await;
    let _ = tokio::time::timeout(Duration::from_millis(1200), async {
        while transfer_handles.join_next().await.is_some() {}
    })
    .await;
    drop(handle);
    drop(lease);
    let _ = app.state::<SessionRegistry>().remove_finished(&session_id);
    let _ = app.emit(
        SESSION_STATUS_EVENT,
        SessionStatusPayload {
            session_id: session_id.clone(),
            status: SessionStatus::Disconnected,
            message: Some(final_message.clone()),
            reason_code: Some(reason_code),
            retryable,
            intentional,
        },
    );
    app.state::<crate::diagnostics::DiagnosticLog>().record(
        "ssh-session-end",
        None,
        &format!("session={session_id} result={final_message}"),
    );
}

enum SftpRequest {
    Browse {
        path: String,
        cursor: Option<String>,
        response: tokio::sync::oneshot::Sender<Result<RemoteDirectoryListing, AppError>>,
    },
    CreateDirectory {
        parent_path: String,
        name: String,
        response: tokio::sync::oneshot::Sender<Result<(), AppError>>,
    },
    Rename {
        path: String,
        new_name: String,
        response: tokio::sync::oneshot::Sender<Result<(), AppError>>,
    },
    Delete {
        paths: Vec<String>,
        recursive: bool,
        response: tokio::sync::oneshot::Sender<Result<(), AppError>>,
    },
    ChangePermissions {
        paths: Vec<String>,
        mode: u32,
        recursive: bool,
        response: tokio::sync::oneshot::Sender<Result<(), AppError>>,
    },
    CreateSymlink {
        parent_path: String,
        name: String,
        target_path: String,
        response: tokio::sync::oneshot::Sender<Result<(), AppError>>,
    },
    ChangeOwnership {
        paths: Vec<String>,
        uid: Option<u32>,
        gid: Option<u32>,
        recursive: bool,
        response: tokio::sync::oneshot::Sender<Result<(), AppError>>,
    },
    ReadText {
        path: String,
        response: oneshot::Sender<Result<RemoteTextFile, AppError>>,
    },
    SaveText {
        path: String,
        content: String,
        expected_version: String,
        overwrite: bool,
        response: oneshot::Sender<Result<RemoteTextFile, AppError>>,
    },
    DeployPublicKey {
        public_key_line: String,
        fingerprint_sha256: String,
        response: oneshot::Sender<Result<DeployPublicKeyResult, AppError>>,
    },
}

fn enqueue_sftp_request(sender: &mpsc::Sender<SftpRequest>, request: SftpRequest) {
    if let Err(error) = sender.try_send(request) {
        let failure = || {
            AppError::sftp(
                "SFTP-BUSY",
                "文件操作请求过多，请稍后重试",
                "SFTP request queue is full or closed",
            )
        };
        match error.into_inner() {
            SftpRequest::Browse { response, .. } => {
                let _ = response.send(Err(failure()));
            }
            SftpRequest::CreateDirectory { response, .. }
            | SftpRequest::Rename { response, .. }
            | SftpRequest::Delete { response, .. }
            | SftpRequest::ChangePermissions { response, .. }
            | SftpRequest::CreateSymlink { response, .. }
            | SftpRequest::ChangeOwnership { response, .. } => {
                let _ = response.send(Err(failure()));
            }
            SftpRequest::ReadText { response, .. } | SftpRequest::SaveText { response, .. } => {
                let _ = response.send(Err(failure()));
            }
            SftpRequest::DeployPublicKey { response, .. } => {
                let _ = response.send(Err(failure()));
            }
        }
    }
}

async fn run_sftp_worker(
    handle: Arc<client::Handle<VerifiedHandler>>,
    mut requests: mpsc::Receiver<SftpRequest>,
) {
    let mut sftp = None;
    while let Some(request) = requests.recv().await {
        match request {
            SftpRequest::Browse {
                path,
                cursor,
                response,
            } => {
                let _ =
                    response.send(browse_remote_directory(&handle, &mut sftp, path, cursor).await);
            }
            SftpRequest::CreateDirectory {
                parent_path,
                name,
                response,
            } => {
                let _ = response
                    .send(create_remote_directory(&handle, &mut sftp, parent_path, name).await);
            }
            SftpRequest::Rename {
                path,
                new_name,
                response,
            } => {
                let _ =
                    response.send(rename_remote_entry(&handle, &mut sftp, path, new_name).await);
            }
            SftpRequest::Delete {
                paths,
                recursive,
                response,
            } => {
                let _ = response
                    .send(delete_remote_entries(&handle, &mut sftp, paths, recursive).await);
            }
            SftpRequest::ChangePermissions {
                paths,
                mode,
                recursive,
                response,
            } => {
                let _ = response.send(
                    change_remote_permissions(&handle, &mut sftp, paths, mode, recursive).await,
                );
            }
            SftpRequest::CreateSymlink {
                parent_path,
                name,
                target_path,
                response,
            } => {
                let _ = response.send(
                    create_remote_symlink(&handle, &mut sftp, parent_path, name, target_path).await,
                );
            }
            SftpRequest::ChangeOwnership {
                paths,
                uid,
                gid,
                recursive,
                response,
            } => {
                let _ = response.send(
                    change_remote_ownership(&handle, &mut sftp, paths, uid, gid, recursive).await,
                );
            }
            SftpRequest::ReadText { path, response } => {
                let _ = response.send(read_remote_text(&handle, &mut sftp, path).await);
            }
            SftpRequest::SaveText {
                path,
                content,
                expected_version,
                overwrite,
                response,
            } => {
                let _ = response.send(
                    save_remote_text(
                        &handle,
                        &mut sftp,
                        path,
                        content,
                        expected_version,
                        overwrite,
                    )
                    .await,
                );
            }
            SftpRequest::DeployPublicKey {
                public_key_line,
                fingerprint_sha256,
                response,
            } => {
                let _ = response.send(
                    deploy_public_key_sftp(
                        &handle,
                        &mut sftp,
                        &public_key_line,
                        &fingerprint_sha256,
                    )
                    .await,
                );
            }
        }
    }
    if let Some(session) = sftp {
        let _ = session.close().await;
    }
}

async fn deploy_public_key_sftp(
    handle: &client::Handle<VerifiedHandler>,
    sftp: &mut Option<SftpSession>,
    public_key_line: &str,
    fingerprint_sha256: &str,
) -> Result<DeployPublicKeyResult, AppError> {
    let trimmed_key = public_key_line.trim();
    if trimmed_key.is_empty() || trimmed_key.contains(['\r', '\n', '\0']) {
        return Err(AppError::ssh_key(
            "SSH-KEY-INVALID",
            "待部署的公钥格式无效",
            "public key line must be a single non-empty line",
            false,
        ));
    }

    let session = ensure_sftp_session(handle, sftp).await?;
    let home = session
        .canonicalize(".")
        .await
        .map_err(|error| map_deploy_sftp_error("无法定位远端主目录", error))?;
    let ssh_dir = if home == "/" {
        "/.ssh".to_owned()
    } else {
        format!("{}/.ssh", home.trim_end_matches('/'))
    };
    let auth_keys_path = format!("{ssh_dir}/authorized_keys");

    match session.metadata(ssh_dir.clone()).await {
        Ok(metadata) => {
            if metadata.file_type() != FileType::Dir {
                return Err(AppError::ssh_key(
                    "SSH-KEY-DEPLOY-FAILED",
                    "远端 ~/.ssh 不是目录",
                    format!("{ssh_dir} exists and is not a directory"),
                    false,
                ));
            }
        }
        Err(_) => {
            session
                .create_dir(ssh_dir.clone())
                .await
                .map_err(|error| map_deploy_sftp_error("无法创建远端 ~/.ssh 目录", error))?;
        }
    }
    session
        .set_metadata(
            ssh_dir.clone(),
            russh_sftp::protocol::FileAttributes {
                permissions: Some(0o700),
                ..Default::default()
            },
        )
        .await
        .map_err(|error| map_deploy_sftp_error("无法设置 ~/.ssh 目录权限", error))?;

    let target_identity = key_material_identity(trimmed_key);
    let existing_content = if session
        .try_exists(auth_keys_path.clone())
        .await
        .map_err(|error| map_deploy_sftp_error("无法检查远端 authorized_keys", error))?
    {
        let metadata = session
            .metadata(auth_keys_path.clone())
            .await
            .map_err(|error| map_deploy_sftp_error("无法读取 authorized_keys 元数据", error))?;
        if metadata.size.unwrap_or(0) > MAX_AUTHORIZED_KEYS_BYTES {
            return Err(AppError::ssh_key(
                "SSH-KEY-DEPLOY-FAILED",
                "远端 authorized_keys 超过 1 MiB 安全上限",
                format!("size={}", metadata.size.unwrap_or(0)),
                false,
            ));
        }
        let mut file = session
            .open(auth_keys_path.clone())
            .await
            .map_err(|error| map_deploy_sftp_error("无法打开远端 authorized_keys", error))?;
        let mut bytes = Vec::with_capacity(metadata.size.unwrap_or(0) as usize);
        file.read_to_end(&mut bytes).await.map_err(|error| {
            AppError::ssh_key(
                "SSH-KEY-DEPLOY-FAILED",
                "无法读取远端 authorized_keys",
                error.to_string(),
                true,
            )
        })?;
        String::from_utf8(bytes).map_err(|_| {
            AppError::ssh_key(
                "SSH-KEY-DEPLOY-FAILED",
                "远端 authorized_keys 不是有效 UTF-8 文本",
                "authorized_keys contains non-UTF-8 bytes",
                false,
            )
        })?
    } else {
        String::new()
    };

    let already_present = existing_content.lines().any(|line| {
        let trimmed = line.trim();
        !trimmed.is_empty()
            && !trimmed.starts_with('#')
            && key_material_identity(trimmed) == target_identity
    });

    if already_present {
        session
            .set_metadata(
                auth_keys_path.clone(),
                russh_sftp::protocol::FileAttributes {
                    permissions: Some(0o600),
                    ..Default::default()
                },
            )
            .await
            .map_err(|error| map_deploy_sftp_error("无法确保 authorized_keys 权限", error))?;
        return Ok(DeployPublicKeyResult {
            remote_path: auth_keys_path,
            fingerprint_sha256: fingerprint_sha256.to_owned(),
            already_present: true,
        });
    }

    let mut next_content = existing_content;
    if !next_content.is_empty() && !next_content.ends_with('\n') {
        next_content.push('\n');
    }
    next_content.push_str(trimmed_key);
    next_content.push('\n');

    let temporary = format!("{auth_keys_path}.terminalt-key-{}", uuid::Uuid::new_v4());
    let mut temp_file = session
        .create(temporary.clone())
        .await
        .map_err(|error| map_deploy_sftp_error("无法创建远端临时公钥文件", error))?;
    if let Err(error) = temp_file.write_all(next_content.as_bytes()).await {
        let _ = session.remove_file(temporary).await;
        return Err(AppError::ssh_key(
            "SSH-KEY-DEPLOY-FAILED",
            "无法写入远端 authorized_keys 临时文件",
            error.to_string(),
            true,
        ));
    }
    let _ = temp_file.shutdown().await;
    if let Err(error) = session
        .set_metadata(
            temporary.clone(),
            russh_sftp::protocol::FileAttributes {
                permissions: Some(0o600),
                ..Default::default()
            },
        )
        .await
    {
        let _ = session.remove_file(temporary).await;
        return Err(map_deploy_sftp_error("无法设置临时公钥文件权限", error));
    }
    if let Err(error) = replace_remote_file(
        session,
        &temporary,
        &auth_keys_path,
        &uuid::Uuid::new_v4().to_string(),
        true,
    )
    .await
    {
        let _ = session.remove_file(temporary).await;
        return Err(AppError::ssh_key(
            "SSH-KEY-DEPLOY-FAILED",
            "远端 authorized_keys 原子替换失败",
            error.technical_details.unwrap_or(error.message),
            true,
        ));
    }
    session
        .set_metadata(
            auth_keys_path.clone(),
            russh_sftp::protocol::FileAttributes {
                permissions: Some(0o600),
                ..Default::default()
            },
        )
        .await
        .map_err(|error| map_deploy_sftp_error("无法确保 authorized_keys 权限", error))?;

    Ok(DeployPublicKeyResult {
        remote_path: auth_keys_path,
        fingerprint_sha256: fingerprint_sha256.to_owned(),
        already_present: false,
    })
}

fn key_material_identity(openssh_line: &str) -> (String, String) {
    if let Ok(parsed) = ssh_key::PublicKey::from_openssh(openssh_line) {
        if let Ok(canonical) = parsed.to_openssh() {
            let mut parts = canonical.split_whitespace();
            let algo = parts.next().unwrap_or_default().to_owned();
            let blob = parts.next().unwrap_or_default().to_owned();
            return (algo, blob);
        }
    }
    let mut parts = openssh_line.split_whitespace();
    let algo = parts.next().unwrap_or_default().to_owned();
    let blob = parts.next().unwrap_or_default().to_owned();
    (algo, blob)
}

fn map_deploy_sftp_error(
    message: &'static str,
    error: russh_sftp::client::error::Error,
) -> AppError {
    AppError::ssh_key("SSH-KEY-DEPLOY-FAILED", message, error.to_string(), true)
}

async fn ensure_sftp_session<'a>(
    handle: &client::Handle<VerifiedHandler>,
    sftp: &'a mut Option<SftpSession>,
) -> Result<&'a SftpSession, AppError> {
    if sftp.is_none() {
        let channel = handle
            .channel_open_session()
            .await
            .map_err(map_sftp_ssh_error)?;
        channel
            .request_subsystem(true, "sftp")
            .await
            .map_err(map_sftp_ssh_error)?;
        let session = SftpSession::new(channel.into_stream())
            .await
            .map_err(map_sftp_error)?;
        session.set_timeout(1);
        *sftp = Some(session);
    }
    Ok(sftp.as_ref().expect("SFTP session initialized above"))
}

const MAX_REMOTE_EDIT_BYTES: u64 = 1024 * 1024;

async fn read_remote_text(
    handle: &client::Handle<VerifiedHandler>,
    sftp: &mut Option<SftpSession>,
    path: String,
) -> Result<RemoteTextFile, AppError> {
    validate_remote_text_path(&path)?;
    let session = ensure_sftp_session(handle, sftp).await?;
    let metadata = session
        .metadata(path.clone())
        .await
        .map_err(map_sftp_error)?;
    let total_size = metadata.size.unwrap_or(0);
    let truncated = total_size > MAX_REMOTE_EDIT_BYTES;
    let file = session.open(path.clone()).await.map_err(map_sftp_error)?;
    let mut bytes = Vec::with_capacity(total_size.min(MAX_REMOTE_EDIT_BYTES) as usize);
    file.take(MAX_REMOTE_EDIT_BYTES)
        .read_to_end(&mut bytes)
        .await
        .map_err(|error| {
            AppError::operations(
                "REMOTE-EDIT-SAVE-FAILED",
                "无法读取远端文本",
                error.to_string(),
                true,
            )
        })?;
    if bytes.contains(&0) {
        return Err(AppError::operations(
            "REMOTE-EDIT-NOT-TEXT",
            "远端文件不是可编辑文本",
            "NUL byte detected",
            false,
        ));
    }
    let content = if truncated {
        decode_utf8_trimmed(&bytes).ok_or_else(|| {
            AppError::operations(
                "REMOTE-EDIT-NOT-TEXT",
                "远端文件不是 UTF-8 文本",
                "invalid UTF-8",
                false,
            )
        })?
    } else {
        String::from_utf8(bytes).map_err(|_| {
            AppError::operations(
                "REMOTE-EDIT-NOT-TEXT",
                "远端文件不是 UTF-8 文本",
                "invalid UTF-8",
                false,
            )
        })?
    };
    Ok(remote_text_model(
        path, content, &metadata, total_size, truncated,
    ))
}

fn decode_utf8_trimmed(bytes: &[u8]) -> Option<String> {
    match std::str::from_utf8(bytes) {
        Ok(text) => Some(text.to_owned()),
        Err(error) if error.error_len().is_none() && error.valid_up_to() > 0 => {
            std::str::from_utf8(&bytes[..error.valid_up_to()])
                .ok()
                .map(str::to_owned)
        }
        Err(_) => None,
    }
}

async fn save_remote_text(
    handle: &client::Handle<VerifiedHandler>,
    sftp: &mut Option<SftpSession>,
    path: String,
    content: String,
    expected_version: String,
    overwrite: bool,
) -> Result<RemoteTextFile, AppError> {
    validate_remote_text_path(&path)?;
    if content.len() as u64 > MAX_REMOTE_EDIT_BYTES || content.contains('\0') {
        return Err(AppError::operations(
            "REMOTE-EDIT-FILE-TOO-LARGE",
            "编辑内容超过限制或包含 NUL",
            "content limit",
            false,
        ));
    }
    let current = read_remote_text(handle, sftp, path.clone()).await?;
    if current.read_only || current.truncated {
        return Err(AppError::operations(
            "REMOTE-EDIT-FILE-TOO-LARGE",
            "远端文件超过 1 MiB 编辑上限，当前仅支持只读预览",
            format!("size={}", current.total_size),
            false,
        ));
    }
    if !overwrite && current.version != expected_version {
        return Err(AppError::operations(
            "REMOTE-EDIT-CONFLICT",
            "远端文件已被其他程序修改",
            "version token changed",
            false,
        ));
    }
    let session = ensure_sftp_session(handle, sftp).await?;
    let temporary = format!("{path}.terminalt-edit-{}", uuid::Uuid::new_v4());
    let mut file = session
        .create(temporary.clone())
        .await
        .map_err(map_sftp_error)?;
    if let Err(error) = file.write_all(content.as_bytes()).await {
        let _ = session.remove_file(temporary).await;
        return Err(AppError::operations(
            "REMOTE-EDIT-SAVE-FAILED",
            "无法写入远端临时文件",
            error.to_string(),
            true,
        ));
    }
    let _ = file.shutdown().await;
    if let Some(mode) = current.permission_mode {
        let _ = session
            .set_metadata(
                temporary.clone(),
                russh_sftp::protocol::FileAttributes {
                    permissions: Some(mode),
                    ..Default::default()
                },
            )
            .await;
    }
    if let Err(error) = replace_remote_file(
        session,
        &temporary,
        &path,
        &uuid::Uuid::new_v4().to_string(),
        true,
    )
    .await
    {
        let _ = session.remove_file(temporary).await;
        return Err(AppError::operations(
            "REMOTE-EDIT-SAVE-FAILED",
            "远端文件原子替换失败",
            error.message,
            true,
        ));
    }
    read_remote_text(handle, sftp, path).await
}

fn remote_text_model(
    path: String,
    content: String,
    metadata: &russh_sftp::protocol::FileAttributes,
    total_size: u64,
    truncated: bool,
) -> RemoteTextFile {
    let version = format!("{:x}", Sha256::digest(content.as_bytes()));
    let encoding = if content.starts_with('\u{FEFF}') {
        "utf-8-bom"
    } else {
        "utf-8"
    };
    let line_ending = detect_line_ending(&content);
    RemoteTextFile {
        path,
        size: content.len() as u64,
        total_size,
        truncated,
        read_only: truncated,
        line_ending: line_ending.to_owned(),
        encoding: encoding.to_owned(),
        content,
        modified_at: metadata
            .modified()
            .ok()
            .map(|value| chrono::DateTime::<chrono::Utc>::from(value).to_rfc3339()),
        permission_mode: metadata.permissions.map(|mode| mode & 0o7777),
        version,
    }
}

fn detect_line_ending(content: &str) -> &'static str {
    let mut has_crlf = false;
    let mut has_lf = false;
    let bytes = content.as_bytes();
    for (index, byte) in bytes.iter().enumerate() {
        if *byte == b'\n' {
            if index > 0 && bytes[index - 1] == b'\r' {
                has_crlf = true;
            } else {
                has_lf = true;
            }
            if has_crlf && has_lf {
                return "mixed";
            }
        }
    }
    if has_crlf {
        "crlf"
    } else {
        "lf"
    }
}
fn validate_remote_text_path(path: &str) -> Result<(), AppError> {
    if !path.starts_with('/') || path.len() > 4096 || path.contains('\0') {
        Err(AppError::operations(
            "REMOTE-EDIT-SAVE-FAILED",
            "远端编辑路径无效",
            "path must be absolute",
            false,
        ))
    } else {
        Ok(())
    }
}

async fn browse_remote_directory(
    handle: &client::Handle<VerifiedHandler>,
    sftp: &mut Option<SftpSession>,
    requested_path: String,
    cursor: Option<String>,
) -> Result<RemoteDirectoryListing, AppError> {
    let session = ensure_sftp_session(handle, sftp).await?;
    let result = async {
        let path = session
            .canonicalize(requested_path)
            .await
            .map_err(map_sftp_error)?;
        let raw_entries = session
            .read_dir(path.clone())
            .await
            .map_err(map_sftp_error)?
            .collect::<Vec<_>>();
        if raw_entries.len() > 100_000 {
            return Err(AppError::sftp(
                "SFTP-RECURSIVE-LIMIT",
                "远端目录条目超过安全上限",
                "directory contains more than 100000 entries",
            ));
        }
        let mut entries = Vec::with_capacity(raw_entries.len());
        for entry in raw_entries {
            let metadata = entry.metadata();
            let file_type = entry.file_type();
            let entry_path = entry.path();
            entries.push(RemoteDirectoryEntry {
                name: entry.file_name(),
                path: entry_path.clone(),
                kind: match file_type {
                    FileType::Dir => RemoteEntryKind::Directory,
                    FileType::File => RemoteEntryKind::File,
                    FileType::Symlink => RemoteEntryKind::Symlink,
                    FileType::Other => RemoteEntryKind::Other,
                },
                size: metadata.size.unwrap_or(0),
                modified_at: metadata
                    .modified()
                    .ok()
                    .map(|value| chrono::DateTime::<chrono::Utc>::from(value).to_rfc3339()),
                permissions: format!(
                    "{}{}",
                    match file_type {
                        FileType::Dir => "d",
                        FileType::File => "-",
                        FileType::Symlink => "l",
                        FileType::Other => "?",
                    },
                    metadata.permissions()
                ),
                permission_mode: metadata.permissions.map(|mode| mode & 0o7777),
                uid: metadata.uid,
                gid: metadata.gid,
                symlink_target: if file_type == FileType::Symlink {
                    session.read_link(entry_path).await.ok()
                } else {
                    None
                },
            });
        }
        entries.sort_by(|left, right| {
            let left_directory = left.kind == RemoteEntryKind::Directory;
            let right_directory = right.kind == RemoteEntryKind::Directory;
            right_directory
                .cmp(&left_directory)
                .then_with(|| left.name.to_lowercase().cmp(&right.name.to_lowercase()))
        });
        let offset = cursor
            .as_deref()
            .unwrap_or("0")
            .parse::<usize>()
            .map_err(|_| AppError::validation("目录加载游标无效"))?;
        let total = entries.len();
        let page = entries
            .into_iter()
            .skip(offset)
            .take(1000)
            .collect::<Vec<_>>();
        let next_offset = offset.saturating_add(page.len());
        let next_cursor = (next_offset < total).then(|| next_offset.to_string());
        Ok(RemoteDirectoryListing {
            parent_path: parent_remote_path(&path),
            path,
            entries: page,
            truncated: next_cursor.is_some(),
            next_cursor,
        })
    }
    .await;

    if result.is_err() {
        *sftp = None;
    }
    result
}

async fn create_remote_directory(
    handle: &client::Handle<VerifiedHandler>,
    sftp: &mut Option<SftpSession>,
    parent_path: String,
    name: String,
) -> Result<(), AppError> {
    let session = ensure_sftp_session(handle, sftp).await?;
    let parent = session
        .canonicalize(parent_path)
        .await
        .map_err(map_sftp_error)?;
    let target = join_remote_path(&parent, &name);
    if session
        .try_exists(target.clone())
        .await
        .map_err(map_sftp_error)?
    {
        return Err(AppError::sftp(
            "SFTP-TARGET-EXISTS",
            "同名文件或目录已存在",
            target,
        ));
    }
    session.create_dir(target).await.map_err(map_sftp_error)
}

async fn rename_remote_entry(
    handle: &client::Handle<VerifiedHandler>,
    sftp: &mut Option<SftpSession>,
    path: String,
    new_name: String,
) -> Result<(), AppError> {
    let session = ensure_sftp_session(handle, sftp).await?;
    session
        .symlink_metadata(path.clone())
        .await
        .map_err(map_sftp_error)?;
    let parent =
        parent_remote_path(&path).ok_or_else(|| AppError::validation("不能重命名远端根目录"))?;
    let target = join_remote_path(&parent, &new_name);
    if session
        .try_exists(target.clone())
        .await
        .map_err(map_sftp_error)?
    {
        return Err(AppError::sftp(
            "SFTP-TARGET-EXISTS",
            "同名文件或目录已存在",
            target,
        ));
    }
    session.rename(path, target).await.map_err(map_sftp_error)
}

async fn delete_remote_entries(
    handle: &client::Handle<VerifiedHandler>,
    sftp: &mut Option<SftpSession>,
    paths: Vec<String>,
    recursive: bool,
) -> Result<(), AppError> {
    let session = ensure_sftp_session(handle, sftp).await?;
    let mut plan = Vec::new();
    for path in paths {
        let metadata = session
            .symlink_metadata(path.clone())
            .await
            .map_err(map_sftp_error)?;
        if metadata.file_type() == FileType::Dir && recursive {
            plan.extend(scan_remote_tree(session, path, true).await?);
        } else {
            plan.push((path, metadata.file_type(), 0));
        }
    }
    plan.sort_by(|left, right| right.2.cmp(&left.2));
    for (path, kind, _) in plan {
        match kind {
            FileType::Dir => session.remove_dir(path).await.map_err(map_sftp_error)?,
            FileType::File | FileType::Symlink => {
                session.remove_file(path).await.map_err(map_sftp_error)?
            }
            FileType::Other => {
                return Err(AppError::sftp(
                    "SFTP-UNSUPPORTED-ENTRY",
                    "不支持删除此类型的远端对象",
                    path,
                ));
            }
        }
    }
    Ok(())
}

async fn change_remote_permissions(
    handle: &client::Handle<VerifiedHandler>,
    sftp: &mut Option<SftpSession>,
    paths: Vec<String>,
    mode: u32,
    recursive: bool,
) -> Result<(), AppError> {
    let session = ensure_sftp_session(handle, sftp).await?;
    let mut targets = Vec::new();
    for path in paths {
        let metadata = session
            .symlink_metadata(path.clone())
            .await
            .map_err(map_sftp_error)?;
        if recursive && metadata.file_type() == FileType::Dir {
            targets.extend(scan_remote_tree(session, path, false).await?);
        } else {
            targets.push((path, metadata.file_type(), 0));
        }
    }
    for (path, kind, _) in targets {
        if kind == FileType::Symlink {
            continue;
        }
        let attributes = russh_sftp::protocol::FileAttributes {
            permissions: Some(mode),
            ..Default::default()
        };
        session
            .set_metadata(path.clone(), attributes)
            .await
            .map_err(|error| {
                AppError::sftp(
                    "SFTP-PERMISSION-CHANGE-FAILED",
                    "无法修改远端权限",
                    format!("path={path}: {error}"),
                )
            })?;
    }
    Ok(())
}

async fn create_remote_symlink(
    handle: &client::Handle<VerifiedHandler>,
    sftp: &mut Option<SftpSession>,
    parent_path: String,
    name: String,
    target_path: String,
) -> Result<(), AppError> {
    let session = ensure_sftp_session(handle, sftp).await?;
    let parent = session
        .canonicalize(parent_path)
        .await
        .map_err(map_sftp_error)?;
    let link_path = join_remote_path(&parent, &name);
    if session.symlink_metadata(link_path.clone()).await.is_ok() {
        return Err(AppError::sftp(
            "SFTP-TARGET-EXISTS",
            "同名文件、目录或软链接已存在",
            link_path,
        ));
    }
    // OpenSSH sftp-server reverses SSH_FXP_SYMLINK wire fields (targetpath first, linkpath second).
    session
        .symlink(target_path, link_path.clone())
        .await
        .map_err(|error| {
            AppError::sftp(
                "SFTP-SYMLINK-FAILED",
                "无法创建远端软链接（服务端可能不支持该协议扩展）",
                format!("link={link_path}: {error}"),
            )
        })
}

async fn change_remote_ownership(
    handle: &client::Handle<VerifiedHandler>,
    sftp: &mut Option<SftpSession>,
    paths: Vec<String>,
    uid: Option<u32>,
    gid: Option<u32>,
    recursive: bool,
) -> Result<(), AppError> {
    if uid.is_none() && gid.is_none() {
        return Err(AppError::validation("请至少指定 UID 或 GID"));
    }
    let session = ensure_sftp_session(handle, sftp).await?;
    let mut targets = Vec::new();
    for path in paths {
        let metadata = session
            .symlink_metadata(path.clone())
            .await
            .map_err(map_sftp_error)?;
        if recursive && metadata.file_type() == FileType::Dir {
            targets.extend(scan_remote_tree(session, path, false).await?);
        } else {
            targets.push((path, metadata.file_type(), 0));
        }
    }
    for (path, kind, _) in targets {
        if kind == FileType::Symlink {
            continue;
        }
        let attributes = russh_sftp::protocol::FileAttributes {
            uid,
            gid,
            ..Default::default()
        };
        session
            .set_metadata(path.clone(), attributes)
            .await
            .map_err(|error| {
                AppError::sftp(
                    "SFTP-CHOWN-FAILED",
                    "无法修改远端文件属主（可能缺少 root/chown 权限或服务端不支持）",
                    format!("path={path}: {error}"),
                )
            })?;
    }
    Ok(())
}

async fn scan_remote_tree(
    session: &SftpSession,
    root: String,
    include_symlinks: bool,
) -> Result<Vec<(String, FileType, usize)>, AppError> {
    const MAX_DEPTH: usize = 64;
    const MAX_ENTRIES: usize = 100_000;
    const MAX_PENDING: usize = 10_000;
    let root_prefix = format!("{}/", root.trim_end_matches('/'));
    let mut pending = vec![(root.clone(), 0_usize)];
    let mut result = Vec::new();
    while let Some((path, depth)) = pending.pop() {
        if depth > MAX_DEPTH || result.len() >= MAX_ENTRIES || pending.len() > MAX_PENDING {
            return Err(AppError::sftp(
                "SFTP-RECURSIVE-LIMIT",
                "递归操作超过安全上限",
                format!("root={root} depth={depth} entries={}", result.len()),
            ));
        }
        let metadata = session
            .symlink_metadata(path.clone())
            .await
            .map_err(map_sftp_error)?;
        let kind = metadata.file_type();
        if path != root && !path.starts_with(&root_prefix) {
            return Err(AppError::sftp(
                "SFTP-PATH-ESCAPE",
                "远端路径越过所选根目录",
                format!("root={root} path={path}"),
            ));
        }
        result.push((path.clone(), kind, depth));
        if kind == FileType::Dir {
            let entries = session.read_dir(path).await.map_err(map_sftp_error)?;
            for entry in entries {
                let entry_kind = entry.file_type();
                if entry_kind == FileType::Symlink && !include_symlinks {
                    continue;
                }
                pending.push((entry.path(), depth + 1));
            }
        }
    }
    Ok(result)
}

fn join_remote_path(parent: &str, name: &str) -> String {
    if parent == "/" {
        format!("/{name}")
    } else {
        format!("{}/{name}", parent.trim_end_matches('/'))
    }
}

#[derive(Clone)]
enum TransferSink {
    Tauri(AppHandle),
    #[cfg(test)]
    Test {
        events: Arc<std::sync::Mutex<Vec<TransferTask>>>,
        conflicts: Arc<std::sync::Mutex<Vec<TransferConflictPromptPayload>>>,
        limiter: Arc<TransferLimiter>,
        broker: Arc<TransferConflictBroker>,
    },
}

impl TransferSink {
    fn emit_task(&self, task: TransferTask) {
        match self {
            Self::Tauri(app) => emit_transfer(app, task),
            #[cfg(test)]
            Self::Test { events, .. } => {
                if let Ok(mut guard) = events.lock() {
                    guard.push(task);
                }
            }
        }
    }

    fn emit_conflict(&self, payload: TransferConflictPromptPayload) {
        match self {
            Self::Tauri(app) => {
                let _ = app.emit(TRANSFER_CONFLICT_EVENT, payload);
            }
            #[cfg(test)]
            Self::Test { conflicts, .. } => {
                if let Ok(mut guard) = conflicts.lock() {
                    guard.push(payload);
                }
            }
        }
    }

    fn limiter(&self) -> &TransferLimiter {
        match self {
            Self::Tauri(app) => app.state::<TransferLimiter>().inner(),
            #[cfg(test)]
            Self::Test { limiter, .. } => limiter,
        }
    }

    fn broker(&self) -> &TransferConflictBroker {
        match self {
            Self::Tauri(app) => app.state::<TransferConflictBroker>().inner(),
            #[cfg(test)]
            Self::Test { broker, .. } => broker,
        }
    }

    fn record_diagnostic(&self, task: &TransferTask) {
        match self {
            Self::Tauri(app) => {
                app.state::<crate::diagnostics::DiagnosticLog>().record(
                    "sftp-transfer",
                    task.error.as_deref(),
                    &format!(
                        "session={} direction={:?} status={:?} bytes={}",
                        task.session_id, task.direction, task.status, task.transferred_bytes
                    ),
                );
            }
            #[cfg(test)]
            Self::Test { .. } => {}
        }
    }
}

fn new_transfer_task(
    session_id: &str,
    direction: TransferDirection,
    sources: Vec<String>,
    target_directory: String,
    conflict_policy: TransferConflictPolicy,
    bandwidth_limit_kbps: u64,
) -> TransferTask {
    let file_name = if sources.len() == 1 {
        transfer_source_name(&sources[0], direction).unwrap_or_else(|| "未命名对象".to_owned())
    } else {
        format!("{} 个对象", sources.len())
    };
    TransferTask {
        id: uuid::Uuid::new_v4().to_string(),
        created_at: chrono::Utc::now().to_rfc3339(),
        session_id: session_id.to_owned(),
        file_name,
        direction,
        source: sources.first().cloned().unwrap_or_default(),
        target: target_directory.clone(),
        sources,
        target_directory,
        conflict_policy,
        transferred_bytes: 0,
        total_bytes: None,
        total_files: 0,
        total_directories: 0,
        completed_files: 0,
        completed_directories: 0,
        skipped_files: 0,
        bytes_per_second: 0,
        current_path: None,
        elapsed_seconds: 0,
        bandwidth_limit_kbps,
        resumable: true,
        status: TransferStatus::Queued,
        error: None,
        errors: Vec::new(),
    }
}

fn emit_transfer(app: &AppHandle, task: TransferTask) {
    let persist = matches!(
        task.status,
        TransferStatus::Queued
            | TransferStatus::Paused
            | TransferStatus::Completed
            | TransferStatus::Failed
            | TransferStatus::Cancelled
    );
    if let Err(error) = app
        .state::<crate::transfer_registry::TransferRegistry>()
        .record(task.clone(), persist)
    {
        log::error!("{}: {}", error.code, error.message);
    }
    let _ = app.emit(TRANSFER_PROGRESS_EVENT, TransferProgressPayload { task });
}

async fn run_transfer(
    app: AppHandle,
    handle: Arc<client::Handle<VerifiedHandler>>,
    task: TransferTask,
    signal: watch::Receiver<TransferSignal>,
    limit_atomic: Arc<AtomicU64>,
) {
    let sink = TransferSink::Tauri(app);
    run_transfer_with_sink(&sink, handle, task, signal, limit_atomic).await;
}

async fn run_transfer_with_sink(
    sink: &TransferSink,
    handle: Arc<client::Handle<VerifiedHandler>>,
    mut task: TransferTask,
    mut signal: watch::Receiver<TransferSignal>,
    limit_atomic: Arc<AtomicU64>,
) {
    let permit = match acquire_permit_or_pause(sink, &mut task, &mut signal, false).await {
        Ok(permit) => permit,
        Err(error) => {
            task.status = TransferStatus::Cancelled;
            task.resumable = false;
            task.bytes_per_second = 0;
            task.error = (error.code != "TRANSFER-CANCELLED").then_some(error.message);
            sink.emit_task(task);
            return;
        }
    };
    task.status = TransferStatus::Scanning;
    sink.emit_task(task.clone());
    let started = Instant::now();
    let result = execute_transfer_job(
        sink,
        &handle,
        &mut task,
        &mut signal,
        &limit_atomic,
        permit,
        started,
    )
    .await;
    match result {
        Ok(()) if task.errors.is_empty() => task.status = TransferStatus::Completed,
        Ok(()) => {
            task.status = TransferStatus::Failed;
            task.error = Some(format!("{} 个项目失败", task.errors.len()));
        }
        Err(error)
            if error.code == "TRANSFER-CANCELLED" || error.code == "SFTP-CONFLICT-CANCELLED" =>
        {
            task.status = TransferStatus::Cancelled;
        }
        Err(error) => {
            task.status = TransferStatus::Failed;
            task.error = Some(error.message);
        }
    }
    task.resumable = false;
    task.bytes_per_second = 0;
    task.current_path = None;
    task.elapsed_seconds = started.elapsed().as_secs();
    sink.record_diagnostic(&task);
    sink.emit_task(task);
}

async fn wait_until_resumed(
    sink: &TransferSink,
    task: &mut TransferTask,
    signal: &mut watch::Receiver<TransferSignal>,
    emit_running: bool,
) -> Result<(), AppError> {
    loop {
        let state = *signal.borrow_and_update();
        match state {
            TransferSignal::Running => {
                if emit_running && !matches!(task.status, TransferStatus::Running) {
                    task.status = TransferStatus::Running;
                    sink.emit_task(task.clone());
                }
                return Ok(());
            }
            TransferSignal::Paused => {
                task.status = TransferStatus::Paused;
                task.bytes_per_second = 0;
                sink.emit_task(task.clone());
                if signal.changed().await.is_err() {
                    return Err(cancelled_error());
                }
            }
            TransferSignal::Cancelled => return Err(cancelled_error()),
        }
    }
}

async fn acquire_permit_or_pause(
    sink: &TransferSink,
    task: &mut TransferTask,
    signal: &mut watch::Receiver<TransferSignal>,
    emit_running: bool,
) -> Result<TransferPermit, AppError> {
    loop {
        wait_until_resumed(sink, task, signal, emit_running).await?;
        let mut acquired = std::pin::pin!(sink.limiter().acquire());
        tokio::select! {
            result = &mut acquired => {
                if *signal.borrow() == TransferSignal::Cancelled {
                    return Err(cancelled_error());
                }
                if *signal.borrow() == TransferSignal::Paused {
                    drop(result);
                    continue;
                }
                return result;
            }
            changed = signal.changed() => {
                if changed.is_err() || *signal.borrow() == TransferSignal::Cancelled {
                    return Err(cancelled_error());
                }
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TransferItemKind {
    Directory,
    File,
}

struct TransferItem {
    source: String,
    target: String,
    kind: TransferItemKind,
    size: u64,
    modified_at: Option<u32>,
}

struct TransferPlan {
    items: Vec<TransferItem>,
    files: u64,
    directories: u64,
    bytes: u64,
    skipped: u64,
}

async fn execute_transfer_job(
    sink: &TransferSink,
    handle: &client::Handle<VerifiedHandler>,
    task: &mut TransferTask,
    signal: &mut watch::Receiver<TransferSignal>,
    limit_atomic: &Arc<AtomicU64>,
    initial_permit: TransferPermit,
    started: Instant,
) -> Result<(), AppError> {
    let plan = match task.direction {
        TransferDirection::Upload => scan_local_sources(task, signal).await?,
        TransferDirection::Download => scan_remote_sources(handle, task, signal).await?,
    };
    task.total_files = plan.files;
    task.total_directories = plan.directories;
    task.total_bytes = Some(plan.bytes);
    task.skipped_files = plan.skipped;
    task.status = TransferStatus::Running;
    sink.emit_task(task.clone());

    let mut permit = Some(initial_permit);
    let mut effective_policy = task.conflict_policy;

    for item in plan.items {
        if *signal.borrow() == TransferSignal::Cancelled {
            return Err(cancelled_error());
        }
        if *signal.borrow() == TransferSignal::Paused {
            permit.take();
            permit = Some(acquire_permit_or_pause(sink, task, signal, true).await?);
        }
        if permit.is_none() {
            permit = Some(acquire_permit_or_pause(sink, task, signal, true).await?);
        }

        task.current_path = Some(item.source.clone());
        task.source = item.source.clone();
        task.target = item.target.clone();
        let result = match (task.direction, item.kind) {
            (TransferDirection::Upload, TransferItemKind::Directory) => {
                ensure_remote_directory(handle, &item.target).await
            }
            (TransferDirection::Download, TransferItemKind::Directory) => {
                tokio::fs::create_dir_all(&item.target)
                    .await
                    .map_err(|error| {
                        AppError::sftp("LOCAL-WRITE-FAILED", "无法创建本地目录", error.to_string())
                    })
            }
            (TransferDirection::Upload, TransferItemKind::File) => {
                let target = resolve_remote_conflict(
                    sink,
                    handle,
                    task,
                    &item,
                    &mut effective_policy,
                    signal,
                )
                .await?;
                if let Some(target) = target {
                    task.target = target;
                    let active_permit = permit
                        .take()
                        .expect("transfer permit held before starting file upload");
                    let (outcome, next_permit) = upload_file_resumable(
                        sink,
                        handle,
                        task,
                        item.modified_at,
                        signal,
                        limit_atomic,
                        active_permit,
                        started,
                    )
                    .await;
                    permit = next_permit;
                    if outcome.is_ok() {
                        set_remote_modified_time(handle, &task.target, item.modified_at).await
                    } else {
                        outcome
                    }
                } else {
                    task.skipped_files += 1;
                    continue;
                }
            }
            (TransferDirection::Download, TransferItemKind::File) => {
                let target = resolve_local_conflict(
                    sink,
                    handle,
                    task,
                    &item,
                    &mut effective_policy,
                    signal,
                )
                .await?;
                if let Some(target) = target {
                    task.target = target;
                    let active_permit = permit
                        .take()
                        .expect("transfer permit held before starting file download");
                    let (outcome, next_permit) = download_file_resumable(
                        sink,
                        handle,
                        task,
                        item.modified_at,
                        signal,
                        limit_atomic,
                        active_permit,
                        started,
                    )
                    .await;
                    permit = next_permit;
                    if outcome.is_ok() {
                        set_local_modified_time(task.target.clone(), item.modified_at).await
                    } else {
                        outcome
                    }
                } else {
                    task.skipped_files += 1;
                    continue;
                }
            }
        };
        match result {
            Ok(()) if item.kind == TransferItemKind::Directory => task.completed_directories += 1,
            Ok(()) => task.completed_files += 1,
            Err(error)
                if error.code == "TRANSFER-CANCELLED"
                    || error.code == "SFTP-CONFLICT-CANCELLED"
                    || error.code == "SFTP-CONFLICT-TIMEOUT" =>
            {
                return Err(error)
            }
            Err(error) => {
                if task.errors.len() < 20 {
                    task.errors.push(format!(
                        "{} [{}]: {}",
                        item.source, error.code, error.message
                    ));
                }
            }
        }
        task.elapsed_seconds = started.elapsed().as_secs();
        update_transfer_progress(sink, task, started);
    }
    Ok(())
}

fn transfer_source_name(source: &str, direction: TransferDirection) -> Option<String> {
    match direction {
        TransferDirection::Upload => std::path::Path::new(source)
            .file_name()
            .map(|value| value.to_string_lossy().into_owned()),
        TransferDirection::Download => source
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .filter(|value| !value.is_empty())
            .map(str::to_owned),
    }
}

async fn scan_local_sources(
    task: &TransferTask,
    signal: &watch::Receiver<TransferSignal>,
) -> Result<TransferPlan, AppError> {
    const MAX_DEPTH: usize = 64;
    const MAX_ENTRIES: usize = 100_000;
    let mut pending = Vec::new();
    for source in &task.sources {
        let name = transfer_source_name(source, TransferDirection::Upload).ok_or_else(|| {
            AppError::sftp("TRANSFER-SCAN-FAILED", "无法确定本地对象名称", source)
        })?;
        pending.push((
            std::path::PathBuf::from(source),
            join_remote_path(&task.target_directory, &name),
            0_usize,
        ));
    }
    let mut plan = TransferPlan {
        items: Vec::new(),
        files: 0,
        directories: 0,
        bytes: 0,
        skipped: 0,
    };
    while let Some((source, target, depth)) = pending.pop() {
        if *signal.borrow() == TransferSignal::Cancelled {
            return Err(cancelled_error());
        }
        if depth > MAX_DEPTH || plan.items.len() >= MAX_ENTRIES || pending.len() > 10_000 {
            return Err(recursive_limit_error(depth, plan.items.len()));
        }
        if target.len() > 4096 {
            return Err(AppError::sftp(
                "TRANSFER-SCAN-FAILED",
                "远端目标路径超过长度限制",
                target,
            ));
        }
        let metadata = tokio::fs::symlink_metadata(&source)
            .await
            .map_err(|error| {
                AppError::sftp(
                    "TRANSFER-SCAN-FAILED",
                    "无法扫描本地对象",
                    format!("{}: {error}", source.display()),
                )
            })?;
        if metadata.file_type().is_symlink() {
            plan.skipped += 1;
            continue;
        }
        if metadata.is_dir() {
            plan.directories += 1;
            plan.items.push(TransferItem {
                source: source.display().to_string(),
                target: target.clone(),
                kind: TransferItemKind::Directory,
                size: 0,
                modified_at: modified_timestamp(&metadata),
            });
            let mut entries = tokio::fs::read_dir(&source).await.map_err(|error| {
                AppError::sftp(
                    "TRANSFER-SCAN-FAILED",
                    "无法读取本地目录",
                    format!("{}: {error}", source.display()),
                )
            })?;
            while let Some(entry) = entries.next_entry().await.map_err(|error| {
                AppError::sftp(
                    "TRANSFER-SCAN-FAILED",
                    "无法扫描本地目录",
                    error.to_string(),
                )
            })? {
                let name = entry.file_name().to_string_lossy().into_owned();
                pending.push((entry.path(), join_remote_path(&target, &name), depth + 1));
            }
        } else if metadata.is_file() {
            plan.files += 1;
            plan.bytes = plan.bytes.saturating_add(metadata.len());
            plan.items.push(TransferItem {
                source: source.display().to_string(),
                target,
                kind: TransferItemKind::File,
                size: metadata.len(),
                modified_at: modified_timestamp(&metadata),
            });
        } else {
            plan.skipped += 1;
        }
    }
    plan.items
        .sort_by_key(|item| item.kind != TransferItemKind::Directory);
    Ok(plan)
}

async fn scan_remote_sources(
    handle: &client::Handle<VerifiedHandler>,
    task: &TransferTask,
    signal: &watch::Receiver<TransferSignal>,
) -> Result<TransferPlan, AppError> {
    const MAX_DEPTH: usize = 64;
    const MAX_ENTRIES: usize = 100_000;
    let sftp = open_transfer_sftp(handle).await?;
    let mut pending = Vec::new();
    for source in &task.sources {
        let name = transfer_source_name(source, TransferDirection::Download).ok_or_else(|| {
            AppError::sftp("TRANSFER-SCAN-FAILED", "无法确定远端对象名称", source)
        })?;
        pending.push((
            source.clone(),
            std::path::PathBuf::from(&task.target_directory).join(name),
            0_usize,
        ));
    }
    let mut plan = TransferPlan {
        items: Vec::new(),
        files: 0,
        directories: 0,
        bytes: 0,
        skipped: 0,
    };
    while let Some((source, target, depth)) = pending.pop() {
        if *signal.borrow() == TransferSignal::Cancelled {
            let _ = sftp.close().await;
            return Err(cancelled_error());
        }
        if depth > MAX_DEPTH || plan.items.len() >= MAX_ENTRIES || pending.len() > 10_000 {
            let _ = sftp.close().await;
            return Err(recursive_limit_error(depth, plan.items.len()));
        }
        if source.len() > 4096 || target.as_os_str().len() > 4096 {
            let _ = sftp.close().await;
            return Err(AppError::sftp(
                "TRANSFER-SCAN-FAILED",
                "传输路径超过长度限制",
                source,
            ));
        }
        let metadata = sftp
            .symlink_metadata(source.clone())
            .await
            .map_err(map_sftp_error)?;
        match metadata.file_type() {
            FileType::Symlink => plan.skipped += 1,
            FileType::Dir => {
                plan.directories += 1;
                plan.items.push(TransferItem {
                    source: source.clone(),
                    target: target.display().to_string(),
                    kind: TransferItemKind::Directory,
                    size: 0,
                    modified_at: metadata.mtime,
                });
                let child_prefix = format!("{}/", source.trim_end_matches('/'));
                let entries = sftp
                    .read_dir(source.clone())
                    .await
                    .map_err(map_sftp_error)?;
                for entry in entries {
                    let entry_path = entry.path();
                    if !entry_path.starts_with(&child_prefix) {
                        let _ = sftp.close().await;
                        return Err(AppError::sftp(
                            "SFTP-PATH-ESCAPE",
                            "远端目录返回了根路径以外的对象",
                            entry_path,
                        ));
                    }
                    pending.push((entry_path, target.join(entry.file_name()), depth + 1));
                }
            }
            FileType::File => {
                let size = metadata.size.unwrap_or(0);
                plan.files += 1;
                plan.bytes = plan.bytes.saturating_add(size);
                plan.items.push(TransferItem {
                    source,
                    target: target.display().to_string(),
                    kind: TransferItemKind::File,
                    size,
                    modified_at: metadata.mtime,
                });
            }
            FileType::Other => plan.skipped += 1,
        }
    }
    let _ = sftp.close().await;
    plan.items
        .sort_by_key(|item| item.kind != TransferItemKind::Directory);
    Ok(plan)
}

fn recursive_limit_error(depth: usize, entries: usize) -> AppError {
    AppError::sftp(
        "SFTP-RECURSIVE-LIMIT",
        "递归传输超过安全上限",
        format!("depth={depth} entries={entries}"),
    )
}

fn modified_timestamp(metadata: &std::fs::Metadata) -> Option<u32> {
    metadata
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs()
        .try_into()
        .ok()
}

fn format_unix_mtime(mtime: Option<u32>) -> Option<String> {
    mtime.and_then(|secs| {
        chrono::DateTime::<chrono::Utc>::from_timestamp(i64::from(secs), 0)
            .map(|dt| dt.to_rfc3339())
    })
}

async fn set_remote_modified_time(
    handle: &client::Handle<VerifiedHandler>,
    path: &str,
    modified_at: Option<u32>,
) -> Result<(), AppError> {
    let Some(modified_at) = modified_at else {
        return Ok(());
    };
    let sftp = open_transfer_sftp(handle).await?;
    let attributes = russh_sftp::protocol::FileAttributes {
        mtime: Some(modified_at),
        ..Default::default()
    };
    let result = sftp
        .set_metadata(path.to_owned(), attributes)
        .await
        .map_err(map_sftp_error);
    let _ = sftp.close().await;
    result
}

async fn set_local_modified_time(path: String, modified_at: Option<u32>) -> Result<(), AppError> {
    let Some(modified_at) = modified_at else {
        return Ok(());
    };
    tauri::async_runtime::spawn_blocking(move || {
        let file = std::fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .map_err(|error| {
                AppError::sftp(
                    "LOCAL-WRITE-FAILED",
                    "无法恢复本地文件修改时间",
                    error.to_string(),
                )
            })?;
        let times = std::fs::FileTimes::new()
            .set_modified(std::time::UNIX_EPOCH + Duration::from_secs(u64::from(modified_at)));
        file.set_times(times).map_err(|error| {
            AppError::sftp(
                "LOCAL-WRITE-FAILED",
                "无法恢复本地文件修改时间",
                error.to_string(),
            )
        })
    })
    .await
    .map_err(|error| {
        AppError::sftp(
            "LOCAL-WRITE-FAILED",
            "本地文件时间恢复任务失败",
            error.to_string(),
        )
    })?
}

async fn ensure_remote_directory(
    handle: &client::Handle<VerifiedHandler>,
    path: &str,
) -> Result<(), AppError> {
    let sftp = open_transfer_sftp(handle).await?;
    let result = if sftp
        .try_exists(path.to_owned())
        .await
        .map_err(map_sftp_error)?
    {
        let metadata = sftp
            .symlink_metadata(path.to_owned())
            .await
            .map_err(map_sftp_error)?;
        if metadata.file_type() == FileType::Dir {
            Ok(())
        } else {
            Err(AppError::sftp(
                "TRANSFER-CONFLICT",
                "远端目录路径已被文件占用",
                path,
            ))
        }
    } else {
        sftp.create_dir(path.to_owned())
            .await
            .map_err(map_sftp_error)
    };
    let _ = sftp.close().await;
    result
}

struct ConflictPromptMetadata<'a> {
    source_path: &'a str,
    target_path: &'a str,
    source_size: Option<u64>,
    target_size: Option<u64>,
    source_modified_at: Option<String>,
    target_modified_at: Option<String>,
}

async fn prompt_conflict_decision(
    sink: &TransferSink,
    task: &mut TransferTask,
    metadata: ConflictPromptMetadata<'_>,
    effective_policy: &mut TransferConflictPolicy,
    signal: &mut watch::Receiver<TransferSignal>,
) -> Result<TransferConflictPolicy, AppError> {
    let ConflictPromptMetadata {
        source_path,
        target_path,
        source_size,
        target_size,
        source_modified_at,
        target_modified_at,
    } = metadata;
    let pending = sink.broker().register(&task.session_id, &task.id)?;
    let prompt_id = pending.prompt_id().to_owned();
    let previous_status = task.status;
    task.status = TransferStatus::WaitingConflict;
    task.bytes_per_second = 0;
    sink.emit_task(task.clone());
    sink.emit_conflict(TransferConflictPromptPayload {
        prompt_id,
        session_id: task.session_id.clone(),
        task_id: task.id.clone(),
        direction: task.direction,
        source_path: source_path.to_owned(),
        target_path: target_path.to_owned(),
        source_size,
        target_size,
        source_modified_at,
        target_modified_at,
    });

    let mut wait_fut = std::pin::pin!(pending.wait());
    let mut timeout_fut = std::pin::pin!(tokio::time::sleep(CONFLICT_PROMPT_TIMEOUT));
    let resolution = loop {
        tokio::select! {
            result = &mut wait_fut => break result?,
            _ = &mut timeout_fut => {
                let _ = sink.broker().cancel_task(&task.id);
                return Err(AppError::sftp_conflict(
                    "SFTP-CONFLICT-TIMEOUT",
                    "等待传输冲突确认超时，任务已中止",
                    target_path,
                    true,
                ));
            }
            changed = signal.changed() => {
                if changed.is_err() || *signal.borrow() == TransferSignal::Cancelled {
                    let _ = sink.broker().cancel_task(&task.id);
                    return Err(cancelled_error());
                }
            }
        }
    };

    task.status = if matches!(previous_status, TransferStatus::Paused) {
        TransferStatus::Paused
    } else {
        TransferStatus::Running
    };
    sink.emit_task(task.clone());

    let chosen = match resolution.action {
        TransferConflictAction::Overwrite => TransferConflictPolicy::Overwrite,
        TransferConflictAction::Skip => TransferConflictPolicy::Skip,
        TransferConflictAction::Rename => TransferConflictPolicy::Rename,
        TransferConflictAction::Cancel => {
            return Err(AppError::sftp_conflict(
                "SFTP-CONFLICT-CANCELLED",
                "传输因目标文件冲突已取消",
                target_path,
                false,
            ));
        }
    };
    if resolution.apply_to_all {
        *effective_policy = chosen;
    }
    Ok(chosen)
}

async fn resolve_remote_conflict(
    sink: &TransferSink,
    handle: &client::Handle<VerifiedHandler>,
    task: &mut TransferTask,
    item: &TransferItem,
    effective_policy: &mut TransferConflictPolicy,
    signal: &mut watch::Receiver<TransferSignal>,
) -> Result<Option<String>, AppError> {
    let sftp = open_transfer_sftp(handle).await?;
    let existing = match sftp.metadata(item.target.clone()).await {
        Ok(attrs) => Some(attrs),
        Err(russh_sftp::client::error::Error::Status(status))
            if status.status_code == russh_sftp::protocol::StatusCode::NoSuchFile =>
        {
            None
        }
        Err(error) => {
            let _ = sftp.close().await;
            return Err(map_sftp_error(error));
        }
    };
    let Some(target_attrs) = existing else {
        let _ = sftp.close().await;
        return Ok(Some(item.target.clone()));
    };

    let policy = if matches!(effective_policy, TransferConflictPolicy::Ask) {
        let _ = sftp.close().await;
        let decision = prompt_conflict_decision(
            sink,
            task,
            ConflictPromptMetadata {
                source_path: &item.source,
                target_path: &item.target,
                source_size: Some(item.size),
                target_size: target_attrs.size,
                source_modified_at: format_unix_mtime(item.modified_at),
                target_modified_at: format_unix_mtime(target_attrs.mtime),
            },
            effective_policy,
            signal,
        )
        .await?;
        let sftp_reopened = open_transfer_sftp(handle).await?;
        let result = apply_remote_conflict_policy(&sftp_reopened, &item.target, decision).await;
        let _ = sftp_reopened.close().await;
        return result;
    } else {
        *effective_policy
    };

    let result = apply_remote_conflict_policy(&sftp, &item.target, policy).await;
    let _ = sftp.close().await;
    result
}

async fn apply_remote_conflict_policy(
    sftp: &SftpSession,
    target: &str,
    policy: TransferConflictPolicy,
) -> Result<Option<String>, AppError> {
    if matches!(policy, TransferConflictPolicy::Overwrite) {
        Ok(Some(target.to_owned()))
    } else if matches!(policy, TransferConflictPolicy::Skip) {
        Ok(None)
    } else if matches!(policy, TransferConflictPolicy::Rename) {
        let mut selected = None;
        for index in 1..=999 {
            let candidate = conflict_name(target, index);
            if !sftp
                .try_exists(candidate.clone())
                .await
                .map_err(map_sftp_error)?
            {
                selected = Some(candidate);
                break;
            }
        }
        Ok(Some(selected.ok_or_else(|| {
            AppError::sftp("TRANSFER-CONFLICT", "无法生成无冲突名称", target)
        })?))
    } else {
        Err(AppError::sftp(
            "TRANSFER-CONFLICT",
            "目标已存在，请选择覆盖、跳过或自动重命名",
            target,
        ))
    }
}

async fn resolve_local_conflict(
    sink: &TransferSink,
    _handle: &client::Handle<VerifiedHandler>,
    task: &mut TransferTask,
    item: &TransferItem,
    effective_policy: &mut TransferConflictPolicy,
    signal: &mut watch::Receiver<TransferSignal>,
) -> Result<Option<String>, AppError> {
    let exists = tokio::fs::try_exists(&item.target).await.map_err(|error| {
        AppError::sftp("LOCAL-WRITE-FAILED", "无法检查本地目标", error.to_string())
    })?;
    if !exists {
        return Ok(Some(item.target.clone()));
    }
    let policy = if matches!(effective_policy, TransferConflictPolicy::Ask) {
        let target_meta = tokio::fs::metadata(&item.target).await.ok();
        let target_size = target_meta.as_ref().map(|m| m.len());
        let target_mtime = target_meta
            .as_ref()
            .and_then(modified_timestamp)
            .and_then(|ts| format_unix_mtime(Some(ts)));
        prompt_conflict_decision(
            sink,
            task,
            ConflictPromptMetadata {
                source_path: &item.source,
                target_path: &item.target,
                source_size: Some(item.size),
                target_size,
                source_modified_at: format_unix_mtime(item.modified_at),
                target_modified_at: target_mtime,
            },
            effective_policy,
            signal,
        )
        .await?
    } else {
        *effective_policy
    };
    resolve_local_conflict_policy(&item.target, policy).await
}

async fn resolve_local_conflict_policy(
    target: &str,
    policy: TransferConflictPolicy,
) -> Result<Option<String>, AppError> {
    if !tokio::fs::try_exists(target).await.map_err(|error| {
        AppError::sftp("LOCAL-WRITE-FAILED", "无法检查本地目标", error.to_string())
    })? || matches!(policy, TransferConflictPolicy::Overwrite)
    {
        return Ok(Some(target.to_owned()));
    }
    if matches!(policy, TransferConflictPolicy::Skip) {
        return Ok(None);
    }
    if matches!(policy, TransferConflictPolicy::Rename) {
        for index in 1..=999 {
            let candidate = conflict_name(target, index);
            if !tokio::fs::try_exists(&candidate).await.map_err(|error| {
                AppError::sftp("LOCAL-WRITE-FAILED", "无法检查本地目标", error.to_string())
            })? {
                return Ok(Some(candidate));
            }
        }
    }
    Err(AppError::sftp(
        "TRANSFER-CONFLICT",
        "目标已存在，请选择覆盖、跳过或自动重命名",
        target,
    ))
}

fn conflict_name(path: &str, index: usize) -> String {
    let path = std::path::Path::new(path);
    let stem = path
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or("file");
    let extension = path.extension().and_then(|value| value.to_str());
    let name = match extension {
        Some(extension) => format!("{stem} ({index}).{extension}"),
        None => format!("{stem} ({index})"),
    };
    path.with_file_name(name)
        .display()
        .to_string()
        .replace('\\', "/")
}

async fn open_transfer_sftp(
    handle: &client::Handle<VerifiedHandler>,
) -> Result<SftpSession, AppError> {
    let channel = handle
        .channel_open_session()
        .await
        .map_err(map_sftp_ssh_error)?;
    channel
        .request_subsystem(true, "sftp")
        .await
        .map_err(map_sftp_ssh_error)?;
    let session = SftpSession::new(channel.into_stream())
        .await
        .map_err(map_sftp_error)?;
    session.set_timeout(1);
    Ok(session)
}

fn cancelled_error() -> AppError {
    AppError::sftp("TRANSFER-CANCELLED", "传输已取消", "cancelled by user")
}

fn temporary_remote_path(target: &str, task_id: &str) -> String {
    format!("{target}.terminalt-{task_id}.part")
}

fn backup_remote_path(target: &str, task_id: &str) -> String {
    format!("{target}.terminalt-{task_id}.backup")
}

fn temporary_local_path(target: &std::path::Path, task_id: &str) -> std::path::PathBuf {
    let name = target
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("download");
    target.with_file_name(format!(".{name}.terminalt-{task_id}.part"))
}

fn backup_local_path(target: &std::path::Path, task_id: &str) -> std::path::PathBuf {
    let name = target
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("download");
    target.with_file_name(format!(".{name}.terminalt-{task_id}.backup"))
}

fn update_transfer_progress(sink: &TransferSink, task: &mut TransferTask, started: Instant) {
    let elapsed = started.elapsed().as_secs_f64();
    task.bytes_per_second = if elapsed > 0.0 {
        (task.transferred_bytes as f64 / elapsed) as u64
    } else {
        0
    };
    sink.emit_task(task.clone());
}

fn chunk_size_for_limit(limit_kbps: u64) -> usize {
    if limit_kbps == 0 {
        128 * 1024
    } else {
        ((limit_kbps * 1024) / 4).clamp(4096, 128 * 1024) as usize
    }
}

async fn throttle_chunk(
    bytes: usize,
    chunk_started: Instant,
    limit_kbps: u64,
    signal: &mut watch::Receiver<TransferSignal>,
) -> Option<TransferSignal> {
    if limit_kbps == 0 || bytes == 0 {
        return None;
    }
    let bytes_per_sec = (limit_kbps as f64) * 1024.0;
    let target = Duration::from_secs_f64((bytes as f64) / bytes_per_sec);
    let elapsed = chunk_started.elapsed();
    if target <= elapsed {
        return None;
    }
    let delay = target - elapsed;
    tokio::select! {
        _ = tokio::time::sleep(delay) => None,
        changed = signal.changed() => {
            if changed.is_err() {
                Some(TransferSignal::Cancelled)
            } else {
                Some(*signal.borrow())
            }
        }
    }
}

#[derive(Clone, Copy)]
struct ResumeCheckpoint {
    offset: u64,
    source_size: u64,
    source_mtime: Option<u32>,
}

enum SegmentOutcome {
    Eof,
    Paused(u64),
}

#[allow(clippy::too_many_arguments)]
async fn upload_file_resumable(
    sink: &TransferSink,
    handle: &client::Handle<VerifiedHandler>,
    task: &mut TransferTask,
    expected_mtime: Option<u32>,
    signal: &mut watch::Receiver<TransferSignal>,
    limit_atomic: &Arc<AtomicU64>,
    initial_permit: TransferPermit,
    started: Instant,
) -> (Result<(), AppError>, Option<TransferPermit>) {
    let temporary = temporary_remote_path(&task.target, &task.id);
    let mut permit = Some(initial_permit);
    let mut checkpoint: Option<ResumeCheckpoint> = None;

    loop {
        if permit.is_none() {
            match acquire_permit_or_pause(sink, task, signal, true).await {
                Ok(acquired) => permit = Some(acquired),
                Err(error) => {
                    if checkpoint.is_some() {
                        if let Ok(cleanup_sftp) = open_transfer_sftp(handle).await {
                            let _ = cleanup_sftp.remove_file(temporary).await;
                            let _ = cleanup_sftp.close().await;
                        }
                    }
                    return (Err(error), None);
                }
            }
        }

        let mut local = match tokio::fs::File::open(&task.source).await {
            Ok(file) => file,
            Err(error) => {
                return (
                    Err(AppError::sftp(
                        "LOCAL-READ-FAILED",
                        "无法读取本地文件",
                        error.to_string(),
                    )),
                    permit,
                );
            }
        };
        let local_meta = match local.metadata().await {
            Ok(meta) => meta,
            Err(error) => {
                return (
                    Err(AppError::sftp(
                        "LOCAL-READ-FAILED",
                        "无法读取本地文件信息",
                        error.to_string(),
                    )),
                    permit,
                );
            }
        };
        let source_size = local_meta.len();
        let source_mtime = modified_timestamp(&local_meta).or(expected_mtime);

        let sftp = match open_transfer_sftp(handle).await {
            Ok(sftp) => sftp,
            Err(error) => return (Err(error), permit),
        };

        let mut file_offset = 0_u64;
        let mut remote = if let Some(cp) = checkpoint.take() {
            let remote_part_ok = sftp
                .metadata(temporary.clone())
                .await
                .ok()
                .and_then(|meta| meta.size)
                == Some(cp.offset);
            if remote_part_ok && cp.source_size == source_size && cp.source_mtime == source_mtime {
                if let Err(error) = local.seek(SeekFrom::Start(cp.offset)).await {
                    let _ = sftp.close().await;
                    return (
                        Err(AppError::sftp(
                            "LOCAL-READ-FAILED",
                            "断点续传定位本地文件失败",
                            error.to_string(),
                        )),
                        permit,
                    );
                }
                match sftp
                    .open_with_flags(temporary.clone(), OpenFlags::WRITE)
                    .await
                {
                    Ok(mut file) => {
                        if let Err(error) = file.seek(SeekFrom::Start(cp.offset)).await {
                            let _ = sftp.close().await;
                            return (
                                Err(AppError::sftp(
                                    "SFTP-WRITE-FAILED",
                                    "断点续传定位远端临时文件失败",
                                    error.to_string(),
                                )),
                                permit,
                            );
                        }
                        file_offset = cp.offset;
                        file
                    }
                    Err(error) => {
                        let _ = sftp.close().await;
                        return (Err(map_sftp_error(error)), permit);
                    }
                }
            } else {
                task.transferred_bytes = task.transferred_bytes.saturating_sub(cp.offset);
                match sftp.create(temporary.clone()).await {
                    Ok(file) => file,
                    Err(error) => {
                        let _ = sftp.close().await;
                        return (Err(map_sftp_error(error)), permit);
                    }
                }
            }
        } else {
            match sftp.create(temporary.clone()).await {
                Ok(file) => file,
                Err(error) => {
                    let _ = sftp.close().await;
                    return (Err(map_sftp_error(error)), permit);
                }
            }
        };

        let mut buffer = vec![0_u8; 128 * 1024];
        let mut last_progress = Instant::now();
        let segment_result: Result<SegmentOutcome, AppError> = async {
            loop {
                match *signal.borrow() {
                    TransferSignal::Paused => return Ok(SegmentOutcome::Paused(file_offset)),
                    TransferSignal::Cancelled => return Err(cancelled_error()),
                    TransferSignal::Running => {}
                }
                let limit_kbps = limit_atomic.load(Ordering::Relaxed);
                task.bandwidth_limit_kbps = limit_kbps;
                let chunk_len = chunk_size_for_limit(limit_kbps);
                let chunk_started = Instant::now();
                let read = tokio::select! {
                    value = local.read(&mut buffer[..chunk_len]) => value.map_err(|error| AppError::sftp("LOCAL-READ-FAILED", "读取本地文件失败", error.to_string()))?,
                    changed = signal.changed() => {
                        if changed.is_err() || *signal.borrow() == TransferSignal::Cancelled {
                            return Err(cancelled_error());
                        }
                        if *signal.borrow() == TransferSignal::Paused {
                            return Ok(SegmentOutcome::Paused(file_offset));
                        }
                        continue;
                    }
                };
                if read == 0 {
                    return Ok(SegmentOutcome::Eof);
                }
                tokio::select! {
                    value = remote.write_all(&buffer[..read]) => value.map_err(|error| AppError::sftp("SFTP-WRITE-FAILED", "写入远端文件失败", error.to_string()))?,
                    changed = signal.changed() => {
                        if changed.is_err() || *signal.borrow() == TransferSignal::Cancelled {
                            return Err(cancelled_error());
                        }
                        if *signal.borrow() == TransferSignal::Paused {
                            return Ok(SegmentOutcome::Paused(file_offset));
                        }
                        continue;
                    }
                }
                file_offset += read as u64;
                task.transferred_bytes += read as u64;
                if last_progress.elapsed() >= Duration::from_millis(100) {
                    update_transfer_progress(sink, task, started);
                    last_progress = Instant::now();
                }
                if let Some(sig) = throttle_chunk(read, chunk_started, limit_kbps, signal).await {
                    match sig {
                        TransferSignal::Paused => return Ok(SegmentOutcome::Paused(file_offset)),
                        TransferSignal::Cancelled => return Err(cancelled_error()),
                        TransferSignal::Running => {}
                    }
                }
            }
        }
        .await;

        let _ = remote.shutdown().await;
        drop(remote);
        drop(local);

        match segment_result {
            Ok(SegmentOutcome::Eof) => {
                let replace_outcome =
                    replace_remote_file(&sftp, &temporary, &task.target, &task.id, true).await;
                if let Err(error) = replace_outcome {
                    let _ = sftp.remove_file(temporary).await;
                    let _ = sftp.close().await;
                    return (Err(error), permit);
                }
                let _ = sftp.close().await;
                return (Ok(()), permit);
            }
            Ok(SegmentOutcome::Paused(offset)) => {
                let _ = sftp.close().await;
                permit.take();
                checkpoint = Some(ResumeCheckpoint {
                    offset,
                    source_size,
                    source_mtime,
                });
                continue;
            }
            Err(error) => {
                if let Err(cleanup) = sftp.remove_file(temporary).await {
                    log::warn!("remote transfer cleanup failed: {cleanup}");
                }
                let _ = sftp.close().await;
                return (Err(error), permit);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn download_file_resumable(
    sink: &TransferSink,
    handle: &client::Handle<VerifiedHandler>,
    task: &mut TransferTask,
    expected_mtime: Option<u32>,
    signal: &mut watch::Receiver<TransferSignal>,
    limit_atomic: &Arc<AtomicU64>,
    initial_permit: TransferPermit,
    started: Instant,
) -> (Result<(), AppError>, Option<TransferPermit>) {
    let target = std::path::PathBuf::from(&task.target);
    let temporary = temporary_local_path(&target, &task.id);
    let mut permit = Some(initial_permit);
    let mut checkpoint: Option<ResumeCheckpoint> = None;

    loop {
        if permit.is_none() {
            match acquire_permit_or_pause(sink, task, signal, true).await {
                Ok(acquired) => permit = Some(acquired),
                Err(error) => {
                    if checkpoint.is_some() {
                        let _ = tokio::fs::remove_file(&temporary).await;
                    }
                    return (Err(error), None);
                }
            }
        }

        let sftp = match open_transfer_sftp(handle).await {
            Ok(sftp) => sftp,
            Err(error) => return (Err(error), permit),
        };
        let remote_meta = match sftp.metadata(task.source.clone()).await {
            Ok(meta) => meta,
            Err(error) => {
                let _ = sftp.close().await;
                return (Err(map_sftp_error(error)), permit);
            }
        };
        let source_size = remote_meta.size.unwrap_or(0);
        let source_mtime = remote_meta.mtime.or(expected_mtime);

        let mut remote = match sftp.open(task.source.clone()).await {
            Ok(file) => file,
            Err(error) => {
                let _ = sftp.close().await;
                return (Err(map_sftp_error(error)), permit);
            }
        };

        let mut file_offset = 0_u64;
        let mut local = if let Some(cp) = checkpoint.take() {
            let local_part_ok = tokio::fs::metadata(&temporary)
                .await
                .ok()
                .map(|meta| meta.len())
                == Some(cp.offset);
            if local_part_ok && cp.source_size == source_size && cp.source_mtime == source_mtime {
                if let Err(error) = remote.seek(SeekFrom::Start(cp.offset)).await {
                    let _ = sftp.close().await;
                    return (
                        Err(AppError::sftp(
                            "SFTP-READ-FAILED",
                            "断点续传定位远端文件失败",
                            error.to_string(),
                        )),
                        permit,
                    );
                }
                match tokio::fs::OpenOptions::new()
                    .write(true)
                    .open(&temporary)
                    .await
                {
                    Ok(mut file) => {
                        if let Err(error) = file.seek(SeekFrom::Start(cp.offset)).await {
                            let _ = sftp.close().await;
                            return (
                                Err(AppError::sftp(
                                    "LOCAL-WRITE-FAILED",
                                    "断点续传定位本地临时文件失败",
                                    error.to_string(),
                                )),
                                permit,
                            );
                        }
                        file_offset = cp.offset;
                        file
                    }
                    Err(error) => {
                        let _ = sftp.close().await;
                        return (
                            Err(AppError::sftp(
                                "LOCAL-WRITE-FAILED",
                                "无法打开本地断点临时文件",
                                error.to_string(),
                            )),
                            permit,
                        );
                    }
                }
            } else {
                task.transferred_bytes = task.transferred_bytes.saturating_sub(cp.offset);
                match tokio::fs::File::create(&temporary).await {
                    Ok(file) => file,
                    Err(error) => {
                        let _ = sftp.close().await;
                        return (
                            Err(AppError::sftp(
                                "LOCAL-WRITE-FAILED",
                                "无法创建本地临时文件",
                                error.to_string(),
                            )),
                            permit,
                        );
                    }
                }
            }
        } else {
            match tokio::fs::File::create(&temporary).await {
                Ok(file) => file,
                Err(error) => {
                    let _ = sftp.close().await;
                    return (
                        Err(AppError::sftp(
                            "LOCAL-WRITE-FAILED",
                            "无法创建本地临时文件",
                            error.to_string(),
                        )),
                        permit,
                    );
                }
            }
        };

        let mut buffer = vec![0_u8; 128 * 1024];
        let mut last_progress = Instant::now();
        let segment_result: Result<SegmentOutcome, AppError> = async {
            loop {
                match *signal.borrow() {
                    TransferSignal::Paused => return Ok(SegmentOutcome::Paused(file_offset)),
                    TransferSignal::Cancelled => return Err(cancelled_error()),
                    TransferSignal::Running => {}
                }
                let limit_kbps = limit_atomic.load(Ordering::Relaxed);
                task.bandwidth_limit_kbps = limit_kbps;
                let chunk_len = chunk_size_for_limit(limit_kbps);
                let chunk_started = Instant::now();
                let read = tokio::select! {
                    value = remote.read(&mut buffer[..chunk_len]) => value.map_err(|error| AppError::sftp("SFTP-READ-FAILED", "读取远端文件失败", error.to_string()))?,
                    changed = signal.changed() => {
                        if changed.is_err() || *signal.borrow() == TransferSignal::Cancelled {
                            return Err(cancelled_error());
                        }
                        if *signal.borrow() == TransferSignal::Paused {
                            return Ok(SegmentOutcome::Paused(file_offset));
                        }
                        continue;
                    }
                };
                if read == 0 {
                    return Ok(SegmentOutcome::Eof);
                }
                tokio::select! {
                    value = local.write_all(&buffer[..read]) => value.map_err(|error| AppError::sftp("LOCAL-WRITE-FAILED", "写入本地文件失败", error.to_string()))?,
                    changed = signal.changed() => {
                        if changed.is_err() || *signal.borrow() == TransferSignal::Cancelled {
                            return Err(cancelled_error());
                        }
                        if *signal.borrow() == TransferSignal::Paused {
                            return Ok(SegmentOutcome::Paused(file_offset));
                        }
                        continue;
                    }
                }
                file_offset += read as u64;
                task.transferred_bytes += read as u64;
                if last_progress.elapsed() >= Duration::from_millis(100) {
                    update_transfer_progress(sink, task, started);
                    last_progress = Instant::now();
                }
                if let Some(sig) = throttle_chunk(read, chunk_started, limit_kbps, signal).await {
                    match sig {
                        TransferSignal::Paused => return Ok(SegmentOutcome::Paused(file_offset)),
                        TransferSignal::Cancelled => return Err(cancelled_error()),
                        TransferSignal::Running => {}
                    }
                }
            }
        }
        .await;

        let _ = local.shutdown().await;
        drop(local);
        drop(remote);
        let _ = sftp.close().await;

        match segment_result {
            Ok(SegmentOutcome::Eof) => {
                if let Err(error) = replace_local_file(&temporary, &target, &task.id, true).await {
                    let _ = tokio::fs::remove_file(&temporary).await;
                    return (Err(error), permit);
                }
                return (Ok(()), permit);
            }
            Ok(SegmentOutcome::Paused(offset)) => {
                permit.take();
                checkpoint = Some(ResumeCheckpoint {
                    offset,
                    source_size,
                    source_mtime,
                });
                continue;
            }
            Err(error) => {
                if let Err(cleanup) = tokio::fs::remove_file(&temporary).await {
                    log::warn!("local transfer cleanup failed: {cleanup}");
                }
                return (Err(error), permit);
            }
        }
    }
}

async fn replace_remote_file(
    sftp: &SftpSession,
    temporary: &str,
    target: &str,
    task_id: &str,
    overwrite: bool,
) -> Result<(), AppError> {
    let exists = sftp
        .try_exists(target.to_owned())
        .await
        .map_err(map_sftp_error)?;
    if exists && !overwrite {
        return Err(AppError::sftp(
            "TRANSFER-TARGET-EXISTS",
            "远端已存在同名文件，请确认覆盖",
            target,
        ));
    }
    let backup = backup_remote_path(target, task_id);
    if exists {
        sftp.rename(target.to_owned(), backup.clone())
            .await
            .map_err(map_sftp_error)?;
    }
    if let Err(error) = sftp.rename(temporary.to_owned(), target.to_owned()).await {
        if exists {
            let _ = sftp.rename(backup, target.to_owned()).await;
        }
        return Err(AppError::sftp(
            "TRANSFER-ATOMIC-REPLACE-FAILED",
            "无法原子替换远端目标文件",
            error.to_string(),
        ));
    }
    if exists {
        sftp.remove_file(backup).await.map_err(|error| {
            AppError::sftp(
                "TRANSFER-TEMP-CLEANUP-FAILED",
                "无法清理远端备份文件",
                error.to_string(),
            )
        })?;
    }
    Ok(())
}

async fn replace_local_file(
    temporary: &std::path::Path,
    target: &std::path::Path,
    task_id: &str,
    overwrite: bool,
) -> Result<(), AppError> {
    let exists = tokio::fs::try_exists(target).await.map_err(|error| {
        AppError::sftp("LOCAL-WRITE-FAILED", "无法检查本地目标", error.to_string())
    })?;
    if exists && !overwrite {
        return Err(AppError::sftp(
            "TRANSFER-TARGET-EXISTS",
            "本地已存在同名文件，请确认覆盖",
            target.display().to_string(),
        ));
    }
    let backup = backup_local_path(target, task_id);
    if exists {
        tokio::fs::rename(target, &backup).await.map_err(|error| {
            AppError::sftp(
                "LOCAL-WRITE-FAILED",
                "无法备份本地目标文件",
                error.to_string(),
            )
        })?;
    }
    if let Err(error) = tokio::fs::rename(temporary, target).await {
        if exists {
            let _ = tokio::fs::rename(&backup, target).await;
        }
        return Err(AppError::sftp(
            "TRANSFER-ATOMIC-REPLACE-FAILED",
            "无法原子替换本地目标文件",
            error.to_string(),
        ));
    }
    if exists {
        tokio::fs::remove_file(backup).await.map_err(|error| {
            AppError::sftp(
                "TRANSFER-TEMP-CLEANUP-FAILED",
                "无法清理本地备份文件",
                error.to_string(),
            )
        })?;
    }
    Ok(())
}

fn parent_remote_path(path: &str) -> Option<String> {
    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() {
        return None;
    }
    let index = trimmed.rfind('/')?;
    Some(if index == 0 { "/" } else { &trimmed[..index] }.to_owned())
}

fn map_sftp_ssh_error(error: russh::Error) -> AppError {
    AppError::sftp(
        "SFTP-CHANNEL-FAILED",
        "无法打开 SFTP 文件通道",
        error.to_string(),
    )
}

fn map_sftp_error(error: russh_sftp::client::error::Error) -> AppError {
    AppError::sftp("SFTP-BROWSE-FAILED", "无法读取远端目录", error.to_string())
}

#[cfg(test)]
mod operations_productivity_tests {
    use super::validate_remote_text_path;
    use crate::metrics::{parse_metrics_with_state, MetricsSessionState};

    #[test]
    fn parses_partial_linux_metrics_without_failing_the_session() {
        let mut state = MetricsSessionState::default();
        let value = parse_metrics_with_state(
            "session".into(),
            "uptime=123.5\nload=0.10 0.20 0.30 1/2\nmemory=1000,400\n",
            std::time::Instant::now(),
            &mut state,
        )
        .unwrap();
        assert_eq!(value.uptime_seconds, Some(123));
        assert_eq!(value.load, Some([0.1, 0.2, 0.3]));
        assert_eq!(value.memory.unwrap().used, 600);
    }
    #[test]
    fn remote_editor_requires_bounded_absolute_paths() {
        assert!(validate_remote_text_path("/etc/hosts").is_ok());
        assert!(validate_remote_text_path("relative").is_err());
        assert!(validate_remote_text_path("/bad\0path").is_err());
    }
}

#[cfg(test)]
mod sftp_tests {
    use super::{
        backup_local_path, conflict_name, join_remote_path, new_transfer_task, parent_remote_path,
        replace_local_file, resolve_local_conflict_policy, scan_local_sources,
        set_local_modified_time, temporary_local_path, TransferSignal,
    };
    use crate::models::{TransferConflictPolicy, TransferDirection};

    #[test]
    fn derives_remote_parent_paths_without_escaping_root() {
        assert_eq!(parent_remote_path("/"), None);
        assert_eq!(parent_remote_path("/home"), Some("/".to_owned()));
        assert_eq!(parent_remote_path("/home/user/"), Some("/home".to_owned()));
        assert_eq!(parent_remote_path("relative"), None);
    }

    #[test]
    fn joins_remote_paths_with_one_separator() {
        assert_eq!(join_remote_path("/", "日志"), "/日志");
        assert_eq!(join_remote_path("/home/user/", "a b"), "/home/user/a b");
    }

    #[test]
    fn local_transfer_artifacts_stay_next_to_target() {
        let target = std::path::Path::new("C:\\downloads\\report.txt");
        assert_eq!(
            temporary_local_path(target, "task").file_name().unwrap(),
            ".report.txt.terminalt-task.part"
        );
        assert_eq!(
            backup_local_path(target, "task").file_name().unwrap(),
            ".report.txt.terminalt-task.backup"
        );
    }

    #[test]
    fn conflict_names_preserve_extensions_and_remote_separators() {
        assert_eq!(conflict_name("/tmp/report.txt", 2), "/tmp/report (2).txt");
        assert_eq!(conflict_name("/tmp/archive", 1), "/tmp/archive (1)");
    }

    #[tokio::test]
    async fn local_recursive_scan_handles_large_unicode_tree() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("部署 目录");
        std::fs::create_dir_all(&root).unwrap();
        for directory_index in 0..100 {
            let child = root.join(format!("目录-{directory_index:03}"));
            std::fs::create_dir_all(&child).unwrap();
            for file_index in 0..10 {
                let name = if directory_index == 0 && file_index == 0 {
                    ".隐藏文件".to_owned()
                } else {
                    format!("文件-{file_index:02}.txt")
                };
                std::fs::write(child.join(name), [file_index as u8]).unwrap();
            }
        }
        let mut nested = root.join("十层");
        for depth in 0..10 {
            nested = nested.join(format!("d{depth}"));
            std::fs::create_dir_all(&nested).unwrap();
        }
        std::fs::write(nested.join("zero"), []).unwrap();
        let task = new_transfer_task(
            "session",
            TransferDirection::Upload,
            vec![root.display().to_string()],
            "/deploy".to_owned(),
            TransferConflictPolicy::Rename,
            0,
        );
        let (_tx, signal) = tokio::sync::watch::channel(TransferSignal::Running);
        let plan = scan_local_sources(&task, &signal).await.unwrap();
        assert_eq!(plan.files, 1001);
        assert_eq!(plan.directories, 112);
        assert!(plan
            .items
            .iter()
            .any(|item| item.target.contains("隐藏文件")));
        assert!(plan.items.iter().any(|item| item.target.ends_with("/zero")));
    }

    #[tokio::test]
    async fn failed_local_atomic_replace_restores_existing_target() {
        let directory = tempfile::tempdir().unwrap();
        let target = directory.path().join("report.txt");
        std::fs::write(&target, b"original").unwrap();
        let missing = directory.path().join("missing.part");
        assert!(replace_local_file(&missing, &target, "task", true)
            .await
            .is_err());
        assert_eq!(std::fs::read(target).unwrap(), b"original");
    }

    #[tokio::test]
    async fn local_conflict_policies_are_deterministic() {
        let directory = tempfile::tempdir().unwrap();
        let target = directory.path().join("report.txt");
        std::fs::write(&target, b"existing").unwrap();
        let target = target.display().to_string();
        assert!(
            resolve_local_conflict_policy(&target, TransferConflictPolicy::Ask)
                .await
                .is_err()
        );
        assert_eq!(
            resolve_local_conflict_policy(&target, TransferConflictPolicy::Skip)
                .await
                .unwrap(),
            None
        );
        assert_eq!(
            resolve_local_conflict_policy(&target, TransferConflictPolicy::Overwrite)
                .await
                .unwrap(),
            Some(target.clone())
        );
        assert!(
            resolve_local_conflict_policy(&target, TransferConflictPolicy::Rename)
                .await
                .unwrap()
                .unwrap()
                .ends_with("report (1).txt")
        );
    }

    #[tokio::test]
    async fn downloaded_file_modified_time_is_restored() {
        let directory = tempfile::tempdir().unwrap();
        let target = directory.path().join("time.txt");
        std::fs::write(&target, b"content").unwrap();
        let timestamp = 1_700_000_000_u32;
        set_local_modified_time(target.display().to_string(), Some(timestamp))
            .await
            .unwrap();
        let actual = std::fs::metadata(target)
            .unwrap()
            .modified()
            .unwrap()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        assert_eq!(actual, u64::from(timestamp));
    }

    #[tokio::test]
    async fn local_scan_rejects_excessive_depth() {
        let directory = tempfile::tempdir().unwrap();
        let mut root = directory.path().join("root");
        std::fs::create_dir_all(&root).unwrap();
        let source = root.display().to_string();
        for _ in 0..65 {
            root = root.join("d");
            std::fs::create_dir_all(&root).unwrap();
        }
        let task = new_transfer_task(
            "session",
            TransferDirection::Upload,
            vec![source],
            "/deploy".to_owned(),
            TransferConflictPolicy::Ask,
            0,
        );
        let (_tx, signal) = tokio::sync::watch::channel(TransferSignal::Running);
        let error = match scan_local_sources(&task, &signal).await {
            Ok(_) => panic!("deep tree should be rejected"),
            Err(error) => error,
        };
        assert_eq!(error.code, "SFTP-RECURSIVE-LIMIT");
    }

    #[tokio::test]
    async fn transfer_scheduler_limits_concurrency_and_preserves_wait_order() {
        let slots = std::sync::Arc::new(tokio::sync::Semaphore::new(3));
        let mut active = Vec::new();
        for _ in 0..3 {
            active.push(slots.clone().acquire_owned().await.unwrap());
        }
        let (sender, mut receiver) = tokio::sync::mpsc::channel(2);
        for index in 0..2 {
            let slots = slots.clone();
            let sender = sender.clone();
            tokio::spawn(async move {
                let _permit = slots.acquire_owned().await.unwrap();
                sender.send(index).await.unwrap();
            });
        }
        assert!(receiver.try_recv().is_err());
        drop(active.pop());
        assert_eq!(receiver.recv().await, Some(0));
        drop(active.pop());
        assert_eq!(receiver.recv().await, Some(1));
    }
}

fn emit_terminal_output(app: &AppHandle, session_id: &str, data: Vec<u8>) -> Result<(), AppError> {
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

fn client_config(
    keepalive_interval: Option<Duration>,
    compression_enabled: bool,
    algorithm_policy: SshAlgorithmPolicy,
) -> client::Config {
    let compression = if compression_enabled {
        Cow::Borrowed(
            &[
                compression::ZLIB_LEGACY,
                compression::ZLIB,
                compression::NONE,
            ][..],
        )
    } else {
        Cow::Borrowed(&[compression::NONE][..])
    };

    let preferred = match algorithm_policy {
        SshAlgorithmPolicy::Strict => Preferred {
            compression,
            ..Preferred::DEFAULT
        },
        SshAlgorithmPolicy::Compatible => {
            let mut kex_list = Preferred::DEFAULT.kex.to_vec();
            for extra in [
                kex::ECDH_SHA2_NISTP256,
                kex::ECDH_SHA2_NISTP384,
                kex::ECDH_SHA2_NISTP521,
                kex::DH_G14_SHA1,
                kex::DH_GEX_SHA1,
            ] {
                if !kex_list.contains(&extra) {
                    kex_list.push(extra);
                }
            }

            let mut cipher_list = Preferred::DEFAULT.cipher.to_vec();
            for extra in [
                cipher::AES_128_GCM,
                cipher::AES_256_CBC,
                cipher::AES_192_CBC,
                cipher::AES_128_CBC,
            ] {
                if !cipher_list.contains(&extra) {
                    cipher_list.push(extra);
                }
            }

            let mut mac_list = Preferred::DEFAULT.mac.to_vec();
            for extra in [mac::HMAC_SHA1_ETM, mac::HMAC_SHA1] {
                if !mac_list.contains(&extra) {
                    mac_list.push(extra);
                }
            }

            Preferred {
                kex: Cow::Owned(kex_list),
                key: Preferred::DEFAULT.key,
                cipher: Cow::Owned(cipher_list),
                mac: Cow::Owned(mac_list),
                compression,
            }
        }
    };

    client::Config {
        nodelay: true,
        keepalive_interval,
        keepalive_max: 3,
        preferred,
        ..Default::default()
    }
}

fn connection_timeout() -> AppError {
    AppError::ssh(
        "CONNECTION-TIMEOUT",
        "连接超时，请检查主机、端口和防火墙",
        "SSH setup exceeded the configured timeout",
        true,
    )
}

fn map_connect_error(error: russh::Error) -> AppError {
    if let russh::Error::IO(io_error) = &error {
        return match io_error.kind() {
            std::io::ErrorKind::NotFound => AppError::ssh(
                "DNS-RESOLUTION-FAILED",
                "无法解析主机名，请检查地址或网络设置",
                io_error.to_string(),
                true,
            ),
            std::io::ErrorKind::ConnectionRefused => AppError::ssh(
                "CONNECTION-REFUSED",
                "目标主机拒绝连接，请确认 SSH 服务和端口",
                io_error.to_string(),
                true,
            ),
            std::io::ErrorKind::TimedOut => connection_timeout(),
            _ => AppError::ssh(
                "NETWORK-ERROR",
                "无法连接服务器，请检查网络设置",
                io_error.to_string(),
                true,
            ),
        };
    }
    map_russh_error(error)
}

fn map_russh_error(error: russh::Error) -> AppError {
    let details = error.to_string();
    match error {
        russh::Error::NoCommonAlgo { .. } => AppError::ssh(
            "SSH-NO-COMMON-ALGORITHM",
            "无法与服务器协商安全算法",
            details,
            false,
        ),
        russh::Error::UnknownKey | russh::Error::KeyChanged { .. } => AppError::ssh(
            "HOST-KEY-REJECTED",
            "服务器身份校验失败，连接已阻止",
            details,
            false,
        ),
        russh::Error::ConnectionTimeout | russh::Error::InactivityTimeout => connection_timeout(),
        russh::Error::HUP | russh::Error::Disconnect => {
            AppError::ssh("REMOTE-CLOSED", "服务器已关闭当前连接", details, true)
        }
        _ => AppError::ssh(
            "SSH-PROTOCOL-ERROR",
            "SSH 握手或会话建立失败",
            details,
            true,
        ),
    }
}

fn map_private_key_error(error: russh::keys::Error) -> AppError {
    let details = error.to_string();
    match error {
        russh::keys::Error::IO(io_error) if io_error.kind() == std::io::ErrorKind::NotFound => {
            AppError::ssh(
                "PRIVATE-KEY-NOT-FOUND",
                "所选私钥文件不存在",
                io_error.to_string(),
                false,
            )
        }
        russh::keys::Error::IO(io_error)
            if io_error.kind() == std::io::ErrorKind::PermissionDenied =>
        {
            AppError::ssh(
                "PRIVATE-KEY-PERMISSION-DENIED",
                "没有权限读取所选私钥",
                io_error.to_string(),
                false,
            )
        }
        russh::keys::Error::KeyIsEncrypted => AppError::ssh(
            "PRIVATE-KEY-PASSPHRASE-REQUIRED",
            "该私钥需要口令",
            details,
            true,
        ),
        _ if details.to_ascii_lowercase().contains("decrypt")
            || details.to_ascii_lowercase().contains("password") =>
        {
            AppError::ssh(
                "PRIVATE-KEY-PASSPHRASE-INVALID",
                "私钥口令不正确",
                details,
                true,
            )
        }
        _ => AppError::ssh(
            "PRIVATE-KEY-INVALID",
            "无法读取或解析所选私钥",
            details,
            false,
        ),
    }
}

#[cfg(test)]
mod tests {
    use std::{borrow::Cow, collections::HashMap, sync::Arc, time::Duration};

    use russh::{
        client::{self, KeyboardInteractiveAuthResponse},
        keys::{ssh_key, Algorithm, EcdsaCurve, HashAlg, PrivateKey},
        server::{self, Auth, Msg, Response, Server as _, Session},
        Channel, ChannelId,
    };
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::{TcpListener, TcpStream},
        sync::{oneshot, Mutex},
        task::JoinSet,
    };

    use sha2::{Digest, Sha256};

    use super::{
        change_remote_ownership, client_config, connect_authenticated,
        connect_authenticated_over_stream, connect_route_authenticated, create_remote_symlink,
        deploy_public_key_sftp, inspect_host_key, new_transfer_task, read_remote_text,
        run_transfer_with_sink, AgentForwardEndpoint, ProbeHandler, TerminalCodec, TransferSignal,
        TransferSink,
    };
    use crate::{
        connection_pool::{ConnectionPool, PooledConnection},
        known_hosts::KnownHostsStore,
        models::{
            default_term_type, AuthType, ConnectionRequest, HostKeyStatus, JumpHostRequest,
            SshAlgorithmPolicy, TerminalEncoding, TransferConflictAction, TransferConflictPolicy,
            TransferConflictResponse, TransferDirection, TransferStatus,
        },
        transfer_registry::{TransferConflictBroker, TransferLimiter},
    };

    type RemoteForwardCancellations = Arc<Mutex<HashMap<(String, u32), oneshot::Sender<()>>>>;

    #[derive(Clone)]
    struct TestServer {
        channels: Arc<Mutex<HashMap<ChannelId, Channel<Msg>>>>,
        startup_output: Arc<Vec<u8>>,
        remote_forwards: RemoteForwardCancellations,
        pty_terms: Arc<Mutex<Vec<String>>>,
        env_vars: Arc<Mutex<Vec<(String, String)>>>,
        agent_forward_requests: Arc<Mutex<usize>>,
        sftp_state: Option<Arc<Mutex<InMemorySftpState>>>,
    }

    impl Default for TestServer {
        fn default() -> Self {
            Self {
                channels: Arc::default(),
                startup_output: Arc::new(b"terminal-ready\r\n".to_vec()),
                remote_forwards: Arc::default(),
                pty_terms: Arc::default(),
                env_vars: Arc::default(),
                agent_forward_requests: Arc::default(),
                sftp_state: None,
            }
        }
    }

    #[derive(Default)]
    struct InMemorySftpState {
        dirs: HashMap<String, u32>,
        files: HashMap<String, (Vec<u8>, u32)>,
        symlinks: HashMap<String, String>,
        ownership: HashMap<String, (Option<u32>, Option<u32>)>,
        mtimes: HashMap<String, u32>,
        handles: HashMap<String, (String, bool, Vec<u8>)>,
        next_handle: u64,
    }

    #[derive(Clone)]
    struct InMemorySftpHandler {
        state: Arc<Mutex<InMemorySftpState>>,
    }

    impl russh_sftp::server::Handler for InMemorySftpHandler {
        type Error = russh_sftp::protocol::StatusCode;

        fn unimplemented(&self) -> Self::Error {
            russh_sftp::protocol::StatusCode::OpUnsupported
        }

        async fn realpath(
            &mut self,
            id: u32,
            path: String,
        ) -> Result<russh_sftp::protocol::Name, Self::Error> {
            let resolved = if path == "." {
                "/home/terminalt".to_owned()
            } else {
                path
            };
            Ok(russh_sftp::protocol::Name {
                id,
                files: vec![russh_sftp::protocol::File::new(
                    resolved,
                    russh_sftp::protocol::FileAttributes::default(),
                )],
            })
        }

        async fn stat(
            &mut self,
            id: u32,
            path: String,
        ) -> Result<russh_sftp::protocol::Attrs, Self::Error> {
            let state = self.state.lock().await;
            let (uid, gid) = state.ownership.get(&path).copied().unwrap_or((None, None));
            let mtime = state.mtimes.get(&path).copied();
            if let Some(perms) = state.dirs.get(&path) {
                return Ok(russh_sftp::protocol::Attrs {
                    id,
                    attrs: russh_sftp::protocol::FileAttributes {
                        permissions: Some(*perms | 0o040000),
                        uid,
                        gid,
                        mtime,
                        ..Default::default()
                    },
                });
            }
            if let Some((data, perms)) = state.files.get(&path) {
                return Ok(russh_sftp::protocol::Attrs {
                    id,
                    attrs: russh_sftp::protocol::FileAttributes {
                        size: Some(data.len() as u64),
                        permissions: Some(*perms | 0o100000),
                        uid,
                        gid,
                        mtime,
                        ..Default::default()
                    },
                });
            }
            if let Some(target) = state.symlinks.get(&path) {
                if let Some((data, perms)) = state.files.get(target) {
                    return Ok(russh_sftp::protocol::Attrs {
                        id,
                        attrs: russh_sftp::protocol::FileAttributes {
                            size: Some(data.len() as u64),
                            permissions: Some(*perms | 0o100000),
                            uid,
                            gid,
                            mtime,
                            ..Default::default()
                        },
                    });
                }
            }
            Err(russh_sftp::protocol::StatusCode::NoSuchFile)
        }

        async fn lstat(
            &mut self,
            id: u32,
            path: String,
        ) -> Result<russh_sftp::protocol::Attrs, Self::Error> {
            let state = self.state.lock().await;
            if state.symlinks.contains_key(&path) {
                let (uid, gid) = state.ownership.get(&path).copied().unwrap_or((None, None));
                return Ok(russh_sftp::protocol::Attrs {
                    id,
                    attrs: russh_sftp::protocol::FileAttributes {
                        permissions: Some(0o120777),
                        uid,
                        gid,
                        ..Default::default()
                    },
                });
            }
            drop(state);
            self.stat(id, path).await
        }

        async fn symlink(
            &mut self,
            id: u32,
            first_arg: String,
            second_arg: String,
        ) -> Result<russh_sftp::protocol::Status, Self::Error> {
            // Mirrors OpenSSH sftp-server reversed wire fields: (target_path, link_path).
            let mut state = self.state.lock().await;
            state.symlinks.insert(second_arg, first_arg);
            Ok(russh_sftp::protocol::Status {
                id,
                status_code: russh_sftp::protocol::StatusCode::Ok,
                error_message: "ok".to_owned(),
                language_tag: "en".to_owned(),
            })
        }

        async fn readlink(
            &mut self,
            id: u32,
            path: String,
        ) -> Result<russh_sftp::protocol::Name, Self::Error> {
            let state = self.state.lock().await;
            let target = state
                .symlinks
                .get(&path)
                .cloned()
                .ok_or(russh_sftp::protocol::StatusCode::NoSuchFile)?;
            Ok(russh_sftp::protocol::Name {
                id,
                files: vec![russh_sftp::protocol::File::new(
                    target,
                    russh_sftp::protocol::FileAttributes::default(),
                )],
            })
        }

        async fn mkdir(
            &mut self,
            id: u32,
            path: String,
            attrs: russh_sftp::protocol::FileAttributes,
        ) -> Result<russh_sftp::protocol::Status, Self::Error> {
            let mut state = self.state.lock().await;
            state
                .dirs
                .insert(path, attrs.permissions.unwrap_or(0o755) & 0o7777);
            Ok(russh_sftp::protocol::Status {
                id,
                status_code: russh_sftp::protocol::StatusCode::Ok,
                error_message: "ok".to_owned(),
                language_tag: "en".to_owned(),
            })
        }

        async fn setstat(
            &mut self,
            id: u32,
            path: String,
            attrs: russh_sftp::protocol::FileAttributes,
        ) -> Result<russh_sftp::protocol::Status, Self::Error> {
            let mut state = self.state.lock().await;
            let exists = state.dirs.contains_key(&path) || state.files.contains_key(&path);
            if !exists {
                return Err(russh_sftp::protocol::StatusCode::NoSuchFile);
            }
            if let Some(perms) = attrs.permissions {
                if let Some(dir_perms) = state.dirs.get_mut(&path) {
                    *dir_perms = perms & 0o7777;
                } else if let Some((_, file_perms)) = state.files.get_mut(&path) {
                    *file_perms = perms & 0o7777;
                }
            }
            if attrs.uid.is_some() || attrs.gid.is_some() {
                let entry = state.ownership.entry(path.clone()).or_insert((None, None));
                if let Some(uid) = attrs.uid {
                    entry.0 = Some(uid);
                }
                if let Some(gid) = attrs.gid {
                    entry.1 = Some(gid);
                }
            }
            if let Some(mtime) = attrs.mtime {
                state.mtimes.insert(path, mtime);
            }
            Ok(russh_sftp::protocol::Status {
                id,
                status_code: russh_sftp::protocol::StatusCode::Ok,
                error_message: "ok".to_owned(),
                language_tag: "en".to_owned(),
            })
        }

        async fn open(
            &mut self,
            id: u32,
            filename: String,
            pflags: russh_sftp::protocol::OpenFlags,
            attrs: russh_sftp::protocol::FileAttributes,
        ) -> Result<russh_sftp::protocol::Handle, Self::Error> {
            let mut state = self.state.lock().await;
            let write_mode = pflags.contains(russh_sftp::protocol::OpenFlags::WRITE)
                || pflags.contains(russh_sftp::protocol::OpenFlags::CREATE);
            let truncate = pflags.contains(russh_sftp::protocol::OpenFlags::TRUNCATE);
            let buffer = if write_mode {
                if truncate || !state.files.contains_key(&filename) {
                    state.files.insert(
                        filename.clone(),
                        (Vec::new(), attrs.permissions.unwrap_or(0o644) & 0o7777),
                    );
                    Vec::new()
                } else {
                    state
                        .files
                        .get(&filename)
                        .map(|(data, _)| data.clone())
                        .unwrap_or_default()
                }
            } else {
                let (data, _) = state
                    .files
                    .get(&filename)
                    .ok_or(russh_sftp::protocol::StatusCode::NoSuchFile)?;
                data.clone()
            };
            state.next_handle += 1;
            let handle = format!("h-{}", state.next_handle);
            state
                .handles
                .insert(handle.clone(), (filename, write_mode, buffer));
            Ok(russh_sftp::protocol::Handle { id, handle })
        }

        async fn read(
            &mut self,
            id: u32,
            handle: String,
            offset: u64,
            len: u32,
        ) -> Result<russh_sftp::protocol::Data, Self::Error> {
            let state = self.state.lock().await;
            let (_, _, data) = state
                .handles
                .get(&handle)
                .ok_or(russh_sftp::protocol::StatusCode::Failure)?;
            let start = offset as usize;
            if start >= data.len() {
                return Err(russh_sftp::protocol::StatusCode::Eof);
            }
            let end = (start + len as usize).min(data.len());
            Ok(russh_sftp::protocol::Data {
                id,
                data: data[start..end].to_vec(),
            })
        }

        async fn write(
            &mut self,
            id: u32,
            handle: String,
            offset: u64,
            data: Vec<u8>,
        ) -> Result<russh_sftp::protocol::Status, Self::Error> {
            let mut state = self.state.lock().await;
            let (filename, _, buf) = state
                .handles
                .get_mut(&handle)
                .ok_or(russh_sftp::protocol::StatusCode::Failure)?;
            let filename = filename.clone();
            let start = offset as usize;
            if buf.len() < start + data.len() {
                buf.resize(start + data.len(), 0);
            }
            buf[start..start + data.len()].copy_from_slice(&data);
            let updated = buf.clone();
            if let Some((stored, _)) = state.files.get_mut(&filename) {
                *stored = updated;
            }
            Ok(russh_sftp::protocol::Status {
                id,
                status_code: russh_sftp::protocol::StatusCode::Ok,
                error_message: "ok".to_owned(),
                language_tag: "en".to_owned(),
            })
        }

        async fn close(
            &mut self,
            id: u32,
            handle: String,
        ) -> Result<russh_sftp::protocol::Status, Self::Error> {
            self.state.lock().await.handles.remove(&handle);
            Ok(russh_sftp::protocol::Status {
                id,
                status_code: russh_sftp::protocol::StatusCode::Ok,
                error_message: "ok".to_owned(),
                language_tag: "en".to_owned(),
            })
        }

        async fn rename(
            &mut self,
            id: u32,
            oldpath: String,
            newpath: String,
        ) -> Result<russh_sftp::protocol::Status, Self::Error> {
            let mut state = self.state.lock().await;
            let entry = state
                .files
                .remove(&oldpath)
                .ok_or(russh_sftp::protocol::StatusCode::NoSuchFile)?;
            state.files.insert(newpath, entry);
            Ok(russh_sftp::protocol::Status {
                id,
                status_code: russh_sftp::protocol::StatusCode::Ok,
                error_message: "ok".to_owned(),
                language_tag: "en".to_owned(),
            })
        }

        async fn remove(
            &mut self,
            id: u32,
            filename: String,
        ) -> Result<russh_sftp::protocol::Status, Self::Error> {
            let mut state = self.state.lock().await;
            state
                .files
                .remove(&filename)
                .ok_or(russh_sftp::protocol::StatusCode::NoSuchFile)?;
            Ok(russh_sftp::protocol::Status {
                id,
                status_code: russh_sftp::protocol::StatusCode::Ok,
                error_message: "ok".to_owned(),
                language_tag: "en".to_owned(),
            })
        }
    }

    impl server::Server for TestServer {
        type Handler = Self;

        fn new_client(&mut self, _: Option<std::net::SocketAddr>) -> Self::Handler {
            self.clone()
        }
    }

    impl server::Handler for TestServer {
        type Error = russh::Error;

        async fn auth_password(&mut self, user: &str, password: &str) -> Result<Auth, Self::Error> {
            Ok(if user == "terminalt" && password == "test-secret" {
                Auth::Accept
            } else {
                Auth::reject()
            })
        }

        async fn auth_publickey(
            &mut self,
            user: &str,
            _: &ssh_key::PublicKey,
        ) -> Result<Auth, Self::Error> {
            Ok(if user == "terminalt" {
                Auth::Accept
            } else {
                Auth::reject()
            })
        }

        async fn auth_openssh_certificate(
            &mut self,
            user: &str,
            certificate: &ssh_key::Certificate,
        ) -> Result<Auth, Self::Error> {
            Ok(
                if user == "terminalt"
                    && certificate.cert_type() == ssh_key::certificate::CertType::User
                    && certificate
                        .valid_principals()
                        .iter()
                        .any(|principal| principal == user)
                {
                    Auth::Accept
                } else {
                    Auth::reject()
                },
            )
        }

        async fn auth_keyboard_interactive<'a>(
            &'a mut self,
            user: &str,
            _: &str,
            response: Option<Response<'a>>,
        ) -> Result<Auth, Self::Error> {
            if user != "terminalt" {
                return Ok(Auth::reject());
            }
            match response {
                None => Ok(Auth::Partial {
                    name: Cow::Borrowed("Two-factor authentication"),
                    instructions: Cow::Borrowed("Enter the current one-time code"),
                    prompts: Cow::Owned(vec![(Cow::Borrowed("Verification code:"), false)]),
                }),
                Some(mut responses) => Ok(if responses.next().as_deref() == Some(b"654321") {
                    Auth::Accept
                } else {
                    Auth::reject()
                }),
            }
        }

        async fn channel_open_session(
            &mut self,
            channel: Channel<Msg>,
            reply: server::ChannelOpenHandle,
            _: &mut Session,
        ) -> Result<(), Self::Error> {
            self.channels.lock().await.insert(channel.id(), channel);
            reply.accept().await;
            Ok(())
        }

        async fn channel_open_direct_tcpip(
            &mut self,
            channel: Channel<Msg>,
            host_to_connect: &str,
            port_to_connect: u32,
            _: &str,
            _: u32,
            reply: server::ChannelOpenHandle,
            _: &mut Session,
        ) -> Result<(), Self::Error> {
            let port = match u16::try_from(port_to_connect) {
                Ok(port) => port,
                Err(_) => {
                    reply.reject(russh::ChannelOpenFailure::ConnectFailed).await;
                    return Ok(());
                }
            };
            match tokio::net::TcpStream::connect((host_to_connect, port)).await {
                Ok(mut target) => {
                    reply.accept().await;
                    tokio::spawn(async move {
                        let mut stream = channel.into_stream();
                        let _ = tokio::io::copy_bidirectional(&mut stream, &mut target).await;
                    });
                }
                Err(_) => reply.reject(russh::ChannelOpenFailure::ConnectFailed).await,
            }
            Ok(())
        }

        async fn tcpip_forward(
            &mut self,
            address: &str,
            port: &mut u32,
            session: &mut Session,
        ) -> Result<bool, Self::Error> {
            let requested = u16::try_from(*port).map_err(|_| russh::Error::RequestDenied)?;
            let listener = TcpListener::bind((address, requested))
                .await
                .map_err(russh::Error::IO)?;
            *port = u32::from(listener.local_addr().map_err(russh::Error::IO)?.port());
            let key = (address.to_owned(), *port);
            let (cancel, mut cancellation) = oneshot::channel();
            self.remote_forwards
                .lock()
                .await
                .insert(key.clone(), cancel);
            let handle = session.handle();
            tokio::spawn(async move {
                loop {
                    tokio::select! {
                        _ = &mut cancellation => break,
                        accepted = listener.accept() => {
                            let Ok((mut stream, origin)) = accepted else { break };
                            let handle = handle.clone();
                            let connected_address = key.0.clone();
                            let connected_port = key.1;
                            tokio::spawn(async move {
                                if let Ok(channel) = handle.channel_open_forwarded_tcpip(
                                    connected_address,
                                    connected_port,
                                    origin.ip().to_string(),
                                    u32::from(origin.port()),
                                ).await {
                                    let mut remote = channel.into_stream();
                                    let _ = tokio::io::copy_bidirectional(&mut stream, &mut remote).await;
                                }
                            });
                        }
                    }
                }
            });
            Ok(true)
        }

        async fn cancel_tcpip_forward(
            &mut self,
            address: &str,
            port: u32,
            _: &mut Session,
        ) -> Result<bool, Self::Error> {
            if let Some(cancel) = self
                .remote_forwards
                .lock()
                .await
                .remove(&(address.to_owned(), port))
            {
                let _ = cancel.send(());
                Ok(true)
            } else {
                Ok(false)
            }
        }

        async fn pty_request(
            &mut self,
            channel: ChannelId,
            term: &str,
            _: u32,
            _: u32,
            _: u32,
            _: u32,
            _: &[(russh::Pty, u32)],
            session: &mut Session,
        ) -> Result<(), Self::Error> {
            self.pty_terms.lock().await.push(term.to_owned());
            session.channel_success(channel)?;
            Ok(())
        }

        async fn env_request(
            &mut self,
            channel: ChannelId,
            variable_name: &str,
            variable_value: &str,
            session: &mut Session,
        ) -> Result<(), Self::Error> {
            self.env_vars
                .lock()
                .await
                .push((variable_name.to_owned(), variable_value.to_owned()));
            session.channel_success(channel)?;
            Ok(())
        }

        async fn agent_request(
            &mut self,
            channel: ChannelId,
            session: &mut Session,
        ) -> Result<bool, Self::Error> {
            *self.agent_forward_requests.lock().await += 1;
            session.channel_success(channel)?;
            Ok(true)
        }

        async fn subsystem_request(
            &mut self,
            channel_id: ChannelId,
            name: &str,
            session: &mut Session,
        ) -> Result<(), Self::Error> {
            if name == "sftp" {
                if let Some(sftp_state) = &self.sftp_state {
                    if let Some(channel) = self.channels.lock().await.remove(&channel_id) {
                        session.channel_success(channel_id)?;
                        russh_sftp::server::run(
                            channel.into_stream(),
                            InMemorySftpHandler {
                                state: Arc::clone(sftp_state),
                            },
                        )
                        .await;
                        return Ok(());
                    }
                }
            }
            session.channel_failure(channel_id)?;
            Ok(())
        }

        async fn shell_request(
            &mut self,
            channel: ChannelId,
            session: &mut Session,
        ) -> Result<(), Self::Error> {
            session.channel_success(channel)?;
            for chunk in self.startup_output.chunks(64 * 1024) {
                session.data(channel, chunk.to_vec())?;
            }
            Ok(())
        }

        async fn exec_request(
            &mut self,
            channel: ChannelId,
            data: &[u8],
            session: &mut Session,
        ) -> Result<(), Self::Error> {
            let cmd = String::from_utf8_lossy(data).into_owned();
            session.channel_success(channel)?;
            if cmd.contains("__CPU_STAT__") {
                let metrics_payload = "\
sys_os=Linux
sys_kernel=6.8.0-loopback
sys_arch=x86_64
sys_host=loopback-node
platform=linux
sys_distro=Ubuntu 24.04 LTS
sys_ips=127.0.0.10
uptime=3600.5
load=0.25 0.30 0.28
memory=4294967296,2147483648
__CPU_STAT__
cpu  1000 0 200 8800 100 0 0 0
cpu0 500 0 100 4400 50 0 0 0
cpu1 500 0 100 4400 50 0 0 0
__DISK_DF__
/dev/sda1 104857600 41943040 62914560 40% /
__DISK_IO__
8 0 sda 100 0 2000 0 50 0 1000 0 0 0 0
__NET_DEV__
eth0: 100000 100 0 0 0 0 0 0 50000 50 0 0 0 0 0 0
";
                session.data(channel, metrics_payload.as_bytes().to_vec())?;
                session.exit_status_request(channel, 0)?;
                session.eof(channel)?;
                session.close(channel)?;
            } else if cmd.contains("ps -eo") {
                let ps_payload =
                    "  424     1 deploy   15.5  2.1  65536 R    worker          worker --serve\n";
                session.data(channel, ps_payload.as_bytes().to_vec())?;
                session.exit_status_request(channel, 0)?;
                session.eof(channel)?;
                session.close(channel)?;
            } else if cmd.starts_with("kill -s ") {
                session.exit_status_request(channel, 0)?;
                session.eof(channel)?;
                session.close(channel)?;
            } else if cmd == "fail-exit" {
                session.extended_data(channel, 1, b"simulated failure\n".to_vec())?;
                session.exit_status_request(channel, 2)?;
                session.eof(channel)?;
                session.close(channel)?;
            } else {
                let out = format!("ok:{cmd}\n");
                session.data(channel, out.into_bytes())?;
                session.exit_status_request(channel, 0)?;
                session.eof(channel)?;
                session.close(channel)?;
            }
            Ok(())
        }

        async fn data(
            &mut self,
            channel: ChannelId,
            data: &[u8],
            session: &mut Session,
        ) -> Result<(), Self::Error> {
            if self.channels.lock().await.contains_key(&channel) {
                session.data(channel, data.to_vec())?;
            }
            Ok(())
        }
    }

    async fn start_server() -> (std::net::SocketAddr, String, tokio::task::JoinHandle<()>) {
        start_server_with_output(b"terminal-ready\r\n".to_vec()).await
    }

    async fn start_server_with_output(
        startup_output: Vec<u8>,
    ) -> (std::net::SocketAddr, String, tokio::task::JoinHandle<()>) {
        let host_key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap();
        let fingerprint = host_key
            .public_key()
            .fingerprint(HashAlg::Sha256)
            .to_string();
        let config = Arc::new(server::Config {
            auth_rejection_time: Duration::from_millis(1),
            auth_rejection_time_initial: Some(Duration::ZERO),
            keys: vec![host_key],
            ..Default::default()
        });
        let socket = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = socket.local_addr().unwrap();
        drop(socket);
        let task = tokio::spawn(async move {
            let mut server = TestServer {
                startup_output: Arc::new(startup_output),
                ..TestServer::default()
            };
            let _ = server.run_on_address(config, address).await;
        });
        tokio::time::sleep(Duration::from_millis(30)).await;
        (address, fingerprint, task)
    }

    async fn start_echo_server() -> (std::net::SocketAddr, tokio::task::JoinHandle<()>) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let address = listener.local_addr().unwrap();
        let task = tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let (mut reader, mut writer) = stream.split();
                    let _ = tokio::io::copy(&mut reader, &mut writer).await;
                });
            }
        });
        (address, task)
    }

    fn request(address: std::net::SocketAddr, auth_type: AuthType) -> ConnectionRequest {
        ConnectionRequest {
            name: "integration".to_owned(),
            host: address.ip().to_string(),
            port: address.port(),
            username: "terminalt".to_owned(),
            auth_type,
            password: Some("test-secret".to_owned()),
            private_key_path: None,
            certificate_path: None,
            private_key_passphrase: None,
            agent_key_fingerprint: None,
            proxy: None,
            jump_hosts: Vec::new(),
            columns: 100,
            rows: 30,
            timeout_seconds: 5,
            keepalive_enabled: true,
            keepalive_seconds: 30,
            forward_agent: false,
            startup_command: None,
            term_type: default_term_type(),
            send_env: Vec::new(),
            encoding: TerminalEncoding::Utf8,
            compression: false,
            algorithm_policy: SshAlgorithmPolicy::Strict,
        }
    }

    #[tokio::test]
    async fn password_authentication_opens_pty_shell() {
        let (address, fingerprint, server) = start_server().await;
        let mut connection = request(address, AuthType::Password);
        let (handle, _, _, _) = connect_authenticated(&mut connection, &fingerprint, None)
            .await
            .unwrap();
        let mut channel = handle.channel_open_session().await.unwrap();
        channel
            .request_pty(true, "xterm-256color", 100, 30, 0, 0, &[])
            .await
            .unwrap();
        channel.request_shell(true).await.unwrap();
        let output = tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                if let Some(russh::ChannelMsg::Data { data }) = channel.wait().await {
                    break data;
                }
            }
        })
        .await
        .unwrap();
        assert_eq!(output.as_ref(), b"terminal-ready\r\n");
        handle
            .disconnect(russh::Disconnect::ByApplication, "test complete", "")
            .await
            .unwrap();
        server.abort();
    }

    #[tokio::test]
    async fn two_jump_route_opens_target_shell_over_direct_tcpip_channels() {
        let (target_address, target_fingerprint, target_server) = start_server().await;
        let (second_address, second_fingerprint, second_server) = start_server().await;
        let (first_address, first_fingerprint, first_server) = start_server().await;
        let mut target = request(target_address, AuthType::Password);
        target.jump_hosts = vec![
            JumpHostRequest {
                connection: request(first_address, AuthType::Password),
                expected_fingerprint: first_fingerprint,
            },
            JumpHostRequest {
                connection: request(second_address, AuthType::Password),
                expected_fingerprint: second_fingerprint,
            },
        ];

        let (handle, _, _, _, mut upstream) =
            connect_route_authenticated(&mut target, &target_fingerprint, None)
                .await
                .unwrap();
        assert_eq!(upstream.len(), 2);
        let mut channel = handle.channel_open_session().await.unwrap();
        channel
            .request_pty(true, "xterm-256color", 80, 24, 0, 0, &[])
            .await
            .unwrap();
        channel.request_shell(true).await.unwrap();
        let output = tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                if let Some(russh::ChannelMsg::Data { data }) = channel.wait().await {
                    break data;
                }
            }
        })
        .await
        .unwrap();
        assert_eq!(output.as_ref(), b"terminal-ready\r\n");
        handle
            .disconnect(russh::Disconnect::ByApplication, "test complete", "")
            .await
            .unwrap();
        super::disconnect_upstream(&mut upstream, "test complete").await;
        first_server.abort();
        second_server.abort();
        target_server.abort();
    }

    #[tokio::test]
    async fn changed_second_jump_fingerprint_blocks_the_route() {
        let (target_address, target_fingerprint, target_server) = start_server().await;
        let (second_address, _, second_server) = start_server().await;
        let (first_address, first_fingerprint, first_server) = start_server().await;
        let mut target = request(target_address, AuthType::Password);
        target.jump_hosts = vec![
            JumpHostRequest {
                connection: request(first_address, AuthType::Password),
                expected_fingerprint: first_fingerprint,
            },
            JumpHostRequest {
                connection: request(second_address, AuthType::Password),
                expected_fingerprint: "SHA256:changed-second-hop".to_owned(),
            },
        ];

        let error = match connect_route_authenticated(&mut target, &target_fingerprint, None).await
        {
            Ok(_) => panic!("route accepted a changed second-hop host key"),
            Err(error) => error,
        };
        assert_eq!(error.code, "JUMP-HOST-FAILED");
        assert!(error.message.contains("2/2"));
        first_server.abort();
        second_server.abort();
        target_server.abort();
    }

    #[tokio::test]
    async fn connection_pool_reuses_transport_until_the_last_lease_is_released() {
        let (address, fingerprint, server) = start_server().await;
        let mut connection = request(address, AuthType::Password);
        let (handle, _, forwards, agent_forward) =
            connect_authenticated(&mut connection, &fingerprint, None)
                .await
                .unwrap();
        let pool = ConnectionPool::default();
        let first = pool
            .adopt(
                "saved-route".to_owned(),
                PooledConnection::new(handle, forwards, agent_forward, Vec::new()),
            )
            .unwrap();
        let second = pool.acquire("saved-route").unwrap().unwrap();
        assert!(Arc::ptr_eq(&first.handle(), &second.handle()));
        drop(first);

        let channel = second.handle().channel_open_session().await.unwrap();
        channel.close().await.unwrap();
        drop(second);
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(pool.acquire("saved-route").unwrap().is_none());
        server.abort();
    }

    #[tokio::test]
    async fn local_and_dynamic_tunnels_forward_real_tcp_payloads() {
        let (ssh_address, fingerprint, ssh_server) = start_server().await;
        let (echo_address, echo_server) = start_echo_server().await;
        let mut connection = request(ssh_address, AuthType::Password);
        let (handle, _, _, _) = connect_authenticated(&mut connection, &fingerprint, None)
            .await
            .unwrap();
        let handle = Arc::new(handle);

        let ingress = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let ingress_address = ingress.local_addr().unwrap();
        let mut local_client = TcpStream::connect(ingress_address).await.unwrap();
        let (local_server, _) = ingress.accept().await.unwrap();
        let local_handle = Arc::clone(&handle);
        let local = tokio::spawn(async move {
            crate::tunnel::test_local_forward(
                local_server,
                local_handle,
                echo_address.ip().to_string(),
                echo_address.port(),
            )
            .await
        });
        local_client.write_all(b"local-forward").await.unwrap();
        let mut local_echo = [0_u8; 13];
        local_client.read_exact(&mut local_echo).await.unwrap();
        assert_eq!(&local_echo, b"local-forward");
        drop(local_client);
        local.await.unwrap().unwrap();

        let ingress = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let ingress_address = ingress.local_addr().unwrap();
        let mut socks_client = TcpStream::connect(ingress_address).await.unwrap();
        let (socks_server, _) = ingress.accept().await.unwrap();
        let dynamic_handle = Arc::clone(&handle);
        let dynamic = tokio::spawn(async move {
            crate::tunnel::test_dynamic_forward(socks_server, dynamic_handle).await
        });
        socks_client.write_all(&[5, 1, 0]).await.unwrap();
        let mut method = [0_u8; 2];
        socks_client.read_exact(&mut method).await.unwrap();
        assert_eq!(method, [5, 0]);
        let octets = match echo_address.ip() {
            std::net::IpAddr::V4(address) => address.octets(),
            std::net::IpAddr::V6(_) => panic!("echo listener was unexpectedly IPv6"),
        };
        let mut connect = vec![5, 1, 0, 1];
        connect.extend_from_slice(&octets);
        connect.extend_from_slice(&echo_address.port().to_be_bytes());
        socks_client.write_all(&connect).await.unwrap();
        let mut response = [0_u8; 10];
        socks_client.read_exact(&mut response).await.unwrap();
        assert_eq!(&response[..2], &[5, 0]);
        socks_client.write_all(b"dynamic-forward").await.unwrap();
        let mut dynamic_echo = [0_u8; 15];
        socks_client.read_exact(&mut dynamic_echo).await.unwrap();
        assert_eq!(&dynamic_echo, b"dynamic-forward");
        drop(socks_client);
        dynamic.await.unwrap().unwrap();

        handle
            .disconnect(russh::Disconnect::ByApplication, "test complete", "")
            .await
            .unwrap();
        ssh_server.abort();
        echo_server.abort();
    }

    #[tokio::test]
    async fn remote_tunnel_forwards_to_local_target_and_can_be_cancelled() {
        let (ssh_address, fingerprint, ssh_server) = start_server().await;
        let (echo_address, echo_server) = start_echo_server().await;
        let mut connection = request(ssh_address, AuthType::Password);
        let (handle, _, forwards, _) = connect_authenticated(&mut connection, &fingerprint, None)
            .await
            .unwrap();
        let handle = Arc::new(handle);
        let bind_host = "127.0.0.1".to_owned();
        let port = crate::tunnel::test_start_remote_forward(
            Arc::clone(&handle),
            Arc::clone(&forwards),
            bind_host.clone(),
            echo_address.ip().to_string(),
            echo_address.port(),
        )
        .await
        .unwrap();
        let mut client = TcpStream::connect((bind_host.as_str(), port))
            .await
            .unwrap();
        client.write_all(b"remote-forward").await.unwrap();
        let mut echoed = [0_u8; 14];
        client.read_exact(&mut echoed).await.unwrap();
        assert_eq!(&echoed, b"remote-forward");
        drop(client);

        crate::tunnel::test_stop_remote_forward(
            Arc::clone(&handle),
            forwards,
            bind_host.clone(),
            port,
        )
        .await
        .unwrap();
        tokio::time::sleep(Duration::from_millis(30)).await;
        assert!(TcpStream::connect((bind_host.as_str(), port))
            .await
            .is_err());
        handle
            .disconnect(russh::Disconnect::ByApplication, "test complete", "")
            .await
            .unwrap();
        ssh_server.abort();
        echo_server.abort();
    }

    #[tokio::test]
    async fn one_ssh_transport_handles_one_hundred_concurrent_local_forwards() {
        let (ssh_address, fingerprint, ssh_server) = start_server().await;
        let (echo_address, echo_server) = start_echo_server().await;
        let mut connection = request(ssh_address, AuthType::Password);
        let (handle, _, _, _) = connect_authenticated(&mut connection, &fingerprint, None)
            .await
            .unwrap();
        let handle = Arc::new(handle);
        let ingress = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let ingress_address = ingress.local_addr().unwrap();
        let accept_handle = Arc::clone(&handle);
        let accept = tokio::spawn(async move {
            let mut forwards = JoinSet::new();
            for _ in 0..100 {
                let (stream, _) = ingress.accept().await.unwrap();
                let handle = Arc::clone(&accept_handle);
                forwards.spawn(crate::tunnel::test_local_forward(
                    stream,
                    handle,
                    echo_address.ip().to_string(),
                    echo_address.port(),
                ));
            }
            while let Some(result) = forwards.join_next().await {
                result.unwrap().unwrap();
            }
        });
        let mut clients = JoinSet::new();
        for index in 0_u32..100 {
            clients.spawn(async move {
                let mut stream = TcpStream::connect(ingress_address).await.unwrap();
                let payload = index.to_be_bytes();
                stream.write_all(&payload).await.unwrap();
                let mut echoed = [0_u8; 4];
                stream.read_exact(&mut echoed).await.unwrap();
                assert_eq!(echoed, payload);
            });
        }
        while let Some(result) = clients.join_next().await {
            result.unwrap();
        }
        accept.await.unwrap();
        handle
            .disconnect(russh::Disconnect::ByApplication, "test complete", "")
            .await
            .unwrap();
        ssh_server.abort();
        echo_server.abort();
    }

    #[tokio::test]
    async fn local_forward_can_be_started_and_stopped_one_hundred_times() {
        let (ssh_address, fingerprint, ssh_server) = start_server().await;
        let (echo_address, echo_server) = start_echo_server().await;
        let mut connection = request(ssh_address, AuthType::Password);
        let (handle, _, _, _) = connect_authenticated(&mut connection, &fingerprint, None)
            .await
            .unwrap();
        let handle = Arc::new(handle);

        for index in 0_u32..100 {
            let ingress = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
            let ingress_address = ingress.local_addr().unwrap();
            let mut client = TcpStream::connect(ingress_address).await.unwrap();
            let (server, _) = ingress.accept().await.unwrap();
            let forward_handle = Arc::clone(&handle);
            let forward = tokio::spawn(crate::tunnel::test_local_forward(
                server,
                forward_handle,
                echo_address.ip().to_string(),
                echo_address.port(),
            ));
            let payload = index.to_be_bytes();
            client.write_all(&payload).await.unwrap();
            let mut echoed = [0_u8; 4];
            client.read_exact(&mut echoed).await.unwrap();
            assert_eq!(echoed, payload);
            drop(client);
            forward.await.unwrap().unwrap();
        }

        handle
            .disconnect(russh::Disconnect::ByApplication, "test complete", "")
            .await
            .unwrap();
        ssh_server.abort();
        echo_server.abort();
    }

    #[tokio::test]
    async fn keyboard_interactive_loopback_supports_hidden_one_time_code() {
        let (address, _, server) = start_server().await;
        let captured_key = Arc::new(std::sync::Mutex::new(None));
        let mut handle = client::connect(
            Arc::new(client_config(None, false, SshAlgorithmPolicy::Strict)),
            address,
            ProbeHandler { captured_key },
        )
        .await
        .unwrap();
        let response = handle
            .authenticate_keyboard_interactive_start("terminalt", None)
            .await
            .unwrap();
        match response {
            KeyboardInteractiveAuthResponse::InfoRequest { prompts, .. } => {
                assert_eq!(prompts.len(), 1);
                assert!(!prompts[0].echo);
            }
            other => panic!("expected info request, got {other:?}"),
        }
        let response = handle
            .authenticate_keyboard_interactive_respond(vec!["654321".to_owned()])
            .await
            .unwrap();
        assert!(matches!(response, KeyboardInteractiveAuthResponse::Success));
        server.abort();
    }

    #[tokio::test]
    async fn ten_sessions_remain_isolated_when_another_authentication_fails() {
        let (address, fingerprint, server) = start_server().await;
        let mut handles = Vec::new();
        for index in 0..10 {
            let mut connection = request(address, AuthType::Password);
            connection.name = format!("session-{index}");
            let (handle, _, _, _) = connect_authenticated(&mut connection, &fingerprint, None)
                .await
                .unwrap();
            handles.push(handle);
        }

        let mut rejected = request(address, AuthType::Password);
        rejected.password = Some("incorrect".to_owned());
        let error = match connect_authenticated(&mut rejected, &fingerprint, None).await {
            Ok(_) => panic!("incorrect password unexpectedly authenticated"),
            Err(error) => error,
        };
        assert_eq!(error.code, "AUTHENTICATION-FAILED");

        for (index, handle) in handles.into_iter().enumerate() {
            let channel = handle.channel_open_session().await.unwrap();
            channel
                .request_pty(true, "xterm-256color", 100, 30, 0, 0, &[])
                .await
                .unwrap();
            channel.request_shell(true).await.unwrap();
            let (mut reader, writer) = channel.split();
            let ready = tokio::time::timeout(Duration::from_secs(2), async {
                loop {
                    if let Some(russh::ChannelMsg::Data { data }) = reader.wait().await {
                        break data;
                    }
                }
            })
            .await
            .unwrap();
            assert_eq!(ready.as_ref(), b"terminal-ready\r\n");

            let probe = format!("probe-{index}").into_bytes();
            writer.data_bytes(probe.clone()).await.unwrap();
            let echoed = tokio::time::timeout(Duration::from_secs(2), async {
                loop {
                    if let Some(russh::ChannelMsg::Data { data }) = reader.wait().await {
                        break data;
                    }
                }
            })
            .await
            .unwrap();
            assert_eq!(echoed.as_ref(), probe);
            drop(reader);
            drop(writer);
            handle
                .disconnect(russh::Disconnect::ByApplication, "test complete", "")
                .await
                .unwrap();
        }
        server.abort();
    }

    #[tokio::test]
    async fn five_megabytes_of_output_preserve_follow_up_interaction() {
        const OUTPUT_SIZE: usize = 5 * 1024 * 1024;
        let startup_output = vec![b'L'; OUTPUT_SIZE];
        let (address, fingerprint, server) = start_server_with_output(startup_output).await;
        let mut connection = request(address, AuthType::Password);
        let (handle, _, _, _) = connect_authenticated(&mut connection, &fingerprint, None)
            .await
            .unwrap();
        let channel = handle.channel_open_session().await.unwrap();
        channel
            .request_pty(true, "xterm-256color", 100, 30, 0, 0, &[])
            .await
            .unwrap();
        channel.request_shell(true).await.unwrap();
        let (mut reader, writer) = channel.split();

        let received = tokio::time::timeout(Duration::from_secs(15), async {
            let mut received = Vec::with_capacity(OUTPUT_SIZE);
            while received.len() < OUTPUT_SIZE {
                match reader.wait().await {
                    Some(russh::ChannelMsg::Data { data }) => received.extend_from_slice(&data),
                    Some(_) => {}
                    None => panic!("server closed before the output completed"),
                }
            }
            received
        })
        .await
        .unwrap();
        assert_eq!(received.len(), OUTPUT_SIZE);
        assert!(received.iter().all(|byte| *byte == b'L'));

        writer
            .data_bytes(b"still-interactive".to_vec())
            .await
            .unwrap();
        let echoed = tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                if let Some(russh::ChannelMsg::Data { data }) = reader.wait().await {
                    break data;
                }
            }
        })
        .await
        .unwrap();
        assert_eq!(echoed.as_ref(), b"still-interactive");
        drop(reader);
        drop(writer);
        handle
            .disconnect(russh::Disconnect::ByApplication, "test complete", "")
            .await
            .unwrap();
        server.abort();
    }

    #[tokio::test]
    async fn terminal_output_preserves_utf8_wide_combining_and_ansi_bytes() {
        let expected = concat!(
            "\u{1b}[38;2;50;215;168m真彩色\u{1b}[0m\r\n",
            "中文 / 🚀 / ＡＢ / e\u{301}\r\n",
            "\u{1b}[2J\u{1b}[H"
        )
        .as_bytes()
        .to_vec();
        let (address, fingerprint, server) = start_server_with_output(expected.clone()).await;
        let mut connection = request(address, AuthType::Password);
        let (handle, _, _, _) = connect_authenticated(&mut connection, &fingerprint, None)
            .await
            .unwrap();
        let mut channel = handle.channel_open_session().await.unwrap();
        channel
            .request_pty(true, "xterm-256color", 100, 30, 0, 0, &[])
            .await
            .unwrap();
        channel.request_shell(true).await.unwrap();

        let received = tokio::time::timeout(Duration::from_secs(2), async {
            let mut received = Vec::with_capacity(expected.len());
            while received.len() < expected.len() {
                if let Some(russh::ChannelMsg::Data { data }) = channel.wait().await {
                    received.extend_from_slice(&data);
                }
            }
            received
        })
        .await
        .unwrap();
        assert_eq!(received, expected);
        handle
            .disconnect(russh::Disconnect::ByApplication, "test complete", "")
            .await
            .unwrap();
        server.abort();
    }

    #[tokio::test]
    async fn private_key_authentication_succeeds() {
        let (address, fingerprint, server) = start_server().await;
        let directory = tempfile::tempdir().unwrap();
        let key_path = directory.path().join("id_ed25519");
        let private_key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap();
        std::fs::write(
            &key_path,
            private_key
                .to_openssh(ssh_key::LineEnding::LF)
                .unwrap()
                .as_bytes(),
        )
        .unwrap();
        let mut connection = request(address, AuthType::PrivateKey);
        connection.password = None;
        connection.private_key_path = Some(key_path.to_string_lossy().into_owned());

        let (handle, _, _, _) = connect_authenticated(&mut connection, &fingerprint, None)
            .await
            .unwrap();
        handle
            .disconnect(russh::Disconnect::ByApplication, "test complete", "")
            .await
            .unwrap();
        server.abort();
    }

    #[tokio::test]
    async fn common_openssh_key_algorithms_and_passphrase_are_supported() {
        let (address, fingerprint, server) = start_server().await;
        let directory = tempfile::tempdir().unwrap();
        let algorithms = [
            Algorithm::Ed25519,
            Algorithm::Ecdsa {
                curve: EcdsaCurve::NistP256,
            },
            Algorithm::Rsa { hash: None },
        ];

        for (index, algorithm) in algorithms.into_iter().enumerate() {
            let path = directory.path().join(format!("id_test_{index}"));
            let key = PrivateKey::random(&mut rand::rng(), algorithm).unwrap();
            let (key, passphrase) = if index == 0 {
                (
                    key.encrypt(&mut rand::rng(), "key-passphrase").unwrap(),
                    Some("key-passphrase".to_owned()),
                )
            } else {
                (key, None)
            };
            std::fs::write(
                &path,
                key.to_openssh(ssh_key::LineEnding::LF).unwrap().as_bytes(),
            )
            .unwrap();

            let mut connection = request(address, AuthType::PrivateKey);
            connection.password = None;
            connection.private_key_path = Some(path.to_string_lossy().into_owned());
            connection.private_key_passphrase = passphrase;
            let (handle, _, _, _) = connect_authenticated(&mut connection, &fingerprint, None)
                .await
                .unwrap();
            handle
                .disconnect(russh::Disconnect::ByApplication, "test complete", "")
                .await
                .unwrap();
        }
        server.abort();
    }

    #[tokio::test]
    async fn incorrect_password_is_rejected_without_echoing_the_secret() {
        let (address, fingerprint, server) = start_server().await;
        let mut connection = request(address, AuthType::Password);
        connection.password = Some("must-not-appear".to_owned());
        let error = match connect_authenticated(&mut connection, &fingerprint, None).await {
            Ok(_) => panic!("incorrect password unexpectedly authenticated"),
            Err(error) => error,
        };

        assert_eq!(error.code, "AUTHENTICATION-FAILED");
        assert!(!error
            .technical_details
            .as_deref()
            .unwrap_or_default()
            .contains("must-not-appear"));
        server.abort();
    }

    #[tokio::test]
    async fn host_key_inspection_detects_unknown_then_trusted_key() {
        let (address, _, server) = start_server().await;
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("known_hosts.json");
        let first = inspect_host_key(
            &address.ip().to_string(),
            address.port(),
            Duration::from_secs(5),
            path.clone(),
            None,
            false,
            SshAlgorithmPolicy::Strict,
        )
        .await
        .unwrap();
        assert!(matches!(first.status, HostKeyStatus::Unknown));

        let identity = super::HostKeyIdentity {
            algorithm: first.algorithm.clone(),
            fingerprint_sha256: first.fingerprint_sha256.clone(),
            public_key: "test-public-key".to_owned(),
        };
        KnownHostsStore::new(path.clone())
            .approve(
                &first.host,
                first.port,
                &identity,
                crate::models::HostKeyAction::TrustNew,
            )
            .unwrap();
        let second = inspect_host_key(
            &address.ip().to_string(),
            address.port(),
            Duration::from_secs(5),
            path,
            None,
            false,
            SshAlgorithmPolicy::Strict,
        )
        .await
        .unwrap();
        assert!(matches!(second.status, HostKeyStatus::Trusted));
        server.abort();
    }

    #[tokio::test]
    async fn agent_forward_bridges_loopback_agent_and_tears_down_on_shutdown() {
        let (agent_address, agent_server) = start_echo_server().await;
        let host_key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap();
        let fingerprint = host_key
            .public_key()
            .fingerprint(HashAlg::Sha256)
            .to_string();
        let config = Arc::new(server::Config {
            auth_rejection_time: Duration::from_millis(1),
            auth_rejection_time_initial: Some(Duration::ZERO),
            keys: vec![host_key],
            ..Default::default()
        });
        let socket = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let ssh_address = socket.local_addr().unwrap();
        drop(socket);

        let (server_handle_tx, server_handle_rx) = oneshot::channel();
        #[derive(Clone)]
        struct AgentForwardServer {
            handle_tx: Arc<Mutex<Option<oneshot::Sender<server::Handle>>>>,
        }
        impl server::Server for AgentForwardServer {
            type Handler = Self;
            fn new_client(&mut self, _: Option<std::net::SocketAddr>) -> Self::Handler {
                self.clone()
            }
        }
        impl server::Handler for AgentForwardServer {
            type Error = russh::Error;
            async fn auth_password(&mut self, user: &str, pwd: &str) -> Result<Auth, Self::Error> {
                Ok(if user == "terminalt" && pwd == "test-secret" {
                    Auth::Accept
                } else {
                    Auth::reject()
                })
            }
            async fn channel_open_session(
                &mut self,
                _: Channel<Msg>,
                reply: server::ChannelOpenHandle,
                session: &mut Session,
            ) -> Result<(), Self::Error> {
                if let Some(tx) = self.handle_tx.lock().await.take() {
                    let _ = tx.send(session.handle());
                }
                reply.accept().await;
                Ok(())
            }
            async fn agent_request(
                &mut self,
                channel: ChannelId,
                session: &mut Session,
            ) -> Result<bool, Self::Error> {
                session.channel_success(channel)?;
                Ok(true)
            }
        }

        let server_task = tokio::spawn(async move {
            let mut srv = AgentForwardServer {
                handle_tx: Arc::new(Mutex::new(Some(server_handle_tx))),
            };
            let _ = srv.run_on_address(config, ssh_address).await;
        });
        tokio::time::sleep(Duration::from_millis(30)).await;

        let mut conn = request(ssh_address, AuthType::Password);
        conn.forward_agent = true;
        let (handle, _, _, agent_forward) = connect_authenticated_over_stream(
            &mut conn,
            &fingerprint,
            None,
            None,
            AgentForwardEndpoint::LoopbackTcp(agent_address),
            true,
        )
        .await
        .unwrap();

        let channel = handle.channel_open_session().await.unwrap();
        channel.agent_forward(true).await.unwrap();

        let srv_handle = server_handle_rx.await.unwrap();
        let agent_chan = srv_handle.channel_open_agent().await.unwrap();
        let mut agent_stream = agent_chan.into_stream();
        agent_stream.write_all(b"agent-sign-req").await.unwrap();
        let mut echoed = [0_u8; 14];
        agent_stream.read_exact(&mut echoed).await.unwrap();
        assert_eq!(&echoed, b"agent-sign-req");

        agent_forward.shutdown();
        tokio::time::sleep(Duration::from_millis(30)).await;
        assert!(srv_handle.channel_open_agent().await.is_err());

        handle
            .disconnect(russh::Disconnect::ByApplication, "test complete", "")
            .await
            .unwrap();
        server_task.abort();
        agent_server.abort();
    }

    #[tokio::test]
    async fn agent_forward_disabled_rejects_server_channel_open() {
        let (agent_address, agent_server) = start_echo_server().await;
        let host_key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap();
        let fingerprint = host_key
            .public_key()
            .fingerprint(HashAlg::Sha256)
            .to_string();
        let config = Arc::new(server::Config {
            auth_rejection_time: Duration::from_millis(1),
            auth_rejection_time_initial: Some(Duration::ZERO),
            keys: vec![host_key],
            ..Default::default()
        });
        let socket = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let ssh_address = socket.local_addr().unwrap();
        drop(socket);

        let (server_handle_tx, server_handle_rx) = oneshot::channel();
        #[derive(Clone)]
        struct ProbingServer {
            handle_tx: Arc<Mutex<Option<oneshot::Sender<server::Handle>>>>,
        }
        impl server::Server for ProbingServer {
            type Handler = Self;
            fn new_client(&mut self, _: Option<std::net::SocketAddr>) -> Self::Handler {
                self.clone()
            }
        }
        impl server::Handler for ProbingServer {
            type Error = russh::Error;
            async fn auth_password(&mut self, user: &str, pwd: &str) -> Result<Auth, Self::Error> {
                Ok(if user == "terminalt" && pwd == "test-secret" {
                    Auth::Accept
                } else {
                    Auth::reject()
                })
            }
            async fn channel_open_session(
                &mut self,
                _: Channel<Msg>,
                reply: server::ChannelOpenHandle,
                session: &mut Session,
            ) -> Result<(), Self::Error> {
                if let Some(tx) = self.handle_tx.lock().await.take() {
                    let _ = tx.send(session.handle());
                }
                reply.accept().await;
                Ok(())
            }
        }
        let server_task = tokio::spawn(async move {
            let mut srv = ProbingServer {
                handle_tx: Arc::new(Mutex::new(Some(server_handle_tx))),
            };
            let _ = srv.run_on_address(config, ssh_address).await;
        });
        tokio::time::sleep(Duration::from_millis(30)).await;

        let mut conn = request(ssh_address, AuthType::Password);
        conn.forward_agent = false;
        let (handle, _, _, _) = connect_authenticated_over_stream(
            &mut conn,
            &fingerprint,
            None,
            None,
            AgentForwardEndpoint::LoopbackTcp(agent_address),
            true,
        )
        .await
        .unwrap();
        let _channel = handle.channel_open_session().await.unwrap();
        let srv_handle = server_handle_rx.await.unwrap();
        assert!(srv_handle.channel_open_agent().await.is_err());

        handle
            .disconnect(russh::Disconnect::ByApplication, "test complete", "")
            .await
            .unwrap();
        server_task.abort();
        agent_server.abort();
    }

    #[test]
    fn terminal_codec_decodes_split_gbk_and_gb18030_chunks_and_encodes_input() {
        for encoding in [TerminalEncoding::Gbk, TerminalEncoding::Gb18030] {
            let mut codec = TerminalCodec::new(encoding);
            let sample = "中文终端测试-ABC";
            let encoded = codec.encode_input(sample.as_bytes());
            assert_ne!(encoded, sample.as_bytes());

            // Split in the middle of multi-byte Chinese characters
            let mut decoded = Vec::new();
            for chunk in encoded.chunks(1) {
                decoded.extend_from_slice(&codec.decode_output(chunk, false));
            }
            decoded.extend_from_slice(&codec.decode_output(&[], true));
            assert_eq!(String::from_utf8(decoded).unwrap(), sample);
        }
    }

    #[tokio::test]
    async fn compression_compatible_policy_and_pty_env_work_over_loopback() {
        let host_key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap();
        let fingerprint = host_key
            .public_key()
            .fingerprint(HashAlg::Sha256)
            .to_string();
        let server_state = TestServer::default();
        let pty_terms = Arc::clone(&server_state.pty_terms);
        let env_vars = Arc::clone(&server_state.env_vars);
        let config = Arc::new(server::Config {
            auth_rejection_time: Duration::from_millis(1),
            auth_rejection_time_initial: Some(Duration::ZERO),
            keys: vec![host_key],
            preferred: russh::Preferred {
                compression: Cow::Borrowed(&[
                    russh::compression::ZLIB_LEGACY,
                    russh::compression::ZLIB,
                ]),
                ..russh::Preferred::DEFAULT
            },
            ..Default::default()
        });
        let socket = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = socket.local_addr().unwrap();
        drop(socket);
        let server_task = tokio::spawn(async move {
            let mut srv = server_state;
            let _ = srv.run_on_address(config, address).await;
        });
        tokio::time::sleep(Duration::from_millis(30)).await;

        let mut conn = request(address, AuthType::Password);
        conn.compression = true;
        conn.algorithm_policy = SshAlgorithmPolicy::Compatible;
        conn.term_type = "xterm".to_owned();
        conn.send_env = vec![crate::models::SendEnvEntry {
            name: "LANG".to_owned(),
            value: "zh_CN.UTF-8".to_owned(),
        }];

        let (handle, _, _, _) = connect_authenticated(&mut conn, &fingerprint, None)
            .await
            .unwrap();
        let channel = handle.channel_open_session().await.unwrap();
        channel
            .request_pty(true, &conn.term_type, 80, 24, 0, 0, &[])
            .await
            .unwrap();
        for entry in &conn.send_env {
            channel
                .set_env(false, &entry.name, &entry.value)
                .await
                .unwrap();
        }
        channel.request_shell(true).await.unwrap();
        tokio::time::sleep(Duration::from_millis(30)).await;

        assert_eq!(pty_terms.lock().await.as_slice(), ["xterm"]);
        assert_eq!(
            env_vars.lock().await.as_slice(),
            [("LANG".to_owned(), "zh_CN.UTF-8".to_owned())]
        );

        handle
            .disconnect(russh::Disconnect::ByApplication, "test complete", "")
            .await
            .unwrap();
        server_task.abort();
    }

    #[tokio::test]
    async fn sftp_deploy_public_key_creates_0700_0600_and_is_idempotent() {
        let sftp_state = Arc::new(Mutex::new(InMemorySftpState::default()));
        {
            let mut guard = sftp_state.lock().await;
            guard.dirs.insert("/home/terminalt".to_owned(), 0o755);
        }
        let host_key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap();
        let fingerprint = host_key
            .public_key()
            .fingerprint(HashAlg::Sha256)
            .to_string();
        let mut srv = TestServer {
            sftp_state: Some(Arc::clone(&sftp_state)),
            ..TestServer::default()
        };
        let config = Arc::new(server::Config {
            auth_rejection_time: Duration::from_millis(1),
            auth_rejection_time_initial: Some(Duration::ZERO),
            keys: vec![host_key],
            ..Default::default()
        });
        let socket = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = socket.local_addr().unwrap();
        drop(socket);
        let server_task = tokio::spawn(async move {
            let _ = srv.run_on_address(config, address).await;
        });
        tokio::time::sleep(Duration::from_millis(30)).await;

        let mut conn = request(address, AuthType::Password);
        let (handle, _, _, _) = connect_authenticated(&mut conn, &fingerprint, None)
            .await
            .unwrap();

        let key_pair = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap();
        let pub_line = key_pair.public_key().to_openssh().unwrap();
        let pub_fp = key_pair
            .public_key()
            .fingerprint(HashAlg::Sha256)
            .to_string();

        let mut sftp = None;
        let first = deploy_public_key_sftp(&handle, &mut sftp, &pub_line, &pub_fp)
            .await
            .unwrap();
        assert!(!first.already_present);
        assert_eq!(first.remote_path, "/home/terminalt/.ssh/authorized_keys");

        {
            let guard = sftp_state.lock().await;
            assert_eq!(guard.dirs.get("/home/terminalt/.ssh"), Some(&0o700));
            let (content, perms) = guard
                .files
                .get("/home/terminalt/.ssh/authorized_keys")
                .unwrap();
            assert_eq!(*perms, 0o600);
            assert!(String::from_utf8_lossy(content).contains(&pub_line));
        }

        let second = deploy_public_key_sftp(&handle, &mut sftp, &pub_line, &pub_fp)
            .await
            .unwrap();
        assert!(second.already_present);
        {
            let guard = sftp_state.lock().await;
            let (content, _) = guard
                .files
                .get("/home/terminalt/.ssh/authorized_keys")
                .unwrap();
            assert_eq!(String::from_utf8_lossy(content).lines().count(), 1);
        }

        if let Some(session) = sftp {
            let _ = session.close().await;
        }
        handle
            .disconnect(russh::Disconnect::ByApplication, "test complete", "")
            .await
            .unwrap();
        server_task.abort();
    }

    async fn start_sftp_loopback_server(
        sftp_state: Arc<Mutex<InMemorySftpState>>,
    ) -> (std::net::SocketAddr, String, tokio::task::JoinHandle<()>) {
        let host_key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap();
        let fingerprint = host_key
            .public_key()
            .fingerprint(HashAlg::Sha256)
            .to_string();
        let mut srv = TestServer {
            sftp_state: Some(sftp_state),
            ..TestServer::default()
        };
        let config = Arc::new(server::Config {
            auth_rejection_time: Duration::from_millis(1),
            auth_rejection_time_initial: Some(Duration::ZERO),
            keys: vec![host_key],
            ..Default::default()
        });
        let socket = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = socket.local_addr().unwrap();
        drop(socket);
        let server_task = tokio::spawn(async move {
            let _ = srv.run_on_address(config, address).await;
        });
        tokio::time::sleep(Duration::from_millis(30)).await;
        (address, fingerprint, server_task)
    }

    #[tokio::test]
    async fn sftp_pause_and_resume_upload_preserves_sha256_and_cancel_cleans_part() {
        let sftp_state = Arc::new(Mutex::new(InMemorySftpState::default()));
        {
            sftp_state
                .lock()
                .await
                .dirs
                .insert("/home/terminalt".to_owned(), 0o755);
        }
        let (address, fingerprint, server_task) =
            start_sftp_loopback_server(Arc::clone(&sftp_state)).await;
        let mut conn = request(address, AuthType::Password);
        let (handle, _, _, _) = connect_authenticated(&mut conn, &fingerprint, None)
            .await
            .unwrap();
        let handle = Arc::new(handle);

        let dir = tempfile::tempdir().unwrap();
        let source_path = dir.path().join("payload.bin");
        let payload: Vec<u8> = (0..(320 * 1024)).map(|i| ((i * 31) % 251) as u8).collect();
        let expected_digest = Sha256::digest(&payload).to_vec();
        std::fs::write(&source_path, &payload).unwrap();

        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let conflicts = Arc::new(std::sync::Mutex::new(Vec::new()));
        let limiter = Arc::new(TransferLimiter::new(2));
        let broker = Arc::new(TransferConflictBroker::default());
        let sink = TransferSink::Test {
            events: Arc::clone(&events),
            conflicts,
            limiter: Arc::clone(&limiter),
            broker,
        };

        // Throttle to 64 KB/s so we deterministically catch mid-transfer pause.
        let task = new_transfer_task(
            "sess-1",
            TransferDirection::Upload,
            vec![source_path.display().to_string()],
            "/home/terminalt".to_owned(),
            TransferConflictPolicy::Overwrite,
            64,
        );
        let task_id = task.id.clone();
        let (signal_tx, signal_rx) = tokio::sync::watch::channel(TransferSignal::Running);
        let limit_atomic = Arc::new(std::sync::atomic::AtomicU64::new(64));

        let runner = tokio::spawn({
            let sink = sink.clone();
            let handle = Arc::clone(&handle);
            let limit_atomic = Arc::clone(&limit_atomic);
            async move {
                run_transfer_with_sink(&sink, handle, task, signal_rx, limit_atomic).await;
            }
        });

        let part_path = format!("/home/terminalt/payload.bin.terminalt-{task_id}.part");
        for _ in 0..40 {
            tokio::time::sleep(Duration::from_millis(50)).await;
            if sftp_state.lock().await.files.contains_key(&part_path) {
                break;
            }
        }
        assert!(sftp_state.lock().await.files.contains_key(&part_path));
        signal_tx.send(TransferSignal::Paused).unwrap();

        let mut paused_seen = false;
        for _ in 0..30 {
            tokio::time::sleep(Duration::from_millis(50)).await;
            if events
                .lock()
                .unwrap()
                .iter()
                .any(|t| t.status == TransferStatus::Paused)
            {
                paused_seen = true;
                break;
            }
        }
        assert!(paused_seen, "expected task to enter Paused status");
        assert_eq!(limiter.active_permits(), 0);
        assert!(sftp_state.lock().await.files.contains_key(&part_path));

        // Lift throttle and resume
        limit_atomic.store(0, std::sync::atomic::Ordering::Relaxed);
        signal_tx.send(TransferSignal::Running).unwrap();
        runner.await.unwrap();

        let final_status = events.lock().unwrap().last().unwrap().status;
        assert_eq!(final_status, TransferStatus::Completed);
        let uploaded = sftp_state
            .lock()
            .await
            .files
            .get("/home/terminalt/payload.bin")
            .unwrap()
            .0
            .clone();
        assert_eq!(Sha256::digest(&uploaded).to_vec(), expected_digest);

        // Also test cancel while paused cleans up .part
        let task2 = new_transfer_task(
            "sess-1",
            TransferDirection::Upload,
            vec![source_path.display().to_string()],
            "/home/terminalt".to_owned(),
            TransferConflictPolicy::Overwrite,
            32,
        );
        let task2_id = task2.id.clone();
        let part2_path = format!("/home/terminalt/payload.bin.terminalt-{task2_id}.part");
        let (signal2_tx, signal2_rx) = tokio::sync::watch::channel(TransferSignal::Running);
        let runner2 = tokio::spawn({
            let sink = sink.clone();
            let handle = Arc::clone(&handle);
            let limit2 = Arc::new(std::sync::atomic::AtomicU64::new(32));
            async move {
                run_transfer_with_sink(&sink, handle, task2, signal2_rx, limit2).await;
            }
        });
        for _ in 0..40 {
            tokio::time::sleep(Duration::from_millis(50)).await;
            if sftp_state.lock().await.files.contains_key(&part2_path) {
                break;
            }
        }
        signal2_tx.send(TransferSignal::Paused).unwrap();
        tokio::time::sleep(Duration::from_millis(120)).await;
        signal2_tx.send(TransferSignal::Cancelled).unwrap();
        runner2.await.unwrap();
        assert!(!sftp_state.lock().await.files.contains_key(&part2_path));

        handle
            .disconnect(russh::Disconnect::ByApplication, "test complete", "")
            .await
            .unwrap();
        server_task.abort();
    }

    #[tokio::test]
    async fn sftp_pause_and_resume_download_preserves_sha256() {
        let sftp_state = Arc::new(Mutex::new(InMemorySftpState::default()));
        let payload: Vec<u8> = (0..(280 * 1024)).map(|i| ((i * 17) % 253) as u8).collect();
        let expected_digest = Sha256::digest(&payload).to_vec();
        {
            let mut guard = sftp_state.lock().await;
            guard.dirs.insert("/home/terminalt".to_owned(), 0o755);
            guard.files.insert(
                "/home/terminalt/remote.bin".to_owned(),
                (payload.clone(), 0o644),
            );
            guard
                .mtimes
                .insert("/home/terminalt/remote.bin".to_owned(), 1_700_000_000);
        }
        let (address, fingerprint, server_task) =
            start_sftp_loopback_server(Arc::clone(&sftp_state)).await;
        let mut conn = request(address, AuthType::Password);
        let (handle, _, _, _) = connect_authenticated(&mut conn, &fingerprint, None)
            .await
            .unwrap();
        let handle = Arc::new(handle);

        let dir = tempfile::tempdir().unwrap();
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let conflicts = Arc::new(std::sync::Mutex::new(Vec::new()));
        let limiter = Arc::new(TransferLimiter::new(2));
        let broker = Arc::new(TransferConflictBroker::default());
        let sink = TransferSink::Test {
            events: Arc::clone(&events),
            conflicts,
            limiter: Arc::clone(&limiter),
            broker,
        };

        let task = new_transfer_task(
            "sess-dl",
            TransferDirection::Download,
            vec!["/home/terminalt/remote.bin".to_owned()],
            dir.path().display().to_string(),
            TransferConflictPolicy::Overwrite,
            64,
        );
        let task_id = task.id.clone();
        let part_file = dir
            .path()
            .join(format!(".remote.bin.terminalt-{task_id}.part"));
        let (signal_tx, signal_rx) = tokio::sync::watch::channel(TransferSignal::Running);
        let limit_atomic = Arc::new(std::sync::atomic::AtomicU64::new(64));

        let runner = tokio::spawn({
            let sink = sink.clone();
            let handle = Arc::clone(&handle);
            let limit_atomic = Arc::clone(&limit_atomic);
            async move {
                run_transfer_with_sink(&sink, handle, task, signal_rx, limit_atomic).await;
            }
        });

        for _ in 0..40 {
            tokio::time::sleep(Duration::from_millis(50)).await;
            if part_file.exists() {
                break;
            }
        }
        signal_tx.send(TransferSignal::Paused).unwrap();
        let mut paused_seen = false;
        for _ in 0..30 {
            tokio::time::sleep(Duration::from_millis(50)).await;
            if events
                .lock()
                .unwrap()
                .iter()
                .any(|t| t.status == TransferStatus::Paused)
            {
                paused_seen = true;
                break;
            }
        }
        assert!(paused_seen);
        assert!(part_file.exists());

        limit_atomic.store(0, std::sync::atomic::Ordering::Relaxed);
        signal_tx.send(TransferSignal::Running).unwrap();
        runner.await.unwrap();

        let downloaded = std::fs::read(dir.path().join("remote.bin")).unwrap();
        assert_eq!(Sha256::digest(&downloaded).to_vec(), expected_digest);
        assert!(!part_file.exists());

        handle
            .disconnect(russh::Disconnect::ByApplication, "test complete", "")
            .await
            .unwrap();
        server_task.abort();
    }

    #[tokio::test]
    async fn sftp_interactive_ask_conflict_supports_apply_all_and_cancel() {
        let sftp_state = Arc::new(Mutex::new(InMemorySftpState::default()));
        {
            let mut guard = sftp_state.lock().await;
            guard.dirs.insert("/home/terminalt".to_owned(), 0o755);
            guard.files.insert(
                "/home/terminalt/a.txt".to_owned(),
                (b"old-a".to_vec(), 0o644),
            );
            guard.files.insert(
                "/home/terminalt/b.txt".to_owned(),
                (b"old-b".to_vec(), 0o644),
            );
        }
        let (address, fingerprint, server_task) =
            start_sftp_loopback_server(Arc::clone(&sftp_state)).await;
        let mut conn = request(address, AuthType::Password);
        let (handle, _, _, _) = connect_authenticated(&mut conn, &fingerprint, None)
            .await
            .unwrap();
        let handle = Arc::new(handle);

        let dir = tempfile::tempdir().unwrap();
        let a_local = dir.path().join("a.txt");
        let b_local = dir.path().join("b.txt");
        std::fs::write(&a_local, b"new-a").unwrap();
        std::fs::write(&b_local, b"new-b").unwrap();

        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let conflicts = Arc::new(std::sync::Mutex::new(Vec::new()));
        let limiter = Arc::new(TransferLimiter::new(2));
        let broker = Arc::new(TransferConflictBroker::default());
        let sink = TransferSink::Test {
            events: Arc::clone(&events),
            conflicts: Arc::clone(&conflicts),
            limiter,
            broker: Arc::clone(&broker),
        };

        let task = new_transfer_task(
            "sess-ask",
            TransferDirection::Upload,
            vec![a_local.display().to_string(), b_local.display().to_string()],
            "/home/terminalt".to_owned(),
            TransferConflictPolicy::Ask,
            0,
        );
        let (_tx, signal_rx) = tokio::sync::watch::channel(TransferSignal::Running);
        let limit = Arc::new(std::sync::atomic::AtomicU64::new(0));

        let runner = tokio::spawn({
            let sink = sink.clone();
            let handle = Arc::clone(&handle);
            async move {
                run_transfer_with_sink(&sink, handle, task, signal_rx, limit).await;
            }
        });

        let mut prompt = None;
        for _ in 0..40 {
            tokio::time::sleep(Duration::from_millis(30)).await;
            if let Some(first) = conflicts.lock().unwrap().first().cloned() {
                prompt = Some(first);
                break;
            }
        }
        let prompt = prompt.expect("expected conflict prompt for first conflicting file");
        assert!(events
            .lock()
            .unwrap()
            .iter()
            .any(|t| t.status == TransferStatus::WaitingConflict));

        // Choose Rename with apply_to_all=true -> should resolve both a.txt and b.txt with only 1 prompt!
        broker
            .respond(TransferConflictResponse {
                prompt_id: prompt.prompt_id,
                task_id: prompt.task_id,
                action: TransferConflictAction::Rename,
                apply_to_all: true,
            })
            .unwrap();
        runner.await.unwrap();

        assert_eq!(conflicts.lock().unwrap().len(), 1);
        let guard = sftp_state.lock().await;
        assert_eq!(
            guard.files.get("/home/terminalt/a.txt").unwrap().0,
            b"old-a"
        );
        assert_eq!(
            guard.files.get("/home/terminalt/b.txt").unwrap().0,
            b"old-b"
        );
        assert_eq!(
            guard.files.get("/home/terminalt/a (1).txt").unwrap().0,
            b"new-a"
        );
        assert_eq!(
            guard.files.get("/home/terminalt/b (1).txt").unwrap().0,
            b"new-b"
        );
        drop(guard);

        handle
            .disconnect(russh::Disconnect::ByApplication, "test complete", "")
            .await
            .unwrap();
        server_task.abort();
    }

    #[tokio::test]
    async fn sftp_symlink_and_chown_work_over_loopback() {
        let sftp_state = Arc::new(Mutex::new(InMemorySftpState::default()));
        {
            let mut guard = sftp_state.lock().await;
            guard.dirs.insert("/home/terminalt".to_owned(), 0o755);
            guard.files.insert(
                "/home/terminalt/app.conf".to_owned(),
                (b"port=8080\n".to_vec(), 0o644),
            );
        }
        let (address, fingerprint, server_task) =
            start_sftp_loopback_server(Arc::clone(&sftp_state)).await;
        let mut conn = request(address, AuthType::Password);
        let (handle, _, _, _) = connect_authenticated(&mut conn, &fingerprint, None)
            .await
            .unwrap();

        let mut sftp = None;
        create_remote_symlink(
            &handle,
            &mut sftp,
            "/home/terminalt".to_owned(),
            "current.conf".to_owned(),
            "/home/terminalt/app.conf".to_owned(),
        )
        .await
        .unwrap();

        // Duplicate symlink name should be rejected
        let dup_err = create_remote_symlink(
            &handle,
            &mut sftp,
            "/home/terminalt".to_owned(),
            "current.conf".to_owned(),
            "/home/terminalt/app.conf".to_owned(),
        )
        .await
        .unwrap_err();
        assert_eq!(dup_err.code, "SFTP-TARGET-EXISTS");

        change_remote_ownership(
            &handle,
            &mut sftp,
            vec!["/home/terminalt/app.conf".to_owned()],
            Some(1001),
            Some(1002),
            false,
        )
        .await
        .unwrap();

        {
            let guard = sftp_state.lock().await;
            assert_eq!(
                guard
                    .symlinks
                    .get("/home/terminalt/current.conf")
                    .map(String::as_str),
                Some("/home/terminalt/app.conf")
            );
            assert_eq!(
                guard.ownership.get("/home/terminalt/app.conf"),
                Some(&(Some(1001), Some(1002)))
            );
        }

        if let Some(session) = sftp {
            let _ = session.close().await;
        }
        handle
            .disconnect(russh::Disconnect::ByApplication, "test complete", "")
            .await
            .unwrap();
        server_task.abort();
    }

    #[tokio::test]
    async fn sftp_large_text_file_returns_truncated_readonly_preview() {
        let sftp_state = Arc::new(Mutex::new(InMemorySftpState::default()));
        let mut big = "日志内容 line\n".repeat(90_000);
        big.push_str("tail");
        let total = big.len() as u64;
        assert!(total > 1024 * 1024);
        {
            let mut guard = sftp_state.lock().await;
            guard.dirs.insert("/var/log".to_owned(), 0o755);
            guard
                .files
                .insert("/var/log/huge.log".to_owned(), (big.into_bytes(), 0o644));
        }
        let (address, fingerprint, server_task) =
            start_sftp_loopback_server(Arc::clone(&sftp_state)).await;
        let mut conn = request(address, AuthType::Password);
        let (handle, _, _, _) = connect_authenticated(&mut conn, &fingerprint, None)
            .await
            .unwrap();

        let mut sftp = None;
        let preview = read_remote_text(&handle, &mut sftp, "/var/log/huge.log".to_owned())
            .await
            .unwrap();
        assert!(preview.truncated);
        assert!(preview.read_only);
        assert_eq!(preview.total_size, total);
        assert!(preview.size <= 1024 * 1024);
        assert_eq!(preview.line_ending, "lf");

        if let Some(session) = sftp {
            let _ = session.close().await;
        }
        handle
            .disconnect(russh::Disconnect::ByApplication, "test complete", "")
            .await
            .unwrap();
        server_task.abort();
    }

    #[tokio::test]
    async fn loopback_metrics_processes_and_20_concurrent_batch_exec() {
        use crate::metrics::{
            collect_server_metrics, execute_remote_command, list_remote_processes,
            signal_remote_process, MetricsSessionState,
        };
        use crate::models::{ProcessSignal, RemoteExecStatus};

        let (address, fingerprint, server_task) = start_server().await;
        let mut conn = request(address, AuthType::Password);

        // 1. Verify loopback metrics + process list + signal over real SSH exec channels
        let (handle, _, _, _) = connect_authenticated(&mut conn, &fingerprint, None)
            .await
            .unwrap();
        let state = Arc::new(std::sync::Mutex::new(MetricsSessionState::default()));
        let first = collect_server_metrics(&handle, "s-metrics".to_owned(), Arc::clone(&state))
            .await
            .unwrap();
        assert_eq!(first.platform, "linux");
        assert_eq!(first.cpu.as_ref().unwrap().sample_mode, "pending");

        tokio::time::sleep(Duration::from_millis(20)).await;
        let second = collect_server_metrics(&handle, "s-metrics".to_owned(), Arc::clone(&state))
            .await
            .unwrap();
        assert_eq!(second.cpu.as_ref().unwrap().sample_mode, "delta");

        let procs = list_remote_processes(&handle, "s-metrics".to_owned(), 50)
            .await
            .unwrap();
        assert_eq!(procs.processes.len(), 1);
        assert_eq!(procs.processes[0].pid, 424);

        signal_remote_process(&handle, 424, ProcessSignal::Term)
            .await
            .unwrap();

        handle
            .disconnect(russh::Disconnect::ByApplication, "metrics complete", "")
            .await
            .unwrap();

        // 2. Verify 20 concurrent loopback sessions executing batch commands simultaneously
        let mut handles = Vec::new();
        for _ in 0..20 {
            let mut batch_conn = request(address, AuthType::Password);
            let (h, _, _, _) = connect_authenticated(&mut batch_conn, &fingerprint, None)
                .await
                .unwrap();
            handles.push(Arc::new(h));
        }

        let mut join_set = JoinSet::new();
        for (idx, h) in handles.iter().enumerate() {
            let h = Arc::clone(h);
            let cmd = if idx == 19 {
                "fail-exit".to_owned()
            } else {
                format!("uname -n #{idx}")
            };
            join_set.spawn(async move {
                let (_tx, rx) = oneshot::channel();
                execute_remote_command(
                    &h,
                    format!("session-{idx}"),
                    cmd,
                    Duration::from_secs(5),
                    64 * 1024,
                    rx,
                )
                .await
            });
        }

        let mut results = Vec::new();
        while let Some(joined) = join_set.join_next().await {
            results.push(joined.unwrap());
        }
        assert_eq!(results.len(), 20);
        let succeeded = results
            .iter()
            .filter(|r| r.status == RemoteExecStatus::Succeeded)
            .count();
        let failed = results
            .iter()
            .filter(|r| r.status == RemoteExecStatus::Failed && r.exit_code == Some(2))
            .count();
        assert_eq!(succeeded, 19);
        assert_eq!(failed, 1);

        for h in handles {
            let _ = h
                .disconnect(russh::Disconnect::ByApplication, "batch complete", "")
                .await;
        }
        server_task.abort();
    }

    #[test]
    fn classifies_standard_certificate_and_fido2_agent_algorithms() {
        assert_eq!(
            super::classify_agent_algorithm("ssh-ed25519"),
            (false, false)
        );
        assert_eq!(
            super::classify_agent_algorithm("ssh-ed25519-cert-v01@openssh.com"),
            (true, false)
        );
        assert_eq!(
            super::classify_agent_algorithm("sk-ssh-ed25519@openssh.com"),
            (false, true)
        );
        assert_eq!(
            super::classify_agent_algorithm("sk-ecdsa-sha2-nistp256-cert-v01@openssh.com"),
            (true, true)
        );
    }

    #[tokio::test]
    async fn openssh_user_certificate_authentication_and_malformed_cert_rejection() {
        let (address, fingerprint, server) = start_server().await;
        let directory = tempfile::tempdir().unwrap();
        let key_path = directory.path().join("id_ed25519");
        let cert_path = directory.path().join("id_ed25519-cert.pub");

        let user_key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap();
        std::fs::write(
            &key_path,
            user_key
                .to_openssh(ssh_key::LineEnding::LF)
                .unwrap()
                .as_bytes(),
        )
        .unwrap();

        let ca_key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap();
        let now_secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let mut builder = ssh_key::certificate::Builder::new(
            vec![1u8; 16],
            user_key.public_key().key_data().clone(),
            now_secs.saturating_sub(60),
            now_secs + 3600,
        )
        .unwrap();
        builder
            .cert_type(ssh_key::certificate::CertType::User)
            .unwrap()
            .key_id("terminalt-test-cert")
            .unwrap()
            .valid_principal("terminalt")
            .unwrap();
        let cert = builder.sign(&ca_key).unwrap();
        std::fs::write(&cert_path, cert.to_openssh().unwrap().as_bytes()).unwrap();

        let mut connection = request(address, AuthType::PrivateKey);
        connection.password = None;
        connection.private_key_path = Some(key_path.to_string_lossy().into_owned());
        connection.certificate_path = Some(cert_path.to_string_lossy().into_owned());

        let (handle, _, _, _) = connect_authenticated(&mut connection, &fingerprint, None)
            .await
            .unwrap();
        handle
            .disconnect(russh::Disconnect::ByApplication, "cert test complete", "")
            .await
            .unwrap();

        let bad_cert_path = directory.path().join("bad-cert.pub");
        std::fs::write(&bad_cert_path, b"not-an-openssh-certificate").unwrap();
        let mut bad_conn = request(address, AuthType::PrivateKey);
        bad_conn.password = None;
        bad_conn.private_key_path = Some(key_path.to_string_lossy().into_owned());
        bad_conn.certificate_path = Some(bad_cert_path.to_string_lossy().into_owned());
        let err = match connect_authenticated(&mut bad_conn, &fingerprint, None).await {
            Ok(_) => panic!("malformed certificate unexpectedly authenticated"),
            Err(err) => err,
        };
        assert_eq!(err.code, "AUTH-CERT-INVALID");

        server.abort();
    }
}
