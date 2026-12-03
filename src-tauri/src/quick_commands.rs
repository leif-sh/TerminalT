use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
};

use chrono::Utc;
use serde::{Deserialize, Serialize};

use crate::{assets::atomic_write, error::AppError};

const SCHEMA_VERSION: u16 = 2;
const MAX_COMMANDS: usize = 500;
const MAX_GROUPS: usize = 100;
const MAX_IMPORT_BYTES: usize = 4 * 1024 * 1024;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct QuickCommandParameter {
    pub key: String,
    pub label: String,
    pub required: bool,
    pub secret: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_value: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct QuickCommand {
    pub id: String,
    pub group_id: String,
    pub name: String,
    pub command: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub parameters: Vec<QuickCommandParameter>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub connection_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub connection_group_ids: Vec<String>,
    pub updated_at: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct QuickCommandGroup {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuickCommandSnapshot {
    pub schema_version: u16,
    pub groups: Vec<QuickCommandGroup>,
    pub commands: Vec<QuickCommand>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuickCommandTransferSummary {
    pub groups: usize,
    pub commands: usize,
    pub path: String,
}

impl Default for QuickCommandSnapshot {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            groups: vec![QuickCommandGroup {
                id: "default".to_owned(),
                name: "常用命令".to_owned(),
            }],
            commands: Vec::new(),
        }
    }
}

pub struct QuickCommandStore {
    path: PathBuf,
    lock: Mutex<()>,
}

impl QuickCommandStore {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            lock: Mutex::new(()),
        }
    }

    pub fn load(&self) -> Result<QuickCommandSnapshot, AppError> {
        let _guard = self
            .lock
            .lock()
            .map_err(|_| storage("quick command lock poisoned"))?;
        self.load_unlocked()
    }

    fn load_unlocked(&self) -> Result<QuickCommandSnapshot, AppError> {
        if !self.path.exists() {
            return Ok(QuickCommandSnapshot::default());
        }
        let bytes = fs::read(&self.path).map_err(|error| storage(error.to_string()))?;
        let mut snapshot: QuickCommandSnapshot =
            serde_json::from_slice(&bytes).map_err(|error| {
                AppError::operations(
                    "QUICK-COMMAND-TEMPLATE-INVALID",
                    "快速命令文件已损坏",
                    error.to_string(),
                    false,
                )
            })?;
        normalize_and_validate_loaded(&mut snapshot)?;
        Ok(snapshot)
    }

    pub fn save(
        &self,
        mut snapshot: QuickCommandSnapshot,
    ) -> Result<QuickCommandSnapshot, AppError> {
        snapshot.schema_version = SCHEMA_VERSION;
        for command in &mut snapshot.commands {
            command.updated_at = Utc::now().to_rfc3339();
        }
        validate_snapshot(&snapshot)?;
        let _guard = self
            .lock
            .lock()
            .map_err(|_| storage("quick command lock poisoned"))?;
        let bytes =
            serde_json::to_vec_pretty(&snapshot).map_err(|error| storage(error.to_string()))?;
        atomic_write(&self.path, &bytes).map_err(|error| storage(error.message))?;
        Ok(snapshot)
    }

    pub fn export_to(&self, path: &Path) -> Result<QuickCommandTransferSummary, AppError> {
        let snapshot = self.load()?;
        validate_snapshot(&snapshot)?;
        let bytes =
            serde_json::to_vec_pretty(&snapshot).map_err(|error| storage(error.to_string()))?;
        atomic_write(path, &bytes).map_err(|error| storage(error.message))?;
        Ok(QuickCommandTransferSummary {
            groups: snapshot.groups.len(),
            commands: snapshot.commands.len(),
            path: path.display().to_string(),
        })
    }

    pub fn import_from(
        &self,
        path: &Path,
        replace: bool,
    ) -> Result<QuickCommandTransferSummary, AppError> {
        let metadata = fs::metadata(path).map_err(|error| {
            AppError::operations(
                "QUICK-COMMAND-IMPORT-FAILED",
                "无法读取快速命令导入文件",
                error.to_string(),
                false,
            )
        })?;
        if metadata.len() > MAX_IMPORT_BYTES as u64 {
            return Err(AppError::operations(
                "QUICK-COMMAND-IMPORT-FAILED",
                "快速命令导入文件超过 4 MiB 上限",
                format!("import size {} exceeds limit", metadata.len()),
                false,
            ));
        }
        let bytes = fs::read(path).map_err(|error| {
            AppError::operations(
                "QUICK-COMMAND-IMPORT-FAILED",
                "无法读取快速命令导入文件",
                error.to_string(),
                false,
            )
        })?;
        let mut incoming: QuickCommandSnapshot =
            serde_json::from_slice(&bytes).map_err(|error| {
                AppError::operations(
                    "QUICK-COMMAND-TEMPLATE-INVALID",
                    "快速命令导入文件格式无效",
                    error.to_string(),
                    false,
                )
            })?;
        normalize_and_validate_loaded(&mut incoming)?;

        let _guard = self
            .lock
            .lock()
            .map_err(|_| storage("quick command lock poisoned"))?;
        let mut next = if replace {
            incoming
        } else {
            let existing = self.load_unlocked()?;
            merge_snapshots(existing, incoming)
        };
        next.schema_version = SCHEMA_VERSION;
        validate_snapshot(&next)?;
        let encoded =
            serde_json::to_vec_pretty(&next).map_err(|error| storage(error.to_string()))?;
        atomic_write(&self.path, &encoded).map_err(|error| storage(error.message))?;
        Ok(QuickCommandTransferSummary {
            groups: next.groups.len(),
            commands: next.commands.len(),
            path: path.display().to_string(),
        })
    }
}

