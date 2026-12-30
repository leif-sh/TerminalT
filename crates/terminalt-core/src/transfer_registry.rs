use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use chrono::Utc;
use serde::{Deserialize, Serialize};
use tokio::sync::{oneshot, watch, Notify};
use uuid::Uuid;

use crate::{
    assets::atomic_write,
    error::AppError,
    models::{
        SaveSftpBookmarkRequest, SftpBookmark, TransferConflictAction, TransferConflictResponse,
        TransferStatus, TransferTask,
    },
};

const TRANSFER_SCHEMA: u32 = 1;
const BOOKMARK_SCHEMA: u32 = 1;
const MAX_HISTORY: usize = 100;
const MAX_BOOKMARKS: usize = 200;
const MAX_DOCUMENT_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct TransferDocument {
    schema_version: u32,
    tasks: Vec<TransferTask>,
}

pub struct TransferRegistry {
    tasks: Mutex<HashMap<String, TransferTask>>,
    persist: watch::Sender<Vec<TransferTask>>,
}

impl TransferRegistry {
    pub fn new(path: PathBuf) -> Self {
        Self::new_with_handle(path, &tokio::runtime::Handle::current())
    }

    pub fn new_with_handle(path: PathBuf, handle: &tokio::runtime::Handle) -> Self {
        let initial = load_history(&path);
        let tasks = initial
            .iter()
            .cloned()
            .map(|task| (task.id.clone(), task))
            .collect();
        let (persist, mut receiver) = watch::channel(initial);
        let blocking_handle = handle.clone();
        handle.spawn(async move {
            while receiver.changed().await.is_ok() {
                let snapshot = receiver.borrow_and_update().clone();
                let path = path.clone();
                let result = blocking_handle
                    .spawn_blocking(move || persist_history(&path, snapshot))
                    .await;
                match result {
                    Ok(Ok(())) => {}
                    Ok(Err(error)) => log::error!("{}: {}", error.code, error.message),
                    Err(error) => log::error!("transfer history writer failed: {error}"),
                }
            }
        });
        Self {
            tasks: Mutex::new(tasks),
            persist,
        }
    }

    pub fn record(&self, task: TransferTask, persist: bool) -> Result<(), AppError> {
        let snapshot = {
            let mut tasks = self.lock()?;
            tasks.insert(task.id.clone(), task);
            trim_history(&mut tasks);
            tasks.values().cloned().collect::<Vec<_>>()
        };
        if persist {
            self.persist.send_replace(snapshot);
        }
        Ok(())
    }

    pub fn list(&self, session_id: &str) -> Result<Vec<TransferTask>, AppError> {
        let mut tasks = self
            .lock()?
            .values()
            .filter(|task| task.session_id == session_id)
            .cloned()
            .collect::<Vec<_>>();
        tasks.sort_by(|left, right| right.created_at.cmp(&left.created_at));
        Ok(tasks)
    }

    pub fn clear_finished(&self, session_id: &str) -> Result<(), AppError> {
        let snapshot = {
            let mut tasks = self.lock()?;
            tasks.retain(|_, task| task.session_id != session_id || is_active_status(task.status));
            tasks.values().cloned().collect::<Vec<_>>()
        };
        self.persist.send_replace(snapshot);
        Ok(())
    }

    pub fn active_count(&self) -> Result<usize, AppError> {
        Ok(self
            .lock()?
            .values()
            .filter(|task| is_active_status(task.status))
            .count())
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, HashMap<String, TransferTask>>, AppError> {
        self.tasks.lock().map_err(|_| {
            AppError::sftp(
                "TRANSFER-REGISTRY-UNAVAILABLE",
                "传输队列暂时不可用",
                "transfer registry lock was poisoned",
            )
        })
    }
}

pub fn is_active_status(status: TransferStatus) -> bool {
    matches!(
        status,
        TransferStatus::Queued
            | TransferStatus::Scanning
            | TransferStatus::Running
            | TransferStatus::Paused
            | TransferStatus::WaitingConflict
    )
}

#[derive(Debug)]
struct LimiterState {
    max: usize,
    active: usize,
}

pub struct TransferLimiter {
    state: Arc<Mutex<LimiterState>>,
    notify: Arc<Notify>,
}

impl Default for TransferLimiter {
    fn default() -> Self {
        Self::new(3)
    }
}

pub struct TransferPermit {
    state: Arc<Mutex<LimiterState>>,
    notify: Arc<Notify>,
}

impl Drop for TransferPermit {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.state.lock() {
            guard.active = guard.active.saturating_sub(1);
        }
        self.notify.notify_one();
    }
}

