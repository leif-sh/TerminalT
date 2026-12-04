use std::{collections::HashMap, sync::Mutex};

use tokio::sync::{mpsc, oneshot};
use tokio::time::{self, Duration};

use crate::error::AppError;
use crate::models::{
    DeployPublicKeyResult, ProcessSignal, RemoteDirectoryListing, RemoteExecHostResult,
    RemoteProcessList, RemoteTextFile, ServerMetricsSnapshot, TransferConflictPolicy,
    TransferDirection, TransferTask, TunnelProfile, TunnelRuntimeState,
};

#[derive(Debug)]
pub enum SessionCommand {
    Data(Vec<u8>),
    Resize {
        columns: u16,
        rows: u16,
    },
    ListRemoteDirectory {
        path: String,
        cursor: Option<String>,
        response: oneshot::Sender<Result<RemoteDirectoryListing, AppError>>,
    },
    CreateRemoteDirectory {
        parent_path: String,
        name: String,
        response: oneshot::Sender<Result<(), AppError>>,
    },
    RenameRemoteEntry {
        path: String,
        new_name: String,
        response: oneshot::Sender<Result<(), AppError>>,
    },
    DeleteRemoteEntry {
        paths: Vec<String>,
        recursive: bool,
        response: oneshot::Sender<Result<(), AppError>>,
    },
    ChangeRemotePermissions {
        paths: Vec<String>,
        mode: u32,
        recursive: bool,
        response: oneshot::Sender<Result<(), AppError>>,
    },
    CreateRemoteSymlink {
        parent_path: String,
        name: String,
        target_path: String,
        response: oneshot::Sender<Result<(), AppError>>,
    },
    ChangeRemoteOwnership {
        paths: Vec<String>,
        uid: Option<u32>,
        gid: Option<u32>,
        recursive: bool,
        response: oneshot::Sender<Result<(), AppError>>,
    },
    ReadRemoteText {
        path: String,
        response: oneshot::Sender<Result<RemoteTextFile, AppError>>,
    },
    SaveRemoteText {
        path: String,
        content: String,
        expected_version: String,
        overwrite: bool,
        response: oneshot::Sender<Result<RemoteTextFile, AppError>>,
    },
    CollectMetrics {
        response: oneshot::Sender<Result<ServerMetricsSnapshot, AppError>>,
    },
    ListRemoteProcesses {
        limit: u16,
        response: oneshot::Sender<Result<RemoteProcessList, AppError>>,
    },
    SignalRemoteProcess {
        pid: u32,
        signal: ProcessSignal,
        response: oneshot::Sender<Result<(), AppError>>,
    },
    ExecCommand {
        command: String,
        timeout: Duration,
        max_output_bytes: usize,
        cancel: oneshot::Receiver<()>,
        response: oneshot::Sender<Result<RemoteExecHostResult, AppError>>,
    },
    StartTransfer {
        direction: TransferDirection,
        sources: Vec<String>,
        target_directory: String,
        conflict_policy: TransferConflictPolicy,
        bandwidth_limit_kbps: u64,
        response: oneshot::Sender<Result<TransferTask, AppError>>,
    },
    PauseTransfer {
        task_id: String,
    },
    ResumeTransfer {
        task_id: String,
    },
    PauseAllTransfers,
    ResumeAllTransfers,
    SetTransferBandwidthLimit {
        task_id: String,
        bandwidth_limit_kbps: u64,
    },
    CancelTransfer {
        task_id: String,
    },
    StartTunnel {
        profile: TunnelProfile,
        response: oneshot::Sender<Result<TunnelRuntimeState, AppError>>,
    },
    DeployPublicKey {
        public_key_line: String,
        fingerprint_sha256: String,
        response: oneshot::Sender<Result<DeployPublicKeyResult, AppError>>,
    },
    Close,
}

#[derive(Debug)]
pub enum LocalPtyCommand {
    Data(Vec<u8>),
    Resize { columns: u16, rows: u16 },
    Close,
}

