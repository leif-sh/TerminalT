use std::{
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
};

use serde::{Deserialize, Serialize};

use crate::{assets::atomic_write, error::AppError};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AppSettings {
    pub schema_version: u16,
    pub font_family: String,
    pub font_size: u16,
    pub line_height: f32,
    pub theme: String,
    pub cursor_style: String,
    pub cursor_blink: bool,
    pub scrollback: u32,
    pub confirm_close_session: bool,
    pub connection_timeout_seconds: u64,
    pub keepalive_enabled: bool,
    pub keepalive_seconds: u64,
    pub auto_reconnect_enabled: bool,
    pub auto_reconnect_max_attempts: u8,
    pub auto_reconnect_base_delay_seconds: u8,
    pub default_download_directory: String,
    pub check_updates_on_startup: bool,
    pub last_update_check_at: Option<String>,
    pub last_update_check_result: Option<String>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            schema_version: 2,
            font_family: "JetBrains Mono, Cascadia Code, Consolas, monospace".to_owned(),
            font_size: 14,
            line_height: 1.2,
            theme: "dark".to_owned(),
            cursor_style: "bar".to_owned(),
            cursor_blink: true,
            scrollback: 10_000,
            confirm_close_session: true,
            connection_timeout_seconds: 15,
            keepalive_enabled: true,
            keepalive_seconds: 30,
            auto_reconnect_enabled: false,
            auto_reconnect_max_attempts: 3,
            auto_reconnect_base_delay_seconds: 2,
            default_download_directory: String::new(),
            check_updates_on_startup: true,
            last_update_check_at: None,
            last_update_check_result: None,
        }
    }
}

impl AppSettings {
    fn validate(&self) -> Result<(), AppError> {
        if self.schema_version != 2 {
            return Err(AppError::validation("设置文件版本不受支持"));
        }
        if self.font_family.trim().is_empty() || self.font_family.chars().count() > 256 {
            return Err(AppError::validation("字体族长度必须为 1～256 个字符"));
        }
        if !(10..=32).contains(&self.font_size) {
            return Err(AppError::validation("字号必须为 10～32 px"));
        }
        if !(1.0..=2.0).contains(&self.line_height) {
            return Err(AppError::validation("行高必须为 1.0～2.0"));
        }
        if !matches!(self.theme.as_str(), "dark" | "light") {
            return Err(AppError::validation("终端主题无效"));
        }
        if !matches!(self.cursor_style.as_str(), "block" | "bar" | "underline") {
            return Err(AppError::validation("光标形状无效"));
        }
        if !(1_000..=100_000).contains(&self.scrollback) {
            return Err(AppError::validation("滚动缓冲必须为 1,000～100,000 行"));
        }
        if !(5..=60).contains(&self.connection_timeout_seconds) {
            return Err(AppError::validation("连接超时必须为 5～60 秒"));
        }
        if self.keepalive_enabled && !(5..=300).contains(&self.keepalive_seconds) {
            return Err(AppError::validation("Keepalive 间隔必须为 5～300 秒"));
        }
        if !(1..=10).contains(&self.auto_reconnect_max_attempts)
            || !(1..=30).contains(&self.auto_reconnect_base_delay_seconds)
        {
            return Err(AppError::validation("自动重连次数或退避间隔无效"));
        }
        if self
            .last_update_check_at
            .as_ref()
            .is_some_and(|value| value.chars().count() > 64)
            || self
                .last_update_check_result
                .as_ref()
                .is_some_and(|value| value.chars().count() > 160)
        {
            return Err(AppError::validation("更新检查记录过长"));
        }
        Ok(())
    }
}

pub struct SettingsStore {
    path: PathBuf,
    lock: Mutex<()>,
}