impl TransferLimiter {
    pub fn new(max: usize) -> Self {
        Self {
            state: Arc::new(Mutex::new(LimiterState {
                max: max.clamp(1, 8),
                active: 0,
            })),
            notify: Arc::new(Notify::new()),
        }
    }

    pub fn set_max_concurrency(&self, max: usize) {
        let clamped = max.clamp(1, 8);
        if let Ok(mut guard) = self.state.lock() {
            guard.max = clamped;
        }
        self.notify.notify_waiters();
    }

    #[cfg(test)]
    pub fn max_concurrency(&self) -> usize {
        self.state.lock().map(|guard| guard.max).unwrap_or(3)
    }

    #[cfg(test)]
    pub fn active_permits(&self) -> usize {
        self.state.lock().map(|guard| guard.active).unwrap_or(0)
    }

    pub async fn acquire(&self) -> Result<TransferPermit, AppError> {
        loop {
            let notified = self.notify.notified();
            {
                let mut guard = self.state.lock().map_err(|_| {
                    AppError::sftp(
                        "TRANSFER-REGISTRY-UNAVAILABLE",
                        "传输并发控制器不可用",
                        "transfer limiter lock was poisoned",
                    )
                })?;
                if guard.active < guard.max {
                    guard.active += 1;
                    return Ok(TransferPermit {
                        state: Arc::clone(&self.state),
                        notify: Arc::clone(&self.notify),
                    });
                }
            }
            notified.await;
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ConflictResolution {
    pub action: TransferConflictAction,
    pub apply_to_all: bool,
}

struct PendingConflict {
    session_id: String,
    task_id: String,
    sender: oneshot::Sender<ConflictResolution>,
}

#[derive(Default)]
pub struct TransferConflictBroker {
    pending: Mutex<HashMap<String, PendingConflict>>,
}

pub struct PendingConflictPrompt<'a> {
    broker: &'a TransferConflictBroker,
    prompt_id: String,
    receiver: oneshot::Receiver<ConflictResolution>,
}

impl TransferConflictBroker {
    pub fn register(
        &self,
        session_id: &str,
        task_id: &str,
    ) -> Result<PendingConflictPrompt<'_>, AppError> {
        let prompt_id = Uuid::new_v4().to_string();
        let (sender, receiver) = oneshot::channel();
        self.pending
            .lock()
            .map_err(|_| conflict_broker_unavailable())?
            .insert(
                prompt_id.clone(),
                PendingConflict {
                    session_id: session_id.to_owned(),
                    task_id: task_id.to_owned(),
                    sender,
                },
            );
        Ok(PendingConflictPrompt {
            broker: self,
            prompt_id,
            receiver,
        })
    }

    pub fn respond(&self, response: TransferConflictResponse) -> Result<(), AppError> {
        let mut pending = self
            .pending
            .lock()
            .map_err(|_| conflict_broker_unavailable())?;
        let entry = pending
            .get(&response.prompt_id)
            .ok_or_else(stale_conflict_prompt)?;
        if entry.task_id != response.task_id {
            return Err(stale_conflict_prompt());
        }
        let entry = pending
            .remove(&response.prompt_id)
            .ok_or_else(stale_conflict_prompt)?;
        entry
            .sender
            .send(ConflictResolution {
                action: response.action,
                apply_to_all: response.apply_to_all,
            })
            .map_err(|_| stale_conflict_prompt())
    }

    pub fn cancel_task(&self, task_id: &str) -> Result<(), AppError> {
        self.pending
            .lock()
            .map_err(|_| conflict_broker_unavailable())?
            .retain(|_, entry| entry.task_id != task_id);
        Ok(())
    }

    pub fn cancel_session(&self, session_id: &str) -> Result<(), AppError> {
        self.pending
            .lock()
            .map_err(|_| conflict_broker_unavailable())?
            .retain(|_, entry| entry.session_id != session_id);
        Ok(())
    }

    pub fn cancel_all(&self) -> Result<(), AppError> {
        self.pending
            .lock()
            .map_err(|_| conflict_broker_unavailable())?
            .clear();
        Ok(())
    }

    fn remove(&self, prompt_id: &str) {
        if let Ok(mut pending) = self.pending.lock() {
            pending.remove(prompt_id);
        }
    }
}

impl PendingConflictPrompt<'_> {
    pub fn prompt_id(&self) -> &str {
        &self.prompt_id
    }