enum SessionBackend {
    Mock {
        cancellation: oneshot::Sender<()>,
    },
    Ssh {
        commands: mpsc::Sender<SessionCommand>,
    },
    LocalPty {
        commands: mpsc::Sender<LocalPtyCommand>,
    },
    Serial {
        commands: mpsc::Sender<crate::serial::SerialCommand>,
    },
}

struct SessionEntry {
    backend: SessionBackend,
    completion: oneshot::Receiver<()>,
}

#[derive(Default)]
pub struct SessionRegistry {
    sessions: Mutex<HashMap<String, SessionEntry>>,
}

impl SessionRegistry {
    pub fn insert_mock(
        &self,
        session_id: String,
        cancellation: oneshot::Sender<()>,
        completion: oneshot::Receiver<()>,
    ) -> Result<(), AppError> {
        self.insert(
            session_id,
            SessionEntry {
                backend: SessionBackend::Mock { cancellation },
                completion,
            },
        )
    }

    pub fn insert_ssh(
        &self,
        session_id: String,
        commands: mpsc::Sender<SessionCommand>,
        completion: oneshot::Receiver<()>,
    ) -> Result<(), AppError> {
        self.insert(
            session_id,
            SessionEntry {
                backend: SessionBackend::Ssh { commands },
                completion,
            },
        )
    }

    pub fn insert_local_pty(
        &self,
        session_id: String,
        commands: mpsc::Sender<LocalPtyCommand>,
        completion: oneshot::Receiver<()>,
    ) -> Result<(), AppError> {
        self.insert(
            session_id,
            SessionEntry {
                backend: SessionBackend::LocalPty { commands },
                completion,
            },
        )
    }

    pub fn insert_serial(
        &self,
        session_id: String,
        commands: mpsc::Sender<crate::serial::SerialCommand>,
        completion: oneshot::Receiver<()>,
    ) -> Result<(), AppError> {
        self.insert(
            session_id,
            SessionEntry {
                backend: SessionBackend::Serial { commands },
                completion,
            },
        )
    }

    fn insert(&self, session_id: String, entry: SessionEntry) -> Result<(), AppError> {
        let mut sessions = self
            .sessions
            .lock()
            .map_err(|_| AppError::session_registry_unavailable())?;
        if sessions.contains_key(&session_id) {
            return Err(AppError::session_already_active(&session_id));
        }
        sessions.insert(session_id, entry);
        Ok(())
    }

    pub fn contains(&self, session_id: &str) -> Result<bool, AppError> {
        let sessions = self
            .sessions
            .lock()
            .map_err(|_| AppError::session_registry_unavailable())?;
        Ok(sessions.contains_key(session_id))
    }

    pub fn write_data(&self, session_id: &str, data: Vec<u8>) -> Result<(), AppError> {
        let sessions = self
            .sessions
            .lock()
            .map_err(|_| AppError::session_registry_unavailable())?;
        let entry = sessions
            .get(session_id)
            .ok_or_else(|| AppError::session_not_found(session_id))?;
        match &entry.backend {
            SessionBackend::Ssh { commands } => commands
                .try_send(SessionCommand::Data(data))
                .map_err(|error| AppError::session_command_failed(error.to_string())),
            SessionBackend::LocalPty { commands } => commands
                .try_send(LocalPtyCommand::Data(data))
                .map_err(|error| {
                    AppError::local_pty(
                        "LOCAL-PTY-IO-FAILED",
                        "无法向本地终端写入输入",
                        error.to_string(),
                        true,
                    )
                }),
            SessionBackend::Serial { commands } => commands
                .try_send(crate::serial::SerialCommand::Data(data))
                .map_err(|error| {
                    AppError::serial(
                        "SERIAL-IO-FAILED",
                        "无法向串口会话写入数据",
                        error.to_string(),
                        true,
                    )
                }),
            SessionBackend::Mock { .. } => Err(AppError::invalid_session_operation()),
        }
    }

