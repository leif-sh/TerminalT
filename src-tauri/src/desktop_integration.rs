use std::sync::{
    atomic::{AtomicBool, Ordering},
    Mutex,
};

use tauri::{
    menu::{Menu, MenuItem, PredefinedMenuItem, Submenu},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize,
};

use crate::{
    assets::AssetStore, error::AppError, models::TrayActionPayload, settings::AppSettings,
};

const TRAY_ID: &str = "main-tray";
pub const TRAY_ACTION_EVENT: &str = "tray-action";

#[derive(Default)]
pub struct AppExitState {
    exiting: AtomicBool,
    minimize_to_tray: AtomicBool,
    quake_mode: AtomicBool,
}

impl AppExitState {
    pub fn mark_exiting(&self) {
        self.exiting.store(true, Ordering::SeqCst);
    }

    pub fn update_flags(&self, minimize_to_tray: bool, quake_mode: bool) {
        self.minimize_to_tray
            .store(minimize_to_tray, Ordering::SeqCst);
        self.quake_mode.store(quake_mode, Ordering::SeqCst);
    }

    pub fn should_minimize_to_tray(&self) -> bool {
        self.minimize_to_tray.load(Ordering::SeqCst) && !self.exiting.load(Ordering::SeqCst)
    }

    pub fn is_quake_mode(&self) -> bool {
        self.quake_mode.load(Ordering::SeqCst)
    }
}

#[derive(Default)]
pub struct GlobalHotkeyManager {
    state: Mutex<Option<HotkeyWorker>>,
}

struct HotkeyWorker {
    #[cfg(test)]
    active_shortcut: String,
    #[cfg(windows)]
    thread_id: u32,
    #[cfg(windows)]
    join_handle: std::thread::JoinHandle<()>,
}

impl GlobalHotkeyManager {
    pub fn apply(&self, app: &AppHandle, enabled: bool, shortcut: &str) -> Result<(), AppError> {
        self.stop_current();
        if !enabled {
            return Ok(());
        }
        let parsed = parse_windows_hotkey(shortcut)?;
        #[cfg(windows)]
        {
            self.start_windows_worker(app.clone(), shortcut.to_owned(), parsed)?;
        }
        #[cfg(not(windows))]
        {
            let _ = (app, parsed);
        }
        Ok(())
    }

    pub fn shutdown_bounded(&self) {
        self.stop_current();
    }

    fn stop_current(&self) {
        let worker = {
            let Ok(mut guard) = self.state.lock() else {
                return;
            };
            guard.take()
        };
        #[cfg(windows)]
        if let Some(worker) = worker {
            unsafe {
                windows_sys::Win32::UI::WindowsAndMessaging::PostThreadMessageW(
                    worker.thread_id,
                    windows_sys::Win32::UI::WindowsAndMessaging::WM_QUIT,
                    0,
                    0,
                );
            }
            let _ = worker.join_handle.join();
        }
        #[cfg(not(windows))]
        let _ = worker;
    }