impl SettingsStore {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            lock: Mutex::new(()),
        }
    }
    pub fn load(&self, fallback_download: &Path) -> Result<AppSettings, AppError> {
        let _guard = self
            .lock
            .lock()
            .map_err(|_| AppError::asset_storage("设置服务不可用", "settings lock poisoned"))?;
        let mut settings = if self.path.exists() {
            let bytes = fs::read(&self.path)
                .map_err(|error| AppError::asset_storage("无法读取设置", error.to_string()))?;
            let mut settings = serde_json::from_slice::<AppSettings>(&bytes)
                .map_err(|error| AppError::asset_storage("设置文件已损坏", error.to_string()))?;
            if settings.schema_version == 1 {
                let backup = self.path.with_extension("json.v1.bak");
                if !backup.exists() {
                    atomic_write(&backup, &bytes).map_err(|error| {
                        AppError::update(
                            "UPDATE-MIGRATION-FAILED",
                            "无法备份旧版设置，已停止迁移",
                            error.message,
                            false,
                        )
                    })?;
                }
                settings.schema_version = 2;
                let migrated = serde_json::to_vec_pretty(&settings).map_err(|error| {
                    AppError::update(
                        "UPDATE-MIGRATION-FAILED",
                        "无法迁移设置，原始文件保持不变",
                        error.to_string(),
                        false,
                    )
                })?;
                settings.validate()?;
                atomic_write(&self.path, &migrated).map_err(|error| {
                    AppError::update(
                        "UPDATE-MIGRATION-FAILED",
                        "无法写入迁移后的设置，原始备份已保留",
                        error.message,
                        false,
                    )
                })?;
            }
            settings
        } else {
            AppSettings::default()
        };
        settings.validate()?;
        if settings.default_download_directory.is_empty()
            || !writable_directory(Path::new(&settings.default_download_directory))
        {
            settings.default_download_directory = fallback_download.display().to_string();
        }
        Ok(settings)
    }
    pub fn save(&self, settings: &AppSettings) -> Result<(), AppError> {
        settings.validate()?;
        if !writable_directory(Path::new(&settings.default_download_directory)) {
            return Err(AppError::validation("默认下载目录不存在或不可写"));
        }
        let _guard = self
            .lock
            .lock()
            .map_err(|_| AppError::asset_storage("设置服务不可用", "settings lock poisoned"))?;
        let bytes = serde_json::to_vec_pretty(settings)
            .map_err(|error| AppError::asset_storage("无法序列化设置", error.to_string()))?;
        atomic_write(&self.path, &bytes)
    }
    pub fn load_window(&self) -> Option<crate::models::WindowState> {
        serde_json::from_slice(&fs::read(self.path.with_file_name("window-state.json")).ok()?).ok()
    }
    pub fn save_window(&self, state: &crate::models::WindowState) -> Result<(), AppError> {
        if !(480..=10_000).contains(&state.width) || !(360..=10_000).contains(&state.height) {
            return Err(AppError::validation("窗口尺寸无效"));
        }
        let bytes = serde_json::to_vec(state)
            .map_err(|error| AppError::asset_storage("无法保存窗口状态", error.to_string()))?;
        atomic_write(&self.path.with_file_name("window-state.json"), &bytes)
    }
}

fn writable_directory(path: &Path) -> bool {
    if !path.is_dir() {
        return false;
    }
    let probe = path.join(format!(".terminalt-write-probe-{}", uuid::Uuid::new_v4()));
    match fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
    {
        Ok(_) => {
            let _ = fs::remove_file(probe);
            true
        }
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::{AppSettings, SettingsStore};
    #[test]
    fn validates_boundaries() {
        let mut settings = AppSettings {
            font_size: 9,
            ..AppSettings::default()
        };
        assert!(settings.validate().is_err());
        settings.font_size = 10;
        settings.connection_timeout_seconds = 60;
        assert!(settings.validate().is_ok());
    }

    #[test]
    fn migrates_schema_one_after_preserving_the_original() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.json");
        let legacy = serde_json::json!({
            "schemaVersion": 1,
            "fontFamily": "Consolas",
            "fontSize": 14,
            "lineHeight": 1.2,
            "theme": "dark",
            "cursorStyle": "bar",
            "cursorBlink": true,
            "scrollback": 10000,
            "confirmCloseSession": true,
            "connectionTimeoutSeconds": 15,
            "keepaliveEnabled": true,
            "keepaliveSeconds": 30,
            "defaultDownloadDirectory": directory.path()
        });
        fs::write(&path, serde_json::to_vec_pretty(&legacy).unwrap()).unwrap();

        let loaded = SettingsStore::new(path.clone())
            .load(directory.path())
            .unwrap();

        assert_eq!(loaded.schema_version, 2);
        assert!(loaded.check_updates_on_startup);
        let backup: serde_json::Value =
            serde_json::from_slice(&fs::read(path.with_extension("json.v1.bak")).unwrap()).unwrap();
        assert_eq!(backup["schemaVersion"], 1);
    }

    #[test]
    fn rejects_future_schema_without_overwriting_it() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.json");
        let future = AppSettings {
            schema_version: 99,
            default_download_directory: directory.path().display().to_string(),
            ..AppSettings::default()
        };
        let bytes = serde_json::to_vec_pretty(&future).unwrap();
        fs::write(&path, &bytes).unwrap();

        assert!(SettingsStore::new(path.clone())
            .load(directory.path())
            .is_err());
        assert_eq!(fs::read(path).unwrap(), bytes);
    }
}