    pub async fn wait(mut self) -> Result<ConflictResolution, AppError> {
        let result = (&mut self.receiver).await.map_err(|_| {
            AppError::sftp_conflict(
                "SFTP-CONFLICT-CANCELLED",
                "传输冲突确认已取消",
                "transfer conflict prompt was cancelled before receiving a response",
                false,
            )
        });
        self.broker.remove(&self.prompt_id);
        result
    }
}

impl Drop for PendingConflictPrompt<'_> {
    fn drop(&mut self) {
        self.broker.remove(&self.prompt_id);
    }
}

fn stale_conflict_prompt() -> AppError {
    AppError::sftp_conflict(
        "SFTP-CONFLICT-STALE",
        "文件冲突确认请求已失效或任务已结束",
        "conflict prompt is missing, expired, or does not match the transfer task",
        false,
    )
}

fn conflict_broker_unavailable() -> AppError {
    AppError::sftp_conflict(
        "SFTP-CONFLICT-UNAVAILABLE",
        "传输冲突确认服务暂时不可用",
        "transfer conflict broker lock was poisoned",
        true,
    )
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct BookmarkDocument {
    schema_version: u32,
    bookmarks: Vec<SftpBookmark>,
}

pub struct SftpBookmarkStore {
    path: PathBuf,
    lock: Mutex<()>,
}

impl SftpBookmarkStore {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            lock: Mutex::new(()),
        }
    }

    pub fn list(&self, connection_id: Option<&str>) -> Result<Vec<SftpBookmark>, AppError> {
        let _guard = self.lock.lock().map_err(|_| {
            AppError::asset_storage("书签服务暂时不可用", "bookmark lock was poisoned")
        })?;
        let mut items = self.load_all_unlocked()?;
        if let Some(target_connection) = connection_id {
            items.retain(|item| {
                item.connection_id.is_none()
                    || item.connection_id.as_deref() == Some(target_connection)
            });
        }
        Ok(items)
    }

    pub fn save(&self, request: SaveSftpBookmarkRequest) -> Result<SftpBookmark, AppError> {
        let label = request.label.trim().to_owned();
        if label.is_empty() || label.chars().count() > 64 || label.contains(['\r', '\n', '\0']) {
            return Err(AppError::validation("书签名称长度必须为 1～64 个字符"));
        }
        let path = request.path.trim().to_owned();
        if !path.starts_with('/') || path.len() > 4096 || path.contains('\0') {
            return Err(AppError::validation("书签路径必须是有效的远端绝对路径"));
        }
        let connection_id = request
            .connection_id
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned);

        let _guard = self.lock.lock().map_err(|_| {
            AppError::asset_storage("书签服务暂时不可用", "bookmark lock was poisoned")
        })?;
        let mut items = self.load_all_unlocked()?;
        if items.len() >= MAX_BOOKMARKS && request.id.is_none() {
            return Err(AppError::validation("最多只能保存 200 个 SFTP 路径书签"));
        }
        let now = Utc::now().to_rfc3339();
        let bookmark = if let Some(id) = request
            .id
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty())
        {
            let existing = items
                .iter()
                .find(|item| item.id == id)
                .ok_or_else(|| AppError::asset_not_found("bookmark", id))?;
            let updated = SftpBookmark {
                id: existing.id.clone(),
                label,
                path,
                connection_id,
                created_at: existing.created_at.clone(),
            };
            items.retain(|item| item.id != id);
            items.insert(0, updated.clone());
            updated
        } else {
            let created = SftpBookmark {
                id: Uuid::new_v4().to_string(),
                label,
                path,
                connection_id,
                created_at: now,
            };
            items.insert(0, created.clone());
            created
        };
        self.persist_all_unlocked(&items)?;
        Ok(bookmark)
    }

    pub fn delete(&self, bookmark_id: &str) -> Result<(), AppError> {
        let _guard = self.lock.lock().map_err(|_| {
            AppError::asset_storage("书签服务暂时不可用", "bookmark lock was poisoned")
        })?;
        let mut items = self.load_all_unlocked()?;
        let before = items.len();
        items.retain(|item| item.id != bookmark_id);
        if items.len() == before {
            return Err(AppError::asset_not_found("bookmark", bookmark_id));
        }
        self.persist_all_unlocked(&items)
    }

    fn load_all_unlocked(&self) -> Result<Vec<SftpBookmark>, AppError> {
        if !self.path.exists() {
            return Ok(Vec::new());
        }
        let metadata = fs::metadata(&self.path)
            .map_err(|error| AppError::asset_storage("无法读取书签文件信息", error.to_string()))?;
        if metadata.len() > MAX_DOCUMENT_BYTES {
            return Err(AppError::asset_storage(
                "书签文件超过大小限制",
                "sftp-bookmarks.json exceeds 2 MiB",
            ));
        }
        let bytes = fs::read(&self.path)
            .map_err(|error| AppError::asset_storage("无法读取书签文件", error.to_string()))?;
        let document = serde_json::from_slice::<BookmarkDocument>(&bytes)
            .map_err(|error| AppError::asset_storage("书签文件已损坏", error.to_string()))?;
        if document.schema_version != BOOKMARK_SCHEMA {
            return Err(AppError::asset_storage(
                "书签文件版本不受支持",
                format!("schema_version={}", document.schema_version),
            ));
        }
        Ok(document.bookmarks)
    }

    fn persist_all_unlocked(&self, bookmarks: &[SftpBookmark]) -> Result<(), AppError> {
        let bytes = serde_json::to_vec_pretty(&BookmarkDocument {
            schema_version: BOOKMARK_SCHEMA,
            bookmarks: bookmarks.to_vec(),
        })
        .map_err(|error| AppError::asset_storage("无法序列化书签", error.to_string()))?;
        atomic_write(&self.path, &bytes)
    }
}