    pub fn send(&self, session_id: &str, command: SessionCommand) -> Result<(), AppError> {
        let sessions = self
            .sessions
            .lock()
            .map_err(|_| AppError::session_registry_unavailable())?;
        let entry = sessions
            .get(session_id)
            .ok_or_else(|| AppError::session_not_found(session_id))?;
        match &entry.backend {
            SessionBackend::Ssh { commands } => commands
                .try_send(command)
                .map_err(|error| AppError::session_command_failed(error.to_string())),
            SessionBackend::LocalPty { .. } => Err(AppError::local_pty_unsupported()),
            SessionBackend::Serial { .. } => Err(AppError::serial_unsupported()),
            SessionBackend::Mock { .. } => Err(AppError::invalid_session_operation()),
        }
    }

    pub fn resize(&self, session_id: &str, columns: u16, rows: u16) -> Result<(), AppError> {
        if columns == 0 || rows == 0 {
            return Err(AppError::validation("终端尺寸必须大于 0"));
        }
        let sessions = self
            .sessions
            .lock()
            .map_err(|_| AppError::session_registry_unavailable())?;
        let entry = sessions
            .get(session_id)
            .ok_or_else(|| AppError::session_not_found(session_id))?;
        match &entry.backend {
            SessionBackend::Ssh { commands } => {
                commands
                    .try_send(SessionCommand::Resize { columns, rows })
                    .map_err(|error| AppError::session_command_failed(error.to_string()))?;
            }
            SessionBackend::LocalPty { commands } => {
                commands
                    .try_send(LocalPtyCommand::Resize { columns, rows })
                    .map_err(|error| {
                        AppError::local_pty(
                            "LOCAL-PTY-IO-FAILED",
                            "无法调整本地终端尺寸",
                            error.to_string(),
                            true,
                        )
                    })?;
            }
            SessionBackend::Mock { .. } => {}
            SessionBackend::Serial { .. } => {}
        }
        Ok(())
    }

    pub async fn list_remote_directory(
        &self,
        session_id: &str,
        path: String,
        cursor: Option<String>,
    ) -> Result<RemoteDirectoryListing, AppError> {
        let commands = self.ssh_commands(session_id)?;
        let (response, receiver) = oneshot::channel();
        commands
            .send(SessionCommand::ListRemoteDirectory {
                path,
                cursor,
                response,
            })
            .await
            .map_err(|error| AppError::session_command_failed(error.to_string()))?;
        receiver
            .await
            .map_err(|error| AppError::session_command_failed(error.to_string()))?
    }

    pub async fn create_remote_directory(
        &self,
        session_id: &str,
        parent_path: String,
        name: String,
    ) -> Result<(), AppError> {
        let commands = self.ssh_commands(session_id)?;
        let (response, receiver) = oneshot::channel();
        commands
            .send(SessionCommand::CreateRemoteDirectory {
                parent_path,
                name,
                response,
            })
            .await
            .map_err(|error| AppError::session_command_failed(error.to_string()))?;
        receiver
            .await
            .map_err(|error| AppError::session_command_failed(error.to_string()))?
    }

    pub async fn rename_remote_entry(
        &self,
        session_id: &str,
        path: String,
        new_name: String,
    ) -> Result<(), AppError> {
        let commands = self.ssh_commands(session_id)?;
        let (response, receiver) = oneshot::channel();
        commands
            .send(SessionCommand::RenameRemoteEntry {
                path,
                new_name,
                response,
            })
            .await
            .map_err(|error| AppError::session_command_failed(error.to_string()))?;
        receiver
            .await
            .map_err(|error| AppError::session_command_failed(error.to_string()))?
    }

    pub async fn delete_remote_entries(
        &self,
        session_id: &str,
        paths: Vec<String>,
        recursive: bool,
    ) -> Result<(), AppError> {
        let commands = self.ssh_commands(session_id)?;
        let (response, receiver) = oneshot::channel();
        commands
            .send(SessionCommand::DeleteRemoteEntry {
                paths,
                recursive,
                response,
            })
            .await
            .map_err(|error| AppError::session_command_failed(error.to_string()))?;
        receiver
            .await
            .map_err(|error| AppError::session_command_failed(error.to_string()))?
    }

