use std::{fs, path::PathBuf, sync::Mutex};

use serde::{Deserialize, Serialize};

use crate::{assets::atomic_write, error::AppError};

const SCHEMA_VERSION: u16 = 1;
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

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestorableSessionRef {
    connection_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<String>,
    reconnect: ReconnectPolicy,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum PaneNode {
    #[serde(rename = "leaf")]
    Leaf {
        id: String,
        #[serde(skip_serializing_if = "Option::is_none")]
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
            Ok(snapshot) if snapshot.validate().is_ok() => Ok(WorkspaceLoadResult {
                snapshot,
                warning_code: None,
            }),
            result => {
                let error = match result {
                    Ok(snapshot) => snapshot
                        .validate()
                        .err()
                        .map(|error| error.message)
                        .unwrap_or_else(|| "unknown workspace validation error".to_owned()),
                    Err(error) => error.to_string(),
                };
                let backup = self.path.with_extension(format!(
                    "invalid-{}.json",
                    chrono::Utc::now().format("%Y%m%d%H%M%S")
                ));
                let _ = atomic_write(&backup, &bytes);
                log::warn!(
                    "WORKSPACE-SCHEMA-INVALID: {error}; backup={}",
                    backup.display()
                );
                Ok(WorkspaceLoadResult {
                    snapshot: WorkspaceSnapshot::default(),
                    warning_code: Some("WORKSPACE-SCHEMA-INVALID"),
                })
            }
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
                if reference.connection_id.is_empty()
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
            "schemaVersion": 1, "tabs": [], "recentlyClosed": [], "password": "secret"
        });
        let snapshot: WorkspaceSnapshot = serde_json::from_value(value).unwrap();
        let serialized = serde_json::to_string(&snapshot).unwrap();
        assert!(!serialized.contains("secret"));
    }
}
