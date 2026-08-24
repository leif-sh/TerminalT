use std::{fs, path::PathBuf, sync::Mutex};

use chrono::Utc;
use serde::{Deserialize, Serialize};

use crate::{assets::atomic_write, error::AppError};

const SCHEMA_VERSION: u16 = 1;
const MAX_COMMANDS: usize = 500;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuickCommandParameter {
    pub key: String,
    pub label: String,
    pub required: bool,
    pub secret: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_value: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuickCommand {
    pub id: String,
    pub group_id: String,
    pub name: String,
    pub command: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub parameters: Vec<QuickCommandParameter>,
    pub updated_at: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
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
        if !self.path.exists() {
            return Ok(QuickCommandSnapshot::default());
        }
        let bytes = fs::read(&self.path).map_err(|error| storage(error.to_string()))?;
        let snapshot: QuickCommandSnapshot = serde_json::from_slice(&bytes).map_err(|error| {
            AppError::operations(
                "QUICK-COMMAND-TEMPLATE-INVALID",
                "快速命令文件已损坏",
                error.to_string(),
                false,
            )
        })?;
        validate_snapshot(&snapshot)?;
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
}

fn validate_snapshot(snapshot: &QuickCommandSnapshot) -> Result<(), AppError> {
    if snapshot.schema_version != SCHEMA_VERSION
        || snapshot.commands.len() > MAX_COMMANDS
        || snapshot.groups.is_empty()
    {
        return Err(invalid("schema or collection limit is invalid"));
    }
    for command in &snapshot.commands {
        if command.id.is_empty()
            || command.name.trim().is_empty()
            || command.name.chars().count() > 80
            || command.command.is_empty()
            || command.command.len() > 8192
            || command.parameters.len() > 32
            || !snapshot
                .groups
                .iter()
                .any(|group| group.id == command.group_id)
        {
            return Err(invalid(
                "command identity, text, group, or parameter limit is invalid",
            ));
        }
        let mut keys = std::collections::HashSet::new();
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

fn validate_placeholders(
    command: &str,
    keys: &std::collections::HashSet<&String>,
) -> Result<(), AppError> {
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
            updated_at: String::new(),
        });
        assert_eq!(
            validate_snapshot(&snapshot).unwrap_err().code,
            "QUICK-COMMAND-TEMPLATE-INVALID"
        );
    }
    #[test]
    fn unknown_and_expression_placeholders_are_rejected() {
        let keys = std::collections::HashSet::new();
        assert!(validate_placeholders("echo ${HOME}", &keys).is_err());
        assert!(validate_placeholders("echo ${x:-fallback}", &keys).is_err());
    }
}