    pub async fn change_remote_permissions(
        &self,
        session_id: &str,
        paths: Vec<String>,
        mode: u32,
        recursive: bool,
    ) -> Result<(), AppError> {
        let commands = self.ssh_commands(session_id)?;
        let (response, receiver) = oneshot::channel();
        commands
            .send(SessionCommand::ChangeRemotePermissions {
                paths,
                mode,
                recursive,
                response,
            })
            .await
            .map_err(|error| AppError::session_command_failed(error.to_string()))?;
        receiver
            .await
            .map_err(|error| AppError::session_command_failed(error.to_string()))?
    }

    pub async fn create_remote_symlink(
        &self,
        session_id: &str,
        parent_path: String,
        name: String,
        target_path: String,
    ) -> Result<(), AppError> {
        let commands = self.ssh_commands(session_id)?;
        let (response, receiver) = oneshot::channel();
        commands
            .send(SessionCommand::CreateRemoteSymlink {
                parent_path,
                name,
                target_path,
                response,
            })
            .await
            .map_err(|error| AppError::session_command_failed(error.to_string()))?;
        receiver
            .await
            .map_err(|error| AppError::session_command_failed(error.to_string()))?
    }

    pub async fn change_remote_ownership(
        &self,
        session_id: &str,
        paths: Vec<String>,
        uid: Option<u32>,
        gid: Option<u32>,
        recursive: bool,
    ) -> Result<(), AppError> {
        let commands = self.ssh_commands(session_id)?;
        let (response, receiver) = oneshot::channel();
        commands
            .send(SessionCommand::ChangeRemoteOwnership {
                paths,
                uid,
                gid,
                recursive,
                response,
            })
            .await
            .map_err(|error| AppError::session_command_failed(error.to_string()))?;
        receiver
            .await
            .map_err(|error| AppError::session_command_failed(error.to_string()))?
    }

    pub async fn read_remote_text(
        &self,
        session_id: &str,
        path: String,
    ) -> Result<RemoteTextFile, AppError> {
        let commands = self.ssh_commands(session_id)?;
        let (response, receiver) = oneshot::channel();
        commands
            .send(SessionCommand::ReadRemoteText { path, response })
            .await
            .map_err(|error| AppError::session_command_failed(error.to_string()))?;
        receiver
            .await
            .map_err(|error| AppError::session_command_failed(error.to_string()))?
    }
    pub async fn save_remote_text(
        &self,
        session_id: &str,
        path: String,
        content: String,
        expected_version: String,
        overwrite: bool,
    ) -> Result<RemoteTextFile, AppError> {
        let commands = self.ssh_commands(session_id)?;
        let (response, receiver) = oneshot::channel();
        commands
            .send(SessionCommand::SaveRemoteText {
                path,
                content,
                expected_version,
                overwrite,
                response,
            })
            .await
            .map_err(|error| AppError::session_command_failed(error.to_string()))?;
        receiver
            .await
            .map_err(|error| AppError::session_command_failed(error.to_string()))?
    }
    pub async fn collect_metrics(
        &self,
        session_id: &str,
    ) -> Result<ServerMetricsSnapshot, AppError> {
        let commands = self.ssh_commands(session_id)?;
        let (response, receiver) = oneshot::channel();
        commands
            .send(SessionCommand::CollectMetrics { response })
            .await
            .map_err(|error| AppError::session_command_failed(error.to_string()))?;
        receiver
            .await
            .map_err(|error| AppError::session_command_failed(error.to_string()))?
    }

    pub async fn list_remote_processes(
        &self,
        session_id: &str,
        limit: u16,
    ) -> Result<RemoteProcessList, AppError> {
        let commands = self.ssh_commands(session_id)?;
        let (response, receiver) = oneshot::channel();
        commands
            .send(SessionCommand::ListRemoteProcesses { limit, response })
            .await
            .map_err(|error| AppError::session_command_failed(error.to_string()))?;
        receiver
            .await
            .map_err(|error| AppError::session_command_failed(error.to_string()))?
    }