fn normalize_and_validate_loaded(snapshot: &mut QuickCommandSnapshot) -> Result<(), AppError> {
    if !matches!(snapshot.schema_version, 1 | 2) {
        return Err(invalid(format!(
            "unsupported quick commands schemaVersion {}",
            snapshot.schema_version
        )));
    }
    snapshot.schema_version = SCHEMA_VERSION;
    if !snapshot.groups.iter().any(|group| group.id == "default") {
        snapshot.groups.insert(
            0,
            QuickCommandGroup {
                id: "default".to_owned(),
                name: "常用命令".to_owned(),
            },
        );
    }
    validate_snapshot(snapshot)
}

fn merge_snapshots(
    existing: QuickCommandSnapshot,
    incoming: QuickCommandSnapshot,
) -> QuickCommandSnapshot {
    let mut groups_by_id: HashMap<String, QuickCommandGroup> = existing
        .groups
        .into_iter()
        .map(|g| (g.id.clone(), g))
        .collect();
    for group in incoming.groups {
        groups_by_id.entry(group.id.clone()).or_insert(group);
    }
    let mut groups = groups_by_id.into_values().collect::<Vec<_>>();
    groups.sort_by(|a, b| {
        if a.id == "default" {
            std::cmp::Ordering::Less
        } else if b.id == "default" {
            std::cmp::Ordering::Greater
        } else {
            a.name.cmp(&b.name)
        }
    });

    let mut commands_by_id: HashMap<String, QuickCommand> = existing
        .commands
        .into_iter()
        .map(|c| (c.id.clone(), c))
        .collect();
    for mut cmd in incoming.commands {
        cmd.updated_at = Utc::now().to_rfc3339();
        commands_by_id.insert(cmd.id.clone(), cmd);
    }
    let mut commands = commands_by_id.into_values().collect::<Vec<_>>();
    commands.sort_by(|a, b| a.name.cmp(&b.name));

    QuickCommandSnapshot {
        schema_version: SCHEMA_VERSION,
        groups,
        commands,
    }
}

fn validate_snapshot(snapshot: &QuickCommandSnapshot) -> Result<(), AppError> {
    if snapshot.schema_version != SCHEMA_VERSION
        || snapshot.commands.len() > MAX_COMMANDS
        || snapshot.groups.is_empty()
        || snapshot.groups.len() > MAX_GROUPS
    {
        return Err(invalid("schema or collection limit is invalid"));
    }

    let mut group_ids = HashSet::new();
    for group in &snapshot.groups {
        let gid = group.id.trim();
        let gname = group.name.trim();
        if gid.is_empty()
            || gid.chars().count() > 64
            || gname.is_empty()
            || gname.chars().count() > 60
            || !group_ids.insert(gid.to_owned())
        {
            return Err(invalid("quick command group id or name is invalid"));
        }
    }
    if !group_ids.contains("default") {
        return Err(invalid("default group is required"));
    }

    let mut cmd_ids = HashSet::new();
    for command in &snapshot.commands {
        if command.id.trim().is_empty()
            || command.id.chars().count() > 64
            || !cmd_ids.insert(command.id.trim().to_owned())
            || command.name.trim().is_empty()
            || command.name.chars().count() > 80
            || command.command.is_empty()
            || command.command.len() > 8192
            || command.parameters.len() > 32
            || command.connection_ids.len() > 100
            || command.connection_group_ids.len() > 100
            || !group_ids.contains(command.group_id.as_str())
        {
            return Err(invalid(
                "command identity, text, group, scope, or parameter limit is invalid",
            ));
        }
        for scope_id in command
            .connection_ids
            .iter()
            .chain(command.connection_group_ids.iter())
        {
            if scope_id.trim().is_empty() || scope_id.chars().count() > 64 {
                return Err(invalid("command scope reference is invalid"));
            }
        }
        let mut keys = HashSet::new();
        for parameter in &command.parameters {
            if !valid_key(&parameter.key)
                || !keys.insert(&parameter.key)
                || parameter.label.is_empty()
                || parameter.label.chars().count() > 80
                || parameter.secret && parameter.default_value.is_some()
            {
                return Err(invalid("parameter is invalid or secret has a default"));
            }
        }
        validate_placeholders(&command.command, &keys)?;
    }
    Ok(())
}