    #[cfg(windows)]
    fn start_windows_worker(
        &self,
        app: AppHandle,
        shortcut: String,
        (modifiers, virtual_key): (u32, u32),
    ) -> Result<(), AppError> {
        use std::sync::mpsc;
        use windows_sys::Win32::System::Threading::GetCurrentThreadId;
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey};
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            DispatchMessageW, GetMessageW, TranslateMessage, MSG, WM_HOTKEY,
        };

        let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<u32, AppError>>(1);
        let shortcut_for_thread = shortcut.clone();
        let join_handle = std::thread::Builder::new()
            .name("terminalt-global-hotkey".to_owned())
            .spawn(move || {
                let tid = unsafe { GetCurrentThreadId() };
                let registered =
                    unsafe { RegisterHotKey(std::ptr::null_mut(), 1, modifiers, virtual_key) };
                if registered == 0 {
                    let _ = ready_tx.send(Err(AppError::desktop(
                        "DESKTOP-HOTKEY-REGISTER-FAILED",
                        "无法注册全局呼出热键，可能已被其他程序占用",
                        format!("RegisterHotKey failed for {shortcut_for_thread}"),
                        true,
                    )));
                    return;
                }
                let _ = ready_tx.send(Ok(tid));
                let mut msg: MSG = unsafe { std::mem::zeroed() };
                loop {
                    let status = unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) };
                    if status <= 0 {
                        break;
                    }
                    if msg.message == WM_HOTKEY && msg.wParam == 1 {
                        let quake = app.state::<AppExitState>().is_quake_mode();
                        let app_copy = app.clone();
                        let _ = app.run_on_main_thread(move || {
                            toggle_main_window(&app_copy, quake);
                        });
                    } else {
                        unsafe {
                            TranslateMessage(&msg);
                            DispatchMessageW(&msg);
                        }
                    }
                }
                unsafe {
                    UnregisterHotKey(std::ptr::null_mut(), 1);
                }
            })
            .map_err(|error| {
                AppError::desktop(
                    "DESKTOP-HOTKEY-REGISTER-FAILED",
                    "无法启动全局热键监听线程",
                    error.to_string(),
                    true,
                )
            })?;

        let thread_id = ready_rx.recv().map_err(|_| {
            AppError::desktop(
                "DESKTOP-HOTKEY-REGISTER-FAILED",
                "全局热键线程初始化失败",
                "hotkey thread dropped readiness channel",
                true,
            )
        })??;

        if let Ok(mut guard) = self.state.lock() {
            *guard = Some(HotkeyWorker {
                #[cfg(test)]
                active_shortcut: shortcut,
                thread_id,
                join_handle,
            });
        }
        Ok(())
    }

    #[cfg(test)]
    pub fn active_shortcut(&self) -> Option<String> {
        self.state
            .lock()
            .ok()
            .and_then(|guard| guard.as_ref().map(|w| w.active_shortcut.clone()))
    }
}

pub fn parse_windows_hotkey(shortcut: &str) -> Result<(u32, u32), AppError> {
    let trimmed = shortcut.trim();
    if trimmed.is_empty() {
        return Err(AppError::shortcut(
            "SHORTCUT-INVALID",
            "全局热键不能为空",
            "empty global hotkey",
        ));
    }
    let mut ctrl = false;
    let mut alt = false;
    let mut shift = false;
    let mut main_key: Option<String> = None;
    for part in trimmed.split('+') {
        let token = part.trim();
        if token.is_empty() {
            return Err(AppError::shortcut(
                "SHORTCUT-INVALID",
                "全局热键格式无效",
                "empty token in hotkey",
            ));
        }
        if token.eq_ignore_ascii_case("ctrl") || token.eq_ignore_ascii_case("control") {
            ctrl = true;
        } else if token.eq_ignore_ascii_case("alt") {
            alt = true;
        } else if token.eq_ignore_ascii_case("shift") {
            shift = true;
        } else if main_key.is_some() {
            return Err(AppError::shortcut(
                "SHORTCUT-INVALID",
                "全局热键只能包含一个主键位",
                "multiple primary keys in hotkey",
            ));
        } else {
            main_key = Some(token.to_owned());
        }
    }
    if (!ctrl && !alt) || main_key.is_none() {
        return Err(AppError::shortcut(
            "SHORTCUT-INVALID",
            "全局热键必须包含 Ctrl 或 Alt 修饰键及主键位",
            "missing modifier or main key",
        ));
    }
    let key = main_key.unwrap_or_default();
    let vk = map_virtual_key(&key).ok_or_else(|| {
        AppError::shortcut(
            "SHORTCUT-INVALID",
            format!("全局热键暂不支持键位 {key}"),
            format!("unsupported hotkey key {key}"),
        )
    })?;

    const MOD_ALT_BIT: u32 = 0x0001;
    const MOD_CONTROL_BIT: u32 = 0x0002;
    const MOD_SHIFT_BIT: u32 = 0x0004;
    const MOD_NOREPEAT_BIT: u32 = 0x4000;

    let mut mods = MOD_NOREPEAT_BIT;
    if alt {
        mods |= MOD_ALT_BIT;
    }
    if ctrl {
        mods |= MOD_CONTROL_BIT;
    }
    if shift {
        mods |= MOD_SHIFT_BIT;
    }
    Ok((mods, vk))
}