    pub async fn signal_remote_process(
        &self,
        session_id: &str,
        pid: u32,
        signal: ProcessSignal,
    ) -> Result<(), AppError> {
        let commands = self.ssh_commands(session_id)?;
        let (response, receiver) = oneshot::channel();
        commands
            .send(SessionCommand::SignalRemoteProcess {
                pid,
                signal,
                response,
            })
            .await
            .map_err(|error| AppError::session_command_failed(error.to_string()))?;
        receiver
            .await
            .map_err(|error| AppError::session_command_failed(error.to_string()))?
    }

    pub async fn exec_remote_command(
        &self,
        session_id: &str,
        command: String,
        timeout: Duration,
        max_output_bytes: usize,
        cancel: oneshot::Receiver<()>,
    ) -> Result<RemoteExecHostResult, AppError> {
        let commands = self.ssh_commands(session_id)?;
        let (response, receiver) = oneshot::channel();
        commands
            .send(SessionCommand::ExecCommand {
                command,
                timeout,
                max_output_bytes,
                cancel,
                response,
            })
            .await
            .map_err(|error| AppError::session_command_failed(error.to_string()))?;
        receiver
            .await
            .map_err(|error| AppError::session_command_failed(error.to_string()))?
    }

    pub async fn start_transfer(
        &self,
        session_id: &str,
        direction: TransferDirection,
        sources: Vec<String>,
        target_directory: String,
        conflict_policy: TransferConflictPolicy,
        bandwidth_limit_kbps: u64,
    ) -> Result<TransferTask, AppError> {
        let commands = self.ssh_commands(session_id)?;
        let (response, receiver) = oneshot::channel();
        commands
            .send(SessionCommand::StartTransfer {
                direction,
                sources,
                target_directory,
                conflict_policy,
                bandwidth_limit_kbps,
                response,
            })
            .await
            .map_err(|error| AppError::session_command_failed(error.to_string()))?;
        receiver
            .await
            .map_err(|error| AppError::session_command_failed(error.to_string()))?
    }

    pub fn pause_transfer(&self, session_id: &str, task_id: String) -> Result<(), AppError> {
        self.send(session_id, SessionCommand::PauseTransfer { task_id })
    }

    pub fn resume_transfer(&self, session_id: &str, task_id: String) -> Result<(), AppError> {
        self.send(session_id, SessionCommand::ResumeTransfer { task_id })
    }

    pub fn pause_all_transfers(&self, session_id: &str) -> Result<(), AppError> {
        self.send(session_id, SessionCommand::PauseAllTransfers)
    }

    pub fn resume_all_transfers(&self, session_id: &str) -> Result<(), AppError> {
        self.send(session_id, SessionCommand::ResumeAllTransfers)
    }

    pub fn set_transfer_bandwidth_limit(
        &self,
        session_id: &str,
        task_id: String,
        bandwidth_limit_kbps: u64,
    ) -> Result<(), AppError> {
        self.send(
            session_id,
            SessionCommand::SetTransferBandwidthLimit {
                task_id,
                bandwidth_limit_kbps,
            },
        )
    }

    pub fn cancel_transfer(&self, session_id: &str, task_id: String) -> Result<(), AppError> {
        self.send(session_id, SessionCommand::CancelTransfer { task_id })
    }

    pub async fn start_tunnel(
        &self,
        session_id: &str,
        profile: TunnelProfile,
    ) -> Result<TunnelRuntimeState, AppError> {
        let commands = self.ssh_commands(session_id)?;
        let (response, receiver) = oneshot::channel();
        commands
            .send(SessionCommand::StartTunnel { profile, response })
            .await
            .map_err(|error| AppError::session_command_failed(error.to_string()))?;
        receiver
            .await
            .map_err(|error| AppError::session_command_failed(error.to_string()))?
    }

    pub async fn deploy_public_key(
        &self,
        session_id: &str,
        public_key_line: String,
        fingerprint_sha256: String,
    ) -> Result<DeployPublicKeyResult, AppError> {
        let commands = self.ssh_commands(session_id)?;
        let (response, receiver) = oneshot::channel();
        commands
            .send(SessionCommand::DeployPublicKey {
                public_key_line,
                fingerprint_sha256,
                response,
            })
            .await
            .map_err(|error| AppError::session_command_failed(error.to_string()))?;
        receiver
            .await
            .map_err(|error| AppError::session_command_failed(error.to_string()))?
    }