fn validate_placeholders(command: &str, keys: &HashSet<&String>) -> Result<(), AppError> {
    let mut remaining = command;
    while let Some(start) = remaining.find("${") {
        let after = &remaining[start + 2..];
        let end = after
            .find('}')
            .ok_or_else(|| invalid("placeholder is not closed"))?;
        let key = &after[..end];
        if !valid_key(key) || !keys.iter().any(|candidate| candidate.as_str() == key) {
            return Err(invalid(
                "placeholder does not reference a declared parameter",
            ));
        }
        remaining = &after[end + 1..];
    }
    Ok(())
}

fn valid_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 40
        && key
            .bytes()
            .all(|value| value.is_ascii_alphanumeric() || value == b'_')
}

fn invalid(details: impl Into<String>) -> AppError {
    AppError::operations(
        "QUICK-COMMAND-TEMPLATE-INVALID",
        "快速命令模板无效",
        details,
        false,
    )
}

fn storage(details: impl Into<String>) -> AppError {
    AppError::operations(
        "QUICK-COMMAND-STORAGE-FAILED",
        "无法保存快速命令",
        details,
        true,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_cannot_have_persisted_defaults() {
        let mut snapshot = QuickCommandSnapshot::default();
        snapshot.commands.push(QuickCommand {
            id: "one".into(),
            group_id: "default".into(),
            name: "test".into(),
            command: "echo ${token}".into(),
            description: None,
            parameters: vec![QuickCommandParameter {
                key: "token".into(),
                label: "Token".into(),
                required: true,
                secret: true,
                default_value: Some("do-not-store".into()),
            }],
            connection_ids: Vec::new(),
            connection_group_ids: Vec::new(),
            updated_at: String::new(),
        });
        assert_eq!(
            validate_snapshot(&snapshot).unwrap_err().code,
            "QUICK-COMMAND-TEMPLATE-INVALID"
        );
    }

    #[test]
    fn unknown_and_expression_placeholders_are_rejected() {
        let keys = HashSet::new();
        assert!(validate_placeholders("echo ${HOME}", &keys).is_err());
        assert!(validate_placeholders("echo ${x:-fallback}", &keys).is_err());
    }

    #[test]
    fn migrates_v1_and_supports_export_import_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let store_path = dir.path().join("quick-commands.json");
        let v1_json = serde_json::json!({
            "schemaVersion": 1,
            "groups": [{ "id": "default", "name": "常用命令" }],
            "commands": [{
                "id": "cmd-1",
                "groupId": "default",
                "name": "磁盘检查",
                "command": "df -h",
                "parameters": [],
                "updatedAt": "2026-01-01T00:00:00Z"
            }]
        });
        fs::write(&store_path, serde_json::to_vec_pretty(&v1_json).unwrap()).unwrap();

        let store = QuickCommandStore::new(store_path);
        let loaded = store.load().unwrap();
        assert_eq!(loaded.schema_version, 2);
        assert_eq!(loaded.commands.len(), 1);

        let export_path = dir.path().join("export.json");
        let exported = store.export_to(&export_path).unwrap();
        assert_eq!(exported.commands, 1);

        let extra_json = serde_json::json!({
            "schemaVersion": 2,
            "groups": [
                { "id": "default", "name": "常用命令" },
                { "id": "k8s", "name": "Kubernetes" }
            ],
            "commands": [{
                "id": "cmd-2",
                "groupId": "k8s",
                "name": "查看 Pod",
                "command": "kubectl get pods -n ${ns}",
                "parameters": [{ "key": "ns", "label": "命名空间", "required": true, "secret": false, "defaultValue": "default" }],
                "connectionIds": ["conn-1"],
                "connectionGroupIds": [],
                "updatedAt": "2026-01-01T00:00:00Z"
            }]
        });
        let import_path = dir.path().join("import.json");
        fs::write(
            &import_path,
            serde_json::to_vec_pretty(&extra_json).unwrap(),
        )
        .unwrap();

        let summary = store.import_from(&import_path, false).unwrap();
        assert_eq!(summary.groups, 2);
        assert_eq!(summary.commands, 2);

        let future_path = dir.path().join("future.json");
        fs::write(
            &future_path,
            serde_json::to_vec_pretty(&serde_json::json!({
                "schemaVersion": 99,
                "groups": [{ "id": "default", "name": "常用命令" }],
                "commands": []
            }))
            .unwrap(),
        )
        .unwrap();
        assert_eq!(
            store.import_from(&future_path, false).unwrap_err().code,
            "QUICK-COMMAND-TEMPLATE-INVALID"
        );
    }
}