fn load_history(path: &Path) -> Vec<TransferTask> {
    let Ok(metadata) = fs::metadata(path) else {
        return Vec::new();
    };
    if metadata.len() > MAX_DOCUMENT_BYTES {
        log::warn!("transfer history exceeds size limit and was ignored");
        return Vec::new();
    }
    let Ok(bytes) = fs::read(path) else {
        return Vec::new();
    };
    let Ok(mut document) = serde_json::from_slice::<TransferDocument>(&bytes) else {
        log::warn!("transfer history is invalid and was ignored");
        return Vec::new();
    };
    if document.schema_version != TRANSFER_SCHEMA {
        log::warn!("unsupported transfer history schema was ignored");
        return Vec::new();
    }
    for task in &mut document.tasks {
        if is_active_status(task.status) {
            task.status = TransferStatus::Failed;
            task.resumable = false;
            task.error = Some("应用已退出，请重新连接后重试".to_owned());
        }
    }
    document.tasks.truncate(MAX_HISTORY);
    document.tasks
}

fn persist_history(path: &Path, mut tasks: Vec<TransferTask>) -> Result<(), AppError> {
    tasks.sort_by(|left, right| right.created_at.cmp(&left.created_at));
    tasks.truncate(MAX_HISTORY);
    let bytes = serde_json::to_vec_pretty(&TransferDocument {
        schema_version: TRANSFER_SCHEMA,
        tasks,
    })
    .map_err(|error| AppError::storage("无法序列化传输历史", error.to_string()))?;
    atomic_write(path, &bytes)
}

fn trim_history(tasks: &mut HashMap<String, TransferTask>) {
    if tasks.len() <= MAX_HISTORY {
        return;
    }
    let mut oldest = tasks
        .values()
        .map(|task| (task.created_at.clone(), task.id.clone()))
        .collect::<Vec<_>>();
    oldest.sort();
    for (_, id) in oldest.into_iter().take(tasks.len() - MAX_HISTORY) {
        tasks.remove(&id);
    }
}

#[cfg(test)]
mod tests {
    use super::{
        load_history, persist_history, SftpBookmarkStore, TransferConflictBroker, TransferLimiter,
    };
    use crate::models::{
        SaveSftpBookmarkRequest, TransferConflictAction, TransferConflictPolicy,
        TransferConflictResponse, TransferDirection, TransferStatus, TransferTask,
    };

    fn task(status: TransferStatus) -> TransferTask {
        TransferTask {
            id: "00000000-0000-4000-8000-000000000001".to_owned(),
            created_at: "2026-08-21T00:00:00Z".to_owned(),
            session_id: "session".to_owned(),
            file_name: "folder".to_owned(),
            direction: TransferDirection::Upload,
            source: "C:/folder".to_owned(),
            target: "/tmp/folder".to_owned(),
            sources: vec!["C:/folder".to_owned()],
            target_directory: "/tmp".to_owned(),
            conflict_policy: TransferConflictPolicy::Ask,
            transferred_bytes: 0,
            total_bytes: Some(0),
            total_files: 0,
            total_directories: 1,
            completed_files: 0,
            completed_directories: 0,
            skipped_files: 0,
            bytes_per_second: 0,
            current_path: None,
            elapsed_seconds: 0,
            bandwidth_limit_kbps: 0,
            resumable: false,
            status,
            error: None,
            errors: Vec::new(),
        }
    }