fn map_virtual_key(token: &str) -> Option<u32> {
    let lower = token.to_ascii_lowercase();
    match lower.as_str() {
        "space" => Some(0x20),
        "tab" => Some(0x09),
        "enter" | "return" => Some(0x0D),
        "escape" | "esc" => Some(0x1B),
        "backspace" => Some(0x08),
        "delete" | "del" => Some(0x2E),
        "insert" | "ins" => Some(0x2D),
        "home" => Some(0x24),
        "end" => Some(0x23),
        "pageup" => Some(0x21),
        "pagedown" => Some(0x22),
        "arrowleft" | "left" => Some(0x25),
        "arrowup" | "up" => Some(0x26),
        "arrowright" | "right" => Some(0x27),
        "arrowdown" | "down" => Some(0x28),
        "`" | "~" | "backquote" => Some(0xC0),
        _ if lower.starts_with('f') => {
            let num: u32 = lower[1..].parse().ok()?;
            if (1..=12).contains(&num) {
                Some(0x70 + (num - 1))
            } else {
                None
            }
        }
        _ if token.chars().count() == 1 => {
            let ch = token.chars().next()?.to_ascii_uppercase();
            if ch.is_ascii_alphanumeric() {
                Some(ch as u32)
            } else {
                None
            }
        }
        _ => None,
    }
}

pub fn setup_system_tray(app: &AppHandle, language: &str) -> Result<(), AppError> {
    let menu = build_tray_menu(app, language).map_err(|error| {
        AppError::desktop(
            "DESKTOP-TRAY-FAILED",
            "无法创建系统托盘菜单",
            error.to_string(),
            false,
        )
    })?;
    let mut builder = TrayIconBuilder::with_id(TRAY_ID)
        .menu(&menu)
        .tooltip("TerminalT")
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| {
            let id = event.id().as_ref().to_owned();
            handle_tray_menu_action(app, &id);
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                let app = tray.app_handle();
                let quake = app.state::<AppExitState>().is_quake_mode();
                toggle_main_window(app, quake);
            }
        });
    if let Some(icon) = app.default_window_icon().cloned() {
        builder = builder.icon(icon);
    }
    builder.build(app).map_err(|error| {
        AppError::desktop(
            "DESKTOP-TRAY-FAILED",
            "无法初始化系统托盘图标",
            error.to_string(),
            false,
        )
    })?;
    Ok(())
}

pub fn rebuild_tray_menu(app: &AppHandle, language: &str) {
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        if let Ok(menu) = build_tray_menu(app, language) {
            let _ = tray.set_menu(Some(menu));
        }
    }
}

pub fn sync_desktop_integration(app: &AppHandle, settings: &AppSettings) -> Result<(), AppError> {
    app.state::<AppExitState>()
        .update_flags(settings.minimize_to_tray, settings.quake_mode_enabled);
    rebuild_tray_menu(app, &settings.language);
    if !settings.quake_mode_enabled {
        if let Some(window) = app.get_webview_window("main") {
            let _ = window.set_always_on_top(false);
        }
    }
    app.state::<GlobalHotkeyManager>().apply(
        app,
        settings.global_hotkey_enabled,
        &settings.global_hotkey,
    )
}

pub fn toggle_main_window(app: &AppHandle, quake_mode: bool) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    let visible = window.is_visible().unwrap_or(false);
    let minimized = window.is_minimized().unwrap_or(false);
    let focused = window.is_focused().unwrap_or(false);
    if visible && !minimized && focused {
        let _ = window.hide();
        return;
    }

    if quake_mode {
        if let Ok(Some(monitor)) = window
            .current_monitor()
            .or_else(|_| window.primary_monitor())
        {
            let pos = monitor.position();
            let size = monitor.size();
            let width = ((size.width as f64) * 0.92).round().clamp(880.0, 1800.0) as u32;
            let height = ((size.height as f64) * 0.48).round().clamp(420.0, 720.0) as u32;
            let x = pos.x + ((size.width.saturating_sub(width)) / 2) as i32;
            let y = pos.y;
            let _ = window.set_size(PhysicalSize::new(width, height));
            let _ = window.set_position(PhysicalPosition::new(x, y));
        }
        let _ = window.set_always_on_top(true);
    } else {
        let _ = window.set_always_on_top(false);
    }
    let _ = window.unminimize();
    let _ = window.show();
    let _ = window.set_focus();
}

