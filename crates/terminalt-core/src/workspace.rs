use std::{fs, path::PathBuf, sync::Mutex};

use serde::{Deserialize, Serialize};

use crate::{assets::atomic_write, error::AppError, models::SessionBackendKind};

const SCHEMA_VERSION: u16 = 2;
const MAX_PANES: usize = 10;
const MAX_TABS: usize = 64;
const MAX_RECENTLY_CLOSED: usize = 8;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReconnectPolicy {
    enabled: bool,
    max_attempts: u8,
    base_delay_seconds: u8,
}

impl Default for ReconnectPolicy {
    fn default() -> Self {
        Self {
            enabled: false,
            max_attempts: 3,
            base_delay_seconds: 2,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestorableSessionRef {
    #[serde(default)]
    backend_type: SessionBackendKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    connection_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    local_profile_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    serial_profile_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<String>,
    #[serde(default)]
    reconnect: ReconnectPolicy,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum PaneNode {
    #[serde(rename = "leaf")]
    Leaf {
        id: String,
        #[serde(
            rename = "sessionRef",
            alias = "session_ref",
            skip_serializing_if = "Option::is_none"
        )]
        session_ref: Option<RestorableSessionRef>,
    },
    #[serde(rename = "split")]
    Split {
        id: String,
        direction: SplitDirection,
        ratio: f32,
        children: Box<[PaneNode; 2]>,
    },
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SplitDirection {
    Horizontal,
    Vertical,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceTab {
    id: String,
    title: String,
    root: PaneNode,
    active_pane_id: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceSnapshot {
    schema_version: u16,
    tabs: Vec<WorkspaceTab>,
    #[serde(skip_serializing_if = "Option::is_none")]
    active_tab_id: Option<String>,
    recently_closed: Vec<WorkspaceTab>,
}

impl Default for WorkspaceSnapshot {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            tabs: Vec::new(),
            active_tab_id: None,
            recently_closed: Vec::new(),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceLoadResult {
    snapshot: WorkspaceSnapshot,
    warning_code: Option<&'static str>,
}

pub struct WorkspaceStore {
    path: PathBuf,
    lock: Mutex<()>,
}

impl WorkspaceStore {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            lock: Mutex::new(()),
        }
    }

    pub fn load(&self) -> Result<WorkspaceLoadResult, AppError> {
        let _guard = self.lock.lock().map_err(|_| {
            AppError::workspace(
                "WORKSPACE-RESTORE-FAILED",
                "工作区服务暂时不可用",
                "workspace lock poisoned",
                true,
            )
        })?;
        if !self.path.exists() {
            return Ok(WorkspaceLoadResult {
                snapshot: WorkspaceSnapshot::default(),
                warning_code: None,
            });
        }
        let bytes = fs::read(&self.path).map_err(|error| {
            AppError::workspace(
                "WORKSPACE-RESTORE-FAILED",
                "无法读取工作区，已使用空白布局",
                error.to_string(),
                true,
            )
        })?;
        let parsed = serde_json::from_slice::<WorkspaceSnapshot>(&bytes);
        match parsed {
            Ok(mut snapshot) if snapshot.schema_version == 1 => {
                snapshot.schema_version = SCHEMA_VERSION;
                match snapshot.validate() {
                    Ok(()) => {
                        let backup = self.path.with_extension("json.v1.bak");
                        if !backup.exists() {
                            let _ = atomic_write(&backup, &bytes);
                        }
                        if let Ok(migrated) = serde_json::to_vec_pretty(&snapshot) {
                            let _ = atomic_write(&self.path, &migrated);
                        }
                        Ok(WorkspaceLoadResult {
                            snapshot,
                            warning_code: None,
                        })
                    }
                    Err(error) => Ok(self.backup_invalid_workspace(&bytes, &error.message)),
                }
            }
            Ok(snapshot) if snapshot.validate().is_ok() => Ok(WorkspaceLoadResult {
                snapshot,
                warning_code: None,
            }),
            Ok(snapshot) => {
                let error = snapshot
                    .validate()
                    .err()
                    .map(|error| error.message)
                    .unwrap_or_else(|| "unknown workspace validation error".to_owned());
                Ok(self.backup_invalid_workspace(&bytes, &error))
            }
            Err(error) => Ok(self.backup_invalid_workspace(&bytes, &error.to_string())),
        }
    }

    fn backup_invalid_workspace(&self, bytes: &[u8], error: &str) -> WorkspaceLoadResult {
        let backup = self.path.with_extension(format!(
            "invalid-{}.json",
            chrono::Utc::now().format("%Y%m%d%H%M%S")
        ));
        let _ = atomic_write(&backup, bytes);
        log::warn!(
            "WORKSPACE-SCHEMA-INVALID: {error}; backup={}",
            backup.display()
        );
        WorkspaceLoadResult {
            snapshot: WorkspaceSnapshot::default(),
            warning_code: Some("WORKSPACE-SCHEMA-INVALID"),
        }
    }

    pub fn save(&self, snapshot: &WorkspaceSnapshot) -> Result<(), AppError> {
        snapshot.validate()?;
        let _guard = self.lock.lock().map_err(|_| {
            AppError::workspace(
                "WORKSPACE-RESTORE-FAILED",
                "工作区服务暂时不可用",
                "workspace lock poisoned",
                true,
            )
        })?;
        let bytes = serde_json::to_vec_pretty(snapshot).map_err(|error| {
            AppError::workspace(
                "WORKSPACE-SCHEMA-INVALID",
                "无法序列化工作区",
                error.to_string(),
                false,
            )
        })?;
        atomic_write(&self.path, &bytes).map_err(|error| {
            AppError::workspace(
                "WORKSPACE-RESTORE-FAILED",
                "无法保存工作区",
                error.message,
                true,
            )
        })
    }
}

impl WorkspaceSnapshot {
    fn validate(&self) -> Result<(), AppError> {
        if self.schema_version != SCHEMA_VERSION
            || self.tabs.len() > MAX_TABS
            || self.recently_closed.len() > MAX_RECENTLY_CLOSED
        {
            return Err(invalid("unsupported schema or collection limit"));
        }
        for tab in self.tabs.iter().chain(self.recently_closed.iter()) {
            if tab.id.is_empty() || tab.title.chars().count() > 128 || tab.active_pane_id.is_empty()
            {
                return Err(invalid("invalid tab identity or title"));
            }
            let mut pane_ids = Vec::new();
            validate_node(&tab.root, 0, &mut pane_ids)?;
            if pane_ids.len() > MAX_PANES || !pane_ids.contains(&&tab.active_pane_id) {
                return Err(invalid("pane count or active pane is invalid"));
            }
        }
        if self
            .active_tab_id
            .as_ref()
            .is_some_and(|active| !self.tabs.iter().any(|tab| &tab.id == active))
        {
            return Err(invalid("active tab is missing"));
        }
        Ok(())
    }
}

fn validate_node<'a>(
    node: &'a PaneNode,
    depth: usize,
    pane_ids: &mut Vec<&'a String>,
) -> Result<(), AppError> {
    if depth > MAX_PANES {
        return Err(invalid("layout tree is too deep"));
    }
    match node {
        PaneNode::Leaf { id, session_ref } => {
            if id.is_empty() || pane_ids.contains(&id) {
                return Err(invalid("pane id is empty or duplicated"));
            }
            if let Some(reference) = session_ref {
                let valid_identity = match reference.backend_type {
                    SessionBackendKind::Ssh => {
                        reference
                            .connection_id
                            .as_deref()
                            .is_some_and(|value| !value.trim().is_empty())
                            && reference.local_profile_id.is_none()
                            && reference.serial_profile_id.is_none()
                    }
                    SessionBackendKind::LocalPty => {
                        reference.local_profile_id.as_deref().is_some_and(|value| {
                            !value.trim().is_empty() && value.chars().count() <= 128
                        }) && reference.connection_id.is_none()
                            && reference.serial_profile_id.is_none()
                    }
                    SessionBackendKind::Serial => {
                        reference.serial_profile_id.as_deref().is_some_and(|value| {
                            !value.trim().is_empty() && value.chars().count() <= 128
                        }) && reference.connection_id.is_none()
                            && reference.local_profile_id.is_none()
                    }
                };
                if !valid_identity
                    || reference
                        .title
                        .as_ref()
                        .is_some_and(|title| title.chars().count() > 128)
                    || !(1..=10).contains(&reference.reconnect.max_attempts)
                    || !(1..=30).contains(&reference.reconnect.base_delay_seconds)
                {
                    return Err(invalid("restorable reference is invalid"));
                }
            }
            pane_ids.push(id);
        }
        PaneNode::Split {
            id,
            ratio,
            children,
            ..
        } => {
            if id.is_empty() || !(0.2..=0.8).contains(ratio) {
                return Err(invalid("split ratio or id is invalid"));
            }
            validate_node(&children[0], depth + 1, pane_ids)?;
            validate_node(&children[1], depth + 1, pane_ids)?;
        }
    }
    Ok(())
}

fn invalid(details: impl Into<String>) -> AppError {
    AppError::workspace("WORKSPACE-SCHEMA-INVALID", "工作区布局无效", details, false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn corrupt_workspace_is_backed_up_and_downgraded() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("workspace.json");
        fs::write(&path, br#"{"password":"secret","schemaVersion":99}"#).unwrap();
        let loaded = WorkspaceStore::new(path).load().unwrap();
        assert_eq!(loaded.warning_code, Some("WORKSPACE-SCHEMA-INVALID"));
        assert!(loaded.snapshot.tabs.is_empty());
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 2);
    }

    #[test]
    fn rejects_secret_shaped_unknown_fields() {
        let value = serde_json::json!({
            "schemaVersion": 2, "tabs": [], "recentlyClosed": [], "password": "secret"
        });
        let snapshot: WorkspaceSnapshot = serde_json::from_value(value).unwrap();
        let serialized = serde_json::to_string(&snapshot).unwrap();
        assert!(!serialized.contains("secret"));
    }

    #[test]
    fn migrates_v1_workspace_to_v2_and_preserves_backup() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("workspace.json");
        let v1 = serde_json::json!({
            "schemaVersion": 1,
            "activeTabId": "tab-1",
            "tabs": [{
                "id": "tab-1",
                "title": "Prod",
                "activePaneId": "pane-1",
                "root": {
                    "type": "leaf",
                    "id": "pane-1",
                    "sessionRef": {
                        "connectionId": "conn-1",
                        "title": "Prod",
                        "reconnect": { "enabled": true, "maxAttempts": 3, "baseDelaySeconds": 2 }
                    }
                }
            }],
            "recentlyClosed": []
        });
        fs::write(&path, serde_json::to_vec_pretty(&v1).unwrap()).unwrap();

        let loaded = WorkspaceStore::new(path.clone()).load().unwrap();
        assert_eq!(loaded.warning_code, None);
        assert_eq!(loaded.snapshot.schema_version, 2);
        let PaneNode::Leaf { session_ref, .. } = &loaded.snapshot.tabs[0].root else {
            panic!("expected leaf");
        };
        let reference = session_ref.as_ref().unwrap();
        assert_eq!(reference.backend_type, SessionBackendKind::Ssh);
        assert_eq!(reference.connection_id.as_deref(), Some("conn-1"));
        assert!(path.with_extension("json.v1.bak").exists());
    }

    #[test]
    fn validates_mixed_ssh_and_local_pty_workspace_and_rejects_invalid_local_ref() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("workspace.json");
        let store = WorkspaceStore::new(path);
        let mixed: WorkspaceSnapshot = serde_json::from_value(serde_json::json!({
            "schemaVersion": 2,
            "activeTabId": "tab-1",
            "tabs": [{
                "id": "tab-1",
                "title": "Mixed",
                "activePaneId": "pane-local",
                "root": {
                    "type": "split",
                    "id": "split-1",
                    "direction": "horizontal",
                    "ratio": 0.5,
                    "children": [
                        {
                            "type": "leaf",
                            "id": "pane-local",
                            "sessionRef": {
                                "backendType": "localPty",
                                "localProfileId": "detected-pwsh",
                                "title": "PowerShell 7"
                            }
                        },
                        {
                            "type": "leaf",
                            "id": "pane-ssh",
                            "sessionRef": {
                                "backendType": "ssh",
                                "connectionId": "conn-1",
                                "title": "Prod"
                            }
                        }
                    ]
                }
            }],
            "recentlyClosed": []
        }))
        .unwrap();
        store.save(&mixed).unwrap();
        let reloaded = store.load().unwrap();
        assert_eq!(reloaded.warning_code, None);
        assert_eq!(reloaded.snapshot.tabs.len(), 1);

        let invalid_local: WorkspaceSnapshot = serde_json::from_value(serde_json::json!({
            "schemaVersion": 2,
            "tabs": [{
                "id": "tab-1",
                "title": "Bad",
                "activePaneId": "pane-1",
                "root": {
                    "type": "leaf",
                    "id": "pane-1",
                    "sessionRef": {
                        "backendType": "localPty",
                        "connectionId": "conn-1"
                    }
                }
            }],
            "recentlyClosed": []
        }))
        .unwrap();
        assert_eq!(
            store.save(&invalid_local).unwrap_err().code,
            "WORKSPACE-SCHEMA-INVALID"
        );
    }

    #[test]
    fn validates_serial_workspace_ref_and_rejects_mixed_ids() {
        let directory = tempfile::tempdir().unwrap();
        let store = WorkspaceStore::new(directory.path().join("workspace.json"));
        let valid_serial: WorkspaceSnapshot = serde_json::from_value(serde_json::json!({
            "schemaVersion": 2,
            "activeTabId": "tab-1",
            "tabs": [{
                "id": "tab-1",
                "title": "COM3",
                "activePaneId": "pane-1",
                "root": {
                    "type": "leaf",
                    "id": "pane-1",
                    "sessionRef": {
                        "backendType": "serial",
                        "serialProfileId": "serial-profile-1",
                        "title": "COM3 @ 115200"
                    }
                }
            }],
            "recentlyClosed": []
        }))
        .unwrap();
        store.save(&valid_serial).unwrap();
        assert_eq!(store.load().unwrap().snapshot.tabs.len(), 1);

        let invalid_serial: WorkspaceSnapshot = serde_json::from_value(serde_json::json!({
            "schemaVersion": 2,
            "tabs": [{
                "id": "tab-1",
                "title": "BadSerial",
                "activePaneId": "pane-1",
                "root": {
                    "type": "leaf",
                    "id": "pane-1",
                    "sessionRef": {
                        "backendType": "serial",
                        "serialProfileId": "serial-profile-1",
                        "connectionId": "conn-1"
                    }
                }
            }],
            "recentlyClosed": []
        }))
        .unwrap();
        assert_eq!(
            store.save(&invalid_serial).unwrap_err().code,
            "WORKSPACE-SCHEMA-INVALID"
        );
    }
}