    fn ssh_commands(&self, session_id: &str) -> Result<mpsc::Sender<SessionCommand>, AppError> {
        let sessions = self
            .sessions
            .lock()
            .map_err(|_| AppError::session_registry_unavailable())?;
        let entry = sessions
            .get(session_id)
            .ok_or_else(|| AppError::session_not_found(session_id))?;
        match &entry.backend {
            SessionBackend::Ssh { commands } => Ok(commands.clone()),
            SessionBackend::LocalPty { .. } => Err(AppError::local_pty_unsupported()),
            SessionBackend::Serial { .. } => Err(AppError::serial_unsupported()),
            SessionBackend::Mock { .. } => Err(AppError::invalid_session_operation()),
        }
    }

    pub fn close(&self, session_id: &str) -> Result<(), AppError> {
        let mut sessions = self
            .sessions
            .lock()
            .map_err(|_| AppError::session_registry_unavailable())?;
        let session = sessions
            .remove(session_id)
            .ok_or_else(|| AppError::session_not_found(session_id))?;
        match session.backend {
            SessionBackend::Mock { cancellation } => {
                let _ = cancellation.send(());
            }
            SessionBackend::Ssh { commands } => {
                let _ = commands.try_send(SessionCommand::Close);
            }
            SessionBackend::LocalPty { commands } => {
                let _ = commands.try_send(LocalPtyCommand::Close);
            }
            SessionBackend::Serial { commands } => {
                let _ = commands.try_send(crate::serial::SerialCommand::Close);
            }
        }
        Ok(())
    }

    pub fn remove_finished(&self, session_id: &str) -> Result<(), AppError> {
        self.sessions
            .lock()
            .map_err(|_| AppError::session_registry_unavailable())?
            .remove(session_id);
        Ok(())
    }

    pub async fn close_all_bounded(&self, timeout: Duration) -> Result<bool, AppError> {
        let completions = {
            let mut sessions = self
                .sessions
                .lock()
                .map_err(|_| AppError::session_registry_unavailable())?;
            let mut completions = Vec::with_capacity(sessions.len());
            for (_, session) in sessions.drain() {
                match session.backend {
                    SessionBackend::Mock { cancellation } => {
                        let _ = cancellation.send(());
                    }
                    SessionBackend::Ssh { commands } => {
                        let _ = commands.try_send(SessionCommand::Close);
                    }
                    SessionBackend::LocalPty { commands } => {
                        let _ = commands.try_send(LocalPtyCommand::Close);
                    }
                    SessionBackend::Serial { commands } => {
                        let _ = commands.try_send(crate::serial::SerialCommand::Close);
                    }
                }
                completions.push(session.completion);
            }
            completions
        };
        Ok(time::timeout(timeout, async move {
            for completion in completions {
                let _ = completion.await;
            }
        })
        .await
        .is_ok())
    }

    pub fn size(&self) -> Result<usize, AppError> {
        self.sessions
            .lock()
            .map(|sessions| sessions.len())
            .map_err(|_| AppError::session_registry_unavailable())
    }
}

#[derive(Default)]
pub struct OperationRegistry {
    operations: Mutex<HashMap<String, oneshot::Sender<()>>>,
}

impl OperationRegistry {
    pub fn register(&self, operation_id: String) -> Result<oneshot::Receiver<()>, AppError> {
        let (sender, receiver) = oneshot::channel();
        self.operations
            .lock()
            .map_err(|_| AppError::operation_registry_unavailable())?
            .insert(operation_id, sender);
        Ok(receiver)
    }

    pub fn finish(&self, operation_id: &str) -> Result<(), AppError> {
        self.operations
            .lock()
            .map_err(|_| AppError::operation_registry_unavailable())?
            .remove(operation_id);
        Ok(())
    }

    pub fn cancel(&self, operation_id: &str) -> Result<(), AppError> {
        if let Some(sender) = self
            .operations
            .lock()
            .map_err(|_| AppError::operation_registry_unavailable())?
            .remove(operation_id)
        {
            let _ = sender.send(());
        }
        Ok(())
    }

