use std::{
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
};

use serde::{Deserialize, Serialize};

use crate::{assets::atomic_write, error::AppError};

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct TerminalHighlightRule {
    pub id: String,
    pub name: String,
    pub pattern: String,
    pub is_regex: bool,
    pub case_sensitive: bool,
    pub foreground: Option<String>,
    pub background: Option<String>,
    pub enabled: bool,
}

impl TerminalHighlightRule {
    fn validate(&self) -> Result<(), AppError> {
        let id = self.id.trim();
        if id.is_empty() || id.chars().count() > 64 {
            return Err(AppError::validation("高亮规则 ID 无效"));
        }
        let name = self.name.trim();
        if name.is_empty() || name.chars().count() > 64 {
            return Err(AppError::validation("高亮规则名称长度必须为 1～64 个字符"));
        }
        if self.pattern.is_empty()
            || self.pattern.chars().count() > 256
            || self.pattern.contains(['\0', '\r', '\n'])
        {
            return Err(AppError::validation(
                "高亮规则匹配模式无效或超过 256 个字符",
            ));
        }
        let fg = self
            .foreground
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty());
        let bg = self
            .background
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty());
        if fg.is_none() && bg.is_none() {
            return Err(AppError::validation("高亮规则至少需要设置前景色或背景色"));
        }
        for (label, value) in [("前景色", fg), ("背景色", bg)] {
            if let Some(color) = value {
                if !is_valid_six_digit_hex_color(color) {
                    return Err(AppError::validation(format!(
                        "高亮规则{label}格式无效，请使用 #RRGGBB 六位十六进制颜色"
                    )));
                }
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct CustomTerminalTheme {
    pub background: Option<String>,
    pub foreground: Option<String>,
    pub cursor: Option<String>,
    pub selection_background: Option<String>,
}

impl CustomTerminalTheme {
    fn validate(&self) -> Result<(), AppError> {
        for (field, value) in [
            ("background", &self.background),
            ("foreground", &self.foreground),
            ("cursor", &self.cursor),
            ("selectionBackground", &self.selection_background),
        ] {
            if let Some(color) = value.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
                if !is_valid_hex_color(color) {
                    return Err(AppError::validation(format!(
                        "自定义主题颜色 {field} 格式无效，请使用十六进制颜色"
                    )));
                }
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct ShortcutBindings {
    pub command_palette: String,
    pub close_pane: String,
    pub cycle_tab: String,
    pub split_horizontal: String,
    pub split_vertical: String,
    pub focus_prev_pane: String,
    pub focus_next_pane: String,
    pub toggle_sftp: String,
    pub toggle_operations: String,
    #[serde(default = "default_toggle_zoom_pane")]
    pub toggle_zoom_pane: String,
    #[serde(default = "default_toggle_fullscreen")]
    pub toggle_fullscreen: String,
}

fn default_toggle_zoom_pane() -> String {
    "Ctrl+Shift+Z".to_owned()
}

fn default_toggle_fullscreen() -> String {
    "Ctrl+Alt+F".to_owned()
}

impl Default for ShortcutBindings {
    fn default() -> Self {
        Self {
            command_palette: "Ctrl+K".to_owned(),
            close_pane: "Ctrl+Shift+W".to_owned(),
            cycle_tab: "Ctrl+Tab".to_owned(),
            split_horizontal: "Ctrl+Shift+E".to_owned(),
            split_vertical: "Ctrl+Shift+D".to_owned(),
            focus_prev_pane: "Ctrl+Alt+ArrowLeft".to_owned(),
            focus_next_pane: "Ctrl+Alt+ArrowRight".to_owned(),
            toggle_sftp: "Ctrl+Shift+F".to_owned(),
            toggle_operations: "Ctrl+Shift+O".to_owned(),
            toggle_zoom_pane: default_toggle_zoom_pane(),
            toggle_fullscreen: default_toggle_fullscreen(),
        }
    }
}

impl ShortcutBindings {
    fn validate(&self) -> Result<(), AppError> {
        let entries = [
            ("commandPalette", &self.command_palette),
            ("closePane", &self.close_pane),
            ("cycleTab", &self.cycle_tab),
            ("splitHorizontal", &self.split_horizontal),
            ("splitVertical", &self.split_vertical),
            ("focusPrevPane", &self.focus_prev_pane),
            ("focusNextPane", &self.focus_next_pane),
            ("toggleSftp", &self.toggle_sftp),
            ("toggleOperations", &self.toggle_operations),
            ("toggleZoomPane", &self.toggle_zoom_pane),
            ("toggleFullscreen", &self.toggle_fullscreen),
        ];
        let mut seen = std::collections::HashMap::new();
        for (action, raw) in entries {
            let canonical = canonicalize_shortcut(raw).ok_or_else(|| {
                AppError::shortcut(
                    "SHORTCUT-INVALID",
                    "快捷键格式无效，需包含 Ctrl 或 Alt 修饰键及主键位",
                    format!("invalid shortcut for {action}"),
                )
            })?;
            if is_reserved_shell_shortcut(&canonical) {
                return Err(AppError::shortcut(
                    "SHORTCUT-RESERVED-KEY",
                    format!("快捷键 {canonical} 为终端常用控制键，不能绑定为工作区快捷键"),
                    format!("reserved shell shortcut {canonical} on {action}"),
                ));
            }
            if let Some(previous) = seen.insert(canonical.clone(), action) {
                return Err(AppError::shortcut(
                    "SHORTCUT-CONFLICT",
                    format!("快捷键 {canonical} 存在冲突，请为不同操作分配唯一快捷键"),
                    format!("shortcut conflict {canonical} between {previous} and {action}"),
                ));
            }
        }
        Ok(())
    }
}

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
    pub copy_on_select: bool,
    pub right_click_action: String,
    pub middle_click_paste: bool,
    pub custom_theme: Option<CustomTerminalTheme>,
    pub terminal_priority_shortcuts: bool,
    pub shortcuts: ShortcutBindings,
    pub highlight_rules: Vec<TerminalHighlightRule>,
    pub bell_notification_enabled: bool,
    pub long_task_notification_enabled: bool,
    pub long_task_threshold_seconds: u32,
    pub confirm_close_session: bool,
    pub connection_timeout_seconds: u64,
    pub keepalive_enabled: bool,
    pub keepalive_seconds: u64,
    pub auto_reconnect_enabled: bool,
    pub auto_reconnect_max_attempts: u8,
    pub auto_reconnect_base_delay_seconds: u8,
    pub default_download_directory: String,
    pub transfer_max_concurrency: u8,
    pub transfer_bandwidth_limit_kbps: u64,
    pub external_editor_command: String,
    #[serde(default = "default_language")]
    pub language: String,
    #[serde(default)]
    pub minimize_to_tray: bool,
    #[serde(default)]
    pub global_hotkey_enabled: bool,
    #[serde(default = "default_global_hotkey")]
    pub global_hotkey: String,
    #[serde(default)]
    pub quake_mode_enabled: bool,
    pub check_updates_on_startup: bool,
    pub last_update_check_at: Option<String>,
    pub last_update_check_result: Option<String>,
}

fn default_language() -> String {
    "zh-CN".to_owned()
}

fn default_global_hotkey() -> String {
    "Ctrl+Alt+T".to_owned()
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            schema_version: 3,
            font_family: "JetBrains Mono, Cascadia Code, Consolas, monospace".to_owned(),
            font_size: 14,
            line_height: 1.2,
            theme: "dark".to_owned(),
            cursor_style: "bar".to_owned(),
            cursor_blink: true,
            scrollback: 10_000,
            copy_on_select: false,
            right_click_action: "menu".to_owned(),
            middle_click_paste: true,
            custom_theme: None,
            terminal_priority_shortcuts: true,
            shortcuts: ShortcutBindings::default(),
            highlight_rules: Vec::new(),
            bell_notification_enabled: true,
            long_task_notification_enabled: true,
            long_task_threshold_seconds: 15,
            confirm_close_session: true,
            connection_timeout_seconds: 15,
            keepalive_enabled: true,
            keepalive_seconds: 30,
            auto_reconnect_enabled: false,
            auto_reconnect_max_attempts: 3,
            auto_reconnect_base_delay_seconds: 2,
            default_download_directory: String::new(),
            transfer_max_concurrency: 3,
            transfer_bandwidth_limit_kbps: 0,
            external_editor_command: String::new(),
            language: default_language(),
            minimize_to_tray: false,
            global_hotkey_enabled: false,
            global_hotkey: default_global_hotkey(),
            quake_mode_enabled: false,
            check_updates_on_startup: true,
            last_update_check_at: None,
            last_update_check_result: None,
        }
    }
}

impl AppSettings {
    fn validate(&self) -> Result<(), AppError> {
        if self.schema_version != 3 {
            return Err(AppError::validation("设置文件版本不受支持"));
        }
        if !matches!(self.language.as_str(), "zh-CN" | "en-US") {
            return Err(AppError::validation(
                "界面语言设置无效，仅支持 zh-CN 或 en-US",
            ));
        }
        if self.global_hotkey_enabled || !self.global_hotkey.trim().is_empty() {
            let canonical = canonicalize_shortcut(&self.global_hotkey).ok_or_else(|| {
                AppError::shortcut(
                    "SHORTCUT-INVALID",
                    "全局呼出热键格式无效，需包含 Ctrl 或 Alt 修饰键及主键位",
                    "invalid globalHotkey",
                )
            })?;
            if is_reserved_shell_shortcut(&canonical) {
                return Err(AppError::shortcut(
                    "SHORTCUT-RESERVED-KEY",
                    format!("全局热键 {canonical} 为终端常用控制键，请改用其他组合"),
                    format!("reserved globalHotkey {canonical}"),
                ));
            }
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
        if !matches!(
            self.theme.as_str(),
            "dark" | "light" | "tokyo-night" | "one-dark" | "solarized-dark" | "dracula"
        ) {
            return Err(AppError::validation("终端主题无效"));
        }
        if !matches!(self.cursor_style.as_str(), "block" | "bar" | "underline") {
            return Err(AppError::validation("光标形状无效"));
        }
        if !(1_000..=100_000).contains(&self.scrollback) {
            return Err(AppError::validation("滚动缓冲必须为 1,000～100,000 行"));
        }
        if !matches!(self.right_click_action.as_str(), "menu" | "paste") {
            return Err(AppError::validation("右键交互动作无效"));
        }
        if let Some(custom_theme) = &self.custom_theme {
            custom_theme.validate()?;
        }
        self.shortcuts.validate()?;
        if self.highlight_rules.len() > 50 {
            return Err(AppError::validation("终端高亮规则最多支持 50 条"));
        }
        let mut seen_rule_ids = std::collections::HashSet::new();
        for rule in &self.highlight_rules {
            rule.validate()?;
            if !seen_rule_ids.insert(rule.id.trim().to_owned()) {
                return Err(AppError::validation("存在重复的高亮规则 ID"));
            }
        }
        if !(3..=3600).contains(&self.long_task_threshold_seconds) {
            return Err(AppError::validation("长任务提醒阈值必须为 3～3600 秒"));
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
        if !(1..=8).contains(&self.transfer_max_concurrency) {
            return Err(AppError::validation("SFTP 最大并发传输数必须为 1～8"));
        }
        if self.transfer_bandwidth_limit_kbps > 1_000_000 {
            return Err(AppError::validation(
                "SFTP 单任务限速不能超过 1,000,000 KB/s",
            ));
        }
        if self.external_editor_command.chars().count() > 512
            || self.external_editor_command.contains(['\r', '\n', '\0'])
        {
            return Err(AppError::validation("外部编辑器命令无效或超过 512 个字符"));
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
            if matches!(settings.schema_version, 1 | 2) {
                let ext = if settings.schema_version == 1 {
                    "json.v1.bak"
                } else {
                    "json.v2.bak"
                };
                let backup = self.path.with_extension(ext);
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
                settings.schema_version = 3;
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

fn is_valid_hex_color(value: &str) -> bool {
    let Some(hex) = value.strip_prefix('#') else {
        return false;
    };
    matches!(hex.len(), 3 | 6 | 8) && hex.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn is_valid_six_digit_hex_color(value: &str) -> bool {
    let Some(hex) = value.strip_prefix('#') else {
        return false;
    };
    hex.len() == 6 && hex.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn canonicalize_shortcut(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().count() > 40 {
        return None;
    }
    let mut ctrl = false;
    let mut alt = false;
    let mut shift = false;
    let mut main_key: Option<String> = None;
    for part in trimmed.split('+') {
        let token = part.trim();
        if token.is_empty() {
            return None;
        }
        if token.eq_ignore_ascii_case("ctrl") || token.eq_ignore_ascii_case("control") {
            ctrl = true;
        } else if token.eq_ignore_ascii_case("alt") {
            alt = true;
        } else if token.eq_ignore_ascii_case("shift") {
            shift = true;
        } else if main_key.is_some() {
            return None;
        } else {
            main_key = Some(normalize_key_name(token)?);
        }
    }
    if (!ctrl && !alt) || main_key.is_none() {
        return None;
    }
    let mut parts = Vec::new();
    if ctrl {
        parts.push("Ctrl".to_owned());
    }
    if alt {
        parts.push("Alt".to_owned());
    }
    if shift {
        parts.push("Shift".to_owned());
    }
    parts.push(main_key?);
    Some(parts.join("+"))
}

fn normalize_key_name(token: &str) -> Option<String> {
    let lower = token.to_ascii_lowercase();
    let normalized = match lower.as_str() {
        "tab" => "Tab".to_owned(),
        "enter" | "return" => "Enter".to_owned(),
        "escape" | "esc" => "Escape".to_owned(),
        "space" => "Space".to_owned(),
        "arrowup" | "up" => "ArrowUp".to_owned(),
        "arrowdown" | "down" => "ArrowDown".to_owned(),
        "arrowleft" | "left" => "ArrowLeft".to_owned(),
        "arrowright" | "right" => "ArrowRight".to_owned(),
        "backspace" => "Backspace".to_owned(),
        "delete" | "del" => "Delete".to_owned(),
        "insert" | "ins" => "Insert".to_owned(),
        "home" => "Home".to_owned(),
        "end" => "End".to_owned(),
        "pageup" => "PageUp".to_owned(),
        "pagedown" => "PageDown".to_owned(),
        _ if lower.starts_with('f')
            && lower[1..]
                .parse::<u8>()
                .is_ok_and(|n| (1..=12).contains(&n)) =>
        {
            lower.to_ascii_uppercase()
        }
        _ if token.chars().count() == 1 => {
            let ch = token.chars().next()?;
            if ch.is_control() || ch.is_whitespace() {
                return None;
            }
            ch.to_ascii_uppercase().to_string()
        }
        _ => return None,
    };
    Some(normalized)
}

fn is_reserved_shell_shortcut(canonical: &str) -> bool {
    matches!(
        canonical,
        "Ctrl+C" | "Ctrl+D" | "Ctrl+Z" | "Ctrl+W" | "Ctrl+L" | "Ctrl+R"
    )
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::{
        AppSettings, CustomTerminalTheme, SettingsStore, ShortcutBindings, TerminalHighlightRule,
    };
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

        assert_eq!(loaded.schema_version, 3);
        assert!(loaded.check_updates_on_startup);
        assert!(loaded.terminal_priority_shortcuts);
        assert_eq!(loaded.shortcuts.close_pane, "Ctrl+Shift+W");
        let backup: serde_json::Value =
            serde_json::from_slice(&fs::read(path.with_extension("json.v1.bak")).unwrap()).unwrap();
        assert_eq!(backup["schemaVersion"], 1);
    }

    #[test]
    fn migrates_schema_two_after_preserving_the_original() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.json");
        let v2 = serde_json::json!({
            "schemaVersion": 2,
            "fontFamily": "Cascadia Code",
            "fontSize": 15,
            "lineHeight": 1.3,
            "theme": "light",
            "cursorStyle": "block",
            "cursorBlink": false,
            "scrollback": 20000,
            "confirmCloseSession": true,
            "connectionTimeoutSeconds": 20,
            "keepaliveEnabled": true,
            "keepaliveSeconds": 30,
            "autoReconnectEnabled": false,
            "autoReconnectMaxAttempts": 3,
            "autoReconnectBaseDelaySeconds": 2,
            "defaultDownloadDirectory": directory.path(),
            "checkUpdatesOnStartup": true
        });
        fs::write(&path, serde_json::to_vec_pretty(&v2).unwrap()).unwrap();

        let loaded = SettingsStore::new(path.clone())
            .load(directory.path())
            .unwrap();

        assert_eq!(loaded.schema_version, 3);
        assert_eq!(loaded.theme, "light");
        assert_eq!(loaded.right_click_action, "menu");
        assert!(loaded.middle_click_paste);
        assert_eq!(loaded.shortcuts, ShortcutBindings::default());
        let backup: serde_json::Value =
            serde_json::from_slice(&fs::read(path.with_extension("json.v2.bak")).unwrap()).unwrap();
        assert_eq!(backup["schemaVersion"], 2);
    }

    #[test]
    fn validates_themes_custom_colors_and_shortcuts() {
        let mut settings = AppSettings {
            theme: "tokyo-night".to_owned(),
            custom_theme: Some(CustomTerminalTheme {
                background: Some("#101824".to_owned()),
                foreground: Some("#e5eefc".to_owned()),
                cursor: None,
                selection_background: Some("#2458a866".to_owned()),
            }),
            ..AppSettings::default()
        };
        assert!(settings.validate().is_ok());

        settings.custom_theme.as_mut().unwrap().background = Some("red".to_owned());
        assert!(settings.validate().is_err());
        settings.custom_theme = None;

        settings.shortcuts.close_pane = "Ctrl+W".to_owned();
        assert_eq!(
            settings.validate().unwrap_err().code,
            "SHORTCUT-RESERVED-KEY"
        );

        settings.shortcuts.close_pane = "Ctrl+K".to_owned();
        assert_eq!(settings.validate().unwrap_err().code, "SHORTCUT-CONFLICT");

        settings.shortcuts.close_pane = "W".to_owned();
        assert_eq!(settings.validate().unwrap_err().code, "SHORTCUT-INVALID");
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

    #[test]
    fn validates_transfer_and_external_editor_settings() {
        let mut settings = AppSettings::default();
        assert_eq!(settings.transfer_max_concurrency, 3);
        assert_eq!(settings.transfer_bandwidth_limit_kbps, 0);
        assert!(settings.validate().is_ok());

        settings.transfer_max_concurrency = 0;
        assert!(settings.validate().is_err());
        settings.transfer_max_concurrency = 9;
        assert!(settings.validate().is_err());
        settings.transfer_max_concurrency = 4;

        settings.transfer_bandwidth_limit_kbps = 1_000_001;
        assert!(settings.validate().is_err());
        settings.transfer_bandwidth_limit_kbps = 2048;

        settings.external_editor_command = "code\n--wait".to_owned();
        assert!(settings.validate().is_err());
        settings.external_editor_command = "code".to_owned();
        assert!(settings.validate().is_ok());
    }

    #[test]
    fn validates_highlight_rules_and_notification_thresholds() {
        let mut settings = AppSettings::default();
        assert!(settings.bell_notification_enabled);
        assert!(settings.long_task_notification_enabled);
        assert_eq!(settings.long_task_threshold_seconds, 15);
        assert!(settings.highlight_rules.is_empty());

        settings.highlight_rules.push(TerminalHighlightRule {
            id: "err-rule".to_owned(),
            name: "Error".to_owned(),
            pattern: "ERROR|FATAL".to_owned(),
            is_regex: true,
            case_sensitive: false,
            foreground: Some("#fb7185".to_owned()),
            background: None,
            enabled: true,
        });
        assert!(settings.validate().is_ok());

        settings.highlight_rules[0].foreground = Some("#f00".to_owned());
        assert!(settings.validate().is_err());

        settings.highlight_rules[0].foreground = None;
        settings.highlight_rules[0].background = None;
        assert!(settings.validate().is_err());

        settings.highlight_rules[0].foreground = Some("#fb7185".to_owned());
        settings.long_task_threshold_seconds = 2;
        assert!(settings.validate().is_err());
        settings.long_task_threshold_seconds = 3601;
        assert!(settings.validate().is_err());
        settings.long_task_threshold_seconds = 30;
        assert!(settings.validate().is_ok());
    }

    #[test]
    fn validates_language_desktop_integration_and_stage18_shortcuts() {
        let mut settings = AppSettings::default();
        assert_eq!(settings.language, "zh-CN");
        assert!(!settings.minimize_to_tray);
        assert!(!settings.global_hotkey_enabled);
        assert_eq!(settings.global_hotkey, "Ctrl+Alt+T");
        assert!(!settings.quake_mode_enabled);
        assert_eq!(settings.shortcuts.toggle_zoom_pane, "Ctrl+Shift+Z");
        assert_eq!(settings.shortcuts.toggle_fullscreen, "Ctrl+Alt+F");
        assert!(settings.validate().is_ok());

        settings.language = "en-US".to_owned();
        settings.minimize_to_tray = true;
        settings.global_hotkey_enabled = true;
        settings.global_hotkey = "Ctrl+Alt+Space".to_owned();
        settings.quake_mode_enabled = true;
        assert!(settings.validate().is_ok());

        settings.language = "fr-FR".to_owned();
        assert!(settings.validate().is_err());
        settings.language = "zh-CN".to_owned();

        settings.global_hotkey = "Ctrl+W".to_owned();
        assert_eq!(
            settings.validate().unwrap_err().code,
            "SHORTCUT-RESERVED-KEY"
        );

        settings.global_hotkey = "T".to_owned();
        assert_eq!(settings.validate().unwrap_err().code, "SHORTCUT-INVALID");
        settings.global_hotkey = "Ctrl+Alt+T".to_owned();

        settings.shortcuts.toggle_zoom_pane = "Ctrl+K".to_owned();
        assert_eq!(settings.validate().unwrap_err().code, "SHORTCUT-CONFLICT");
    }
}