    #[test]
    fn active_and_paused_jobs_load_as_retryable_failures() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("transfers.json");
        persist_history(
            &path,
            vec![
                task(TransferStatus::Running),
                TransferTask {
                    id: "00000000-0000-4000-8000-000000000002".to_owned(),
                    ..task(TransferStatus::Paused)
                },
            ],
        )
        .unwrap();
        let loaded = load_history(&path);
        assert_eq!(loaded.len(), 2);
        assert!(loaded
            .iter()
            .all(|item| matches!(item.status, TransferStatus::Failed)));
        assert!(loaded
            .iter()
            .all(|item| item.error.as_deref().unwrap().contains("重试")));
    }

    #[tokio::test]
    async fn limiter_enforces_and_resizes_concurrency() {
        let limiter = TransferLimiter::new(2);
        let p1 = limiter.acquire().await.unwrap();
        let p2 = limiter.acquire().await.unwrap();
        assert_eq!(limiter.active_permits(), 2);

        let waiting = tokio::spawn({
            let state = std::sync::Arc::clone(&limiter.state);
            let notify = std::sync::Arc::clone(&limiter.notify);
            async move {
                let proxy = TransferLimiter { state, notify };
                let _p3 = proxy.acquire().await.unwrap();
            }
        });
        tokio::task::yield_now().await;
        assert!(!waiting.is_finished());

        limiter.set_max_concurrency(3);
        assert_eq!(limiter.max_concurrency(), 3);
        waiting.await.unwrap();
        drop(p1);
        drop(p2);
        assert_eq!(limiter.active_permits(), 0);
    }

    #[tokio::test]
    async fn conflict_broker_isolates_mismatched_tasks_and_cancels() {
        let broker = TransferConflictBroker::default();
        let pending = broker.register("sess-1", "task-1").unwrap();
        let prompt_id = pending.prompt_id().to_owned();

        let err = broker
            .respond(TransferConflictResponse {
                prompt_id: prompt_id.clone(),
                task_id: "other-task".to_owned(),
                action: TransferConflictAction::Overwrite,
                apply_to_all: false,
            })
            .unwrap_err();
        assert_eq!(err.code, "SFTP-CONFLICT-STALE");

        broker
            .respond(TransferConflictResponse {
                prompt_id,
                task_id: "task-1".to_owned(),
                action: TransferConflictAction::Rename,
                apply_to_all: true,
            })
            .unwrap();
        let resolution = pending.wait().await.unwrap();
        assert_eq!(resolution.action, TransferConflictAction::Rename);
        assert!(resolution.apply_to_all);

        let pending2 = broker.register("sess-1", "task-2").unwrap();
        broker.cancel_session("sess-1").unwrap();
        assert_eq!(
            pending2.wait().await.unwrap_err().code,
            "SFTP-CONFLICT-CANCELLED"
        );
    }

    #[test]
    fn bookmark_store_validates_and_filters_by_connection() {
        let directory = tempfile::tempdir().unwrap();
        let store = SftpBookmarkStore::new(directory.path().join("sftp-bookmarks.json"));

        assert!(store
            .save(SaveSftpBookmarkRequest {
                id: None,
                label: "bad".to_owned(),
                path: "relative/path".to_owned(),
                connection_id: None,
            })
            .is_err());

        let global = store
            .save(SaveSftpBookmarkRequest {
                id: None,
                label: "根目录".to_owned(),
                path: "/var/log".to_owned(),
                connection_id: None,
            })
            .unwrap();
        let conn1 = store
            .save(SaveSftpBookmarkRequest {
                id: None,
                label: "应用".to_owned(),
                path: "/srv/app".to_owned(),
                connection_id: Some("conn-1".to_owned()),
            })
            .unwrap();
        let _conn2 = store
            .save(SaveSftpBookmarkRequest {
                id: None,
                label: "其它".to_owned(),
                path: "/opt".to_owned(),
                connection_id: Some("conn-2".to_owned()),
            })
            .unwrap();

        let for_conn1 = store.list(Some("conn-1")).unwrap();
        assert_eq!(for_conn1.len(), 2);
        assert!(for_conn1.iter().any(|b| b.id == global.id));
        assert!(for_conn1.iter().any(|b| b.id == conn1.id));

        store.delete(&conn1.id).unwrap();
        assert_eq!(store.list(Some("conn-1")).unwrap().len(), 1);
    }
}