    pub fn cancel_all(&self) -> Result<(), AppError> {
        let mut operations = self
            .operations
            .lock()
            .map_err(|_| AppError::operation_registry_unavailable())?;
        for (_, sender) in operations.drain() {
            let _ = sender.send(());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{Duration, OperationRegistry, SessionRegistry};

    #[test]
    fn mock_session_lifecycle_removes_entries() {
        let registry = SessionRegistry::default();
        let (sender, _receiver) = tokio::sync::oneshot::channel();
        let (_completion, completion_receiver) = tokio::sync::oneshot::channel();
        registry
            .insert_mock("session-1".to_owned(), sender, completion_receiver)
            .unwrap();
        assert!(registry.contains("session-1").unwrap());

        registry.close("session-1").unwrap();
        assert_eq!(registry.size().unwrap(), 0);
    }

    #[tokio::test]
    async fn close_all_clears_every_session() {
        let registry = SessionRegistry::default();
        let mut completions = Vec::new();
        for index in 0..3 {
            let (sender, _receiver) = tokio::sync::oneshot::channel();
            let (completion, completion_receiver) = tokio::sync::oneshot::channel();
            registry
                .insert_mock(format!("session-{index}"), sender, completion_receiver)
                .unwrap();
            completions.push(completion);
        }

        for completion in completions {
            completion.send(()).unwrap();
        }
        assert!(registry
            .close_all_bounded(Duration::from_secs(1))
            .await
            .unwrap());
        assert_eq!(registry.size().unwrap(), 0);
    }

    #[tokio::test]
    async fn close_all_stops_waiting_at_the_deadline() {
        let registry = SessionRegistry::default();
        let (sender, _receiver) = tokio::sync::oneshot::channel();
        let (_completion, completion_receiver) = tokio::sync::oneshot::channel::<()>();
        registry
            .insert_mock("session-1".to_owned(), sender, completion_receiver)
            .unwrap();

        assert!(!registry
            .close_all_bounded(Duration::from_millis(10))
            .await
            .unwrap());
        assert_eq!(registry.size().unwrap(), 0);
    }

    #[test]
    fn duplicate_session_id_is_rejected() {
        let registry = SessionRegistry::default();
        let (first, _receiver) = tokio::sync::oneshot::channel();
        let (second, _receiver) = tokio::sync::oneshot::channel();
        let (_first_completion, first_receiver) = tokio::sync::oneshot::channel();
        let (_second_completion, second_receiver) = tokio::sync::oneshot::channel();
        registry
            .insert_mock("session-1".to_owned(), first, first_receiver)
            .unwrap();

        let error = registry
            .insert_mock("session-1".to_owned(), second, second_receiver)
            .unwrap_err();

        assert_eq!(error.code, "SESSION-ALREADY-ACTIVE");
        assert_eq!(registry.size().unwrap(), 1);
    }

    #[test]
    fn operation_can_be_cancelled() {
        let registry = OperationRegistry::default();
        let receiver = registry.register("operation-1".to_owned()).unwrap();
        registry.cancel("operation-1").unwrap();
        assert!(receiver.blocking_recv().is_ok());
    }

    #[tokio::test]
    async fn local_pty_session_supports_write_resize_close_and_rejects_ssh_operations() {
        use super::LocalPtyCommand;
        use crate::models::{
            TransferConflictPolicy, TransferDirection, TunnelKind, TunnelProfile, TunnelStartPolicy,
        };

        let registry = SessionRegistry::default();
        let (tx, mut rx) = tokio::sync::mpsc::channel(8);
        let (completion_tx, completion_rx) = tokio::sync::oneshot::channel();
        registry
            .insert_local_pty("local-1".to_owned(), tx, completion_rx)
            .unwrap();

        registry
            .write_data("local-1", b"echo hi\r".to_vec())
            .unwrap();
        match rx.recv().await.unwrap() {
            LocalPtyCommand::Data(data) => assert_eq!(data, b"echo hi\r"),
            other => panic!("unexpected command: {other:?}"),
        }

        registry.resize("local-1", 120, 40).unwrap();
        match rx.recv().await.unwrap() {
            LocalPtyCommand::Resize { columns, rows } => {
                assert_eq!((columns, rows), (120, 40));
            }
            other => panic!("unexpected command: {other:?}"),
        }

        assert_eq!(
            registry
                .list_remote_directory("local-1", ".".to_owned(), None)
                .await
                .unwrap_err()
                .code,
            "LOCAL-PTY-UNSUPPORTED"
        );
        assert_eq!(
            registry.collect_metrics("local-1").await.unwrap_err().code,
            "LOCAL-PTY-UNSUPPORTED"
        );
        assert_eq!(
            registry
                .start_transfer(
                    "local-1",
                    TransferDirection::Upload,
                    vec!["a.txt".to_owned()],
                    "/tmp".to_owned(),
                    TransferConflictPolicy::Overwrite,
                    0,
                )
                .await
                .unwrap_err()
                .code,
            "LOCAL-PTY-UNSUPPORTED"
        );
        assert_eq!(
            registry
                .cancel_transfer("local-1", "task-1".to_owned())
                .unwrap_err()
                .code,
            "LOCAL-PTY-UNSUPPORTED"
        );
        assert_eq!(
            registry
                .start_tunnel(
                    "local-1",
                    TunnelProfile {
                        id: "t1".to_owned(),
                        name: "t1".to_owned(),
                        connection_id: "c1".to_owned(),
                        kind: TunnelKind::Local,
                        bind_host: "127.0.0.1".to_owned(),
                        bind_port: 8080,
                        target_host: Some("127.0.0.1".to_owned()),
                        target_port: Some(80),
                        start_policy: TunnelStartPolicy::Manual,
                        created_at: String::new(),
                        updated_at: String::new(),
                    },
                )
                .await
                .unwrap_err()
                .code,
            "LOCAL-PTY-UNSUPPORTED"
        );

        registry.close("local-1").unwrap();
        assert!(matches!(rx.recv().await.unwrap(), LocalPtyCommand::Close));
        assert_eq!(registry.size().unwrap(), 0);

        let (tx2, mut rx2) = tokio::sync::mpsc::channel(8);
        let (completion_tx2, completion_rx2) = tokio::sync::oneshot::channel();
        registry
            .insert_local_pty("local-2".to_owned(), tx2, completion_rx2)
            .unwrap();
        drop(completion_tx);
        let closer = tokio::spawn(async move {
            if matches!(rx2.recv().await, Some(LocalPtyCommand::Close)) {
                let _ = completion_tx2.send(());
            }
        });
        assert!(registry
            .close_all_bounded(Duration::from_secs(1))
            .await
            .unwrap());
        closer.await.unwrap();
    }

    #[tokio::test]
    async fn serial_session_supports_write_resize_noop_close_and_rejects_ssh_operations() {
        use crate::serial::SerialCommand;

        let registry = SessionRegistry::default();
        let (tx, mut rx) = tokio::sync::mpsc::channel(8);
        let (completion_tx, completion_rx) = tokio::sync::oneshot::channel();
        registry
            .insert_serial("serial-1".to_owned(), tx, completion_rx)
            .unwrap();

        registry.write_data("serial-1", b"AT\r".to_vec()).unwrap();
        match rx.recv().await.unwrap() {
            SerialCommand::Data(data) => assert_eq!(data, b"AT\r"),
            other => panic!("unexpected command: {other:?}"),
        }

        registry.resize("serial-1", 80, 24).unwrap();
        assert_eq!(
            registry
                .list_remote_directory("serial-1", ".".to_owned(), None)
                .await
                .unwrap_err()
                .code,
            "SERIAL-UNSUPPORTED"
        );
        assert_eq!(
            registry.collect_metrics("serial-1").await.unwrap_err().code,
            "SERIAL-UNSUPPORTED"
        );

        let closer = tokio::spawn(async move {
            if matches!(rx.recv().await, Some(SerialCommand::Close)) {
                let _ = completion_tx.send(());
            }
        });
        assert!(registry
            .close_all_bounded(Duration::from_secs(1))
            .await
            .unwrap());
        closer.await.unwrap();
    }
}