fn handle_tray_menu_action(app: &AppHandle, id: &str) {
    match id {
        "tray-toggle-window" => {
            let quake = app.state::<AppExitState>().is_quake_mode();
            toggle_main_window(app, quake);
        }
        "tray-local-default" => {
            bring_main_front(app);
            let _ = app.emit_to(
                "main",
                TRAY_ACTION_EVENT,
                TrayActionPayload {
                    kind: "open-local".to_owned(),
                    target_id: None,
                },
            );
        }
        "tray-quit" => {
            app.state::<AppExitState>().mark_exiting();
            app.exit(0);
        }
        _ if id.starts_with("tray-connect:") => {
            let connection_id = id.trim_start_matches("tray-connect:").to_owned();
            bring_main_front(app);
            let _ = app.emit_to(
                "main",
                TRAY_ACTION_EVENT,
                TrayActionPayload {
                    kind: "open-connection".to_owned(),
                    target_id: Some(connection_id),
                },
            );
        }
        _ => {}
    }
}

fn bring_main_front(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

fn build_tray_menu(app: &AppHandle, language: &str) -> tauri::Result<Menu<tauri::Wry>> {
    let english = language == "en-US";
    let toggle_item = MenuItem::with_id(
        app,
        "tray-toggle-window",
        if english {
            "Show / Hide TerminalT"
        } else {
            "显示 / 隐藏 TerminalT"
        },
        true,
        None::<&str>,
    )?;
    let local_item = MenuItem::with_id(
        app,
        "tray-local-default",
        if english {
            "New Local Terminal"
        } else {
            "新建本地终端"
        },
        true,
        None::<&str>,
    )?;

    let connections = app
        .try_state::<AssetStore>()
        .and_then(|store| store.snapshot().ok())
        .map(|snap| snap.connections)
        .unwrap_or_default();
    let quick_submenu = Submenu::with_id(
        app,
        "tray-quick-connections",
        if english {
            "Quick Connections"
        } else {
            "常用连接"
        },
        !connections.is_empty(),
    )?;
    for profile in connections.into_iter().take(8) {
        let label = format!("{} ({}@{})", profile.name, profile.username, profile.host);
        let item = MenuItem::with_id(
            app,
            format!("tray-connect:{}", profile.id),
            label,
            true,
            None::<&str>,
        )?;
        quick_submenu.append(&item)?;
    }

    let separator = PredefinedMenuItem::separator(app)?;
    let quit_item = MenuItem::with_id(
        app,
        "tray-quit",
        if english {
            "Quit TerminalT"
        } else {
            "退出 TerminalT"
        },
        true,
        None::<&str>,
    )?;

    Menu::with_items(
        app,
        &[
            &toggle_item,
            &local_item,
            &quick_submenu,
            &separator,
            &quit_item,
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::{parse_windows_hotkey, AppExitState, GlobalHotkeyManager};

    #[test]
    fn parses_valid_and_rejects_invalid_windows_hotkeys() {
        let (mods, vk) = parse_windows_hotkey("Ctrl+Alt+T").unwrap();
        assert_eq!(mods, 0x4000 | 0x0002 | 0x0001);
        assert_eq!(vk, 'T' as u32);

        let (mods_space, vk_space) = parse_windows_hotkey("Alt+Space").unwrap();
        assert_eq!(mods_space, 0x4000 | 0x0001);
        assert_eq!(vk_space, 0x20);

        let (mods_fn, vk_fn) = parse_windows_hotkey("Ctrl+Shift+F12").unwrap();
        assert_eq!(mods_fn, 0x4000 | 0x0002 | 0x0004);
        assert_eq!(vk_fn, 0x7B);

        assert_eq!(
            parse_windows_hotkey("T").unwrap_err().code,
            "SHORTCUT-INVALID"
        );
        assert_eq!(
            parse_windows_hotkey("").unwrap_err().code,
            "SHORTCUT-INVALID"
        );
    }

    #[test]
    fn exit_state_controls_minimize_to_tray_and_quake_flags() {
        let state = AppExitState::default();
        assert!(!state.should_minimize_to_tray());
        assert!(!state.is_quake_mode());

        state.update_flags(true, true);
        assert!(state.should_minimize_to_tray());
        assert!(state.is_quake_mode());

        state.mark_exiting();
        assert!(!state.should_minimize_to_tray());

        let manager = GlobalHotkeyManager::default();
        assert!(manager.active_shortcut().is_none());
        manager.shutdown_bounded();
    }
}
