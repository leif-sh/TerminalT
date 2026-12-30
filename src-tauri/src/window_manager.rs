use std::{collections::HashMap, sync::Mutex};

use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use uuid::Uuid;

use crate::{
    error::AppError,
    models::{DetachTabRequest, DetachedWindowInfo, MergeTabRequest},
    session::SessionRegistry,
};

const MAX_DETACHED_WINDOWS: usize = 8;
pub const WORKSPACE_MERGE_TAB_EVENT: &str = "workspace-merge-tab";

struct DetachedWindowEntry {
    title: String,
    payload: Option<DetachTabRequest>,
    session_ids: Vec<String>,
    merging: bool,
}

#[derive(Default)]
pub struct DetachedWindowRegistry {
    windows: Mutex<HashMap<String, DetachedWindowEntry>>,
}

impl DetachedWindowRegistry {
    pub fn register(
        &self,
        label: String,
        request: DetachTabRequest,
    ) -> Result<DetachedWindowInfo, AppError> {
        let title = request.title.trim();
        if title.is_empty() || title.chars().count() > 128 {
            return Err(AppError::desktop(
                "DESKTOP-WINDOW-INVALID",
                "分离窗口标题无效",
                "detached window title is empty or exceeds 128 characters",
                false,
            ));
        }
        let session_ids: Vec<String> = request
            .sessions
            .iter()
            .map(|item| item.session_id.clone())
            .collect();
        let session_count = session_ids.len();
        let mut windows = self.windows.lock().map_err(|_| {
            AppError::desktop(
                "DESKTOP-WINDOW-FAILED",
                "多窗口管理服务暂时不可用",
                "detached window registry lock poisoned",
                true,
            )
        })?;
        if windows.len() >= MAX_DETACHED_WINDOWS {
            return Err(AppError::desktop(
                "DESKTOP-WINDOW-LIMIT",
                format!("最多支持同时分离 {MAX_DETACHED_WINDOWS} 个独立终端窗口"),
                format!("maximum of {MAX_DETACHED_WINDOWS} detached windows exceeded"),
                false,
            ));
        }
        let title_owned = title.to_owned();
        windows.insert(
            label.clone(),
            DetachedWindowEntry {
                title: title_owned.clone(),
                payload: Some(request),
                session_ids,
                merging: false,
            },
        );
        Ok(DetachedWindowInfo {
            label,
            title: title_owned,
            session_count,
        })
    }

    pub fn take_payload(&self, label: &str) -> Result<Option<DetachTabRequest>, AppError> {
        let mut windows = self.windows.lock().map_err(|_| {
            AppError::desktop(
                "DESKTOP-WINDOW-FAILED",
                "多窗口管理服务暂时不可用",
                "detached window registry lock poisoned",
                true,
            )
        })?;
        Ok(windows
            .get_mut(label)
            .and_then(|entry| entry.payload.take()))
    }

    pub fn mark_merging(&self, label: &str) -> Result<bool, AppError> {
        let mut windows = self.windows.lock().map_err(|_| {
            AppError::desktop(
                "DESKTOP-WINDOW-FAILED",
                "多窗口管理服务暂时不可用",
                "detached window registry lock poisoned",
                true,
            )
        })?;
        if let Some(entry) = windows.get_mut(label) {
            entry.merging = true;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    pub fn remove_on_close(&self, label: &str) -> Option<(bool, Vec<String>)> {
        let mut windows = self.windows.lock().ok()?;
        windows
            .remove(label)
            .map(|entry| (entry.merging, entry.session_ids))
    }

    pub fn list(&self) -> Result<Vec<DetachedWindowInfo>, AppError> {
        let windows = self.windows.lock().map_err(|_| {
            AppError::desktop(
                "DESKTOP-WINDOW-FAILED",
                "多窗口管理服务暂时不可用",
                "detached window registry lock poisoned",
                true,
            )
        })?;
        Ok(windows
            .iter()
            .map(|(label, entry)| DetachedWindowInfo {
                label: label.clone(),
                title: entry.title.clone(),
                session_count: entry.session_ids.len(),
            })
            .collect())
    }

    pub fn drain_labels(&self) -> Vec<String> {
        let Ok(mut windows) = self.windows.lock() else {
            return Vec::new();
        };
        windows.drain().map(|(label, _)| label).collect()
    }
}

pub fn detach_tab(
    app: &AppHandle,
    registry: &DetachedWindowRegistry,
    request: DetachTabRequest,
) -> Result<DetachedWindowInfo, AppError> {
    let label = format!("detached-{}", &Uuid::new_v4().simple().to_string()[..8]);
    let info = registry.register(label.clone(), request)?;
    let url = WebviewUrl::App(format!("index.html?window={label}").into());
    let window = WebviewWindowBuilder::new(app, &label, url)
        .title(format!("TerminalT · {}", info.title))
        .inner_size(1080.0, 700.0)
        .min_inner_size(800.0, 600.0)
        .resizable(true)
        .decorations(false)
        .build()
        .map_err(|error| {
            let _ = registry.remove_on_close(&label);
            AppError::desktop(
                "DESKTOP-WINDOW-FAILED",
                "无法创建独立终端窗口",
                error.to_string(),
                true,
            )
        })?;

    let app_handle = app.clone();
    let window_label = label.clone();
    window.on_window_event(move |event| {
        if let WindowEvent::CloseRequested { .. } = event {
            let registry = app_handle.state::<DetachedWindowRegistry>();
            if let Some((merging, session_ids)) = registry.remove_on_close(&window_label) {
                if !merging {
                    let sessions = app_handle.state::<SessionRegistry>();
                    for session_id in session_ids {
                        let _ = sessions.close(&session_id);
                    }
                }
            }
        }
    });

    Ok(info)
}

pub fn merge_tab(
    app: &AppHandle,
    registry: &DetachedWindowRegistry,
    request: MergeTabRequest,
) -> Result<(), AppError> {
    if !request.window_label.starts_with("detached-") {
        return Err(AppError::desktop(
            "DESKTOP-WINDOW-INVALID",
            "仅支持合并由工作区分离的独立窗口",
            format!("invalid detached window label {}", request.window_label),
            false,
        ));
    }
    let _ = registry.mark_merging(&request.window_label)?;

    if let Some(main_window) = app.get_webview_window("main") {
        let _ = main_window.unminimize();
        let _ = main_window.show();
        let _ = main_window.set_focus();
    }

    app.emit_to(
        "main",
        WORKSPACE_MERGE_TAB_EVENT,
        MergeTabRequest {
            window_label: request.window_label.clone(),
            tab_json: request.tab_json,
            sessions: request.sessions,
        },
    )
    .map_err(|error| {
        AppError::desktop(
            "DESKTOP-WINDOW-FAILED",
            "无法将标签合并回主窗口",
            error.to_string(),
            true,
        )
    })?;

    if let Some(detached) = app.get_webview_window(&request.window_label) {
        let _ = detached.close();
    } else {
        let _ = registry.remove_on_close(&request.window_label);
    }
    Ok(())
}

pub fn close_all_detached_windows(app: &AppHandle, registry: &DetachedWindowRegistry) {
    for label in registry.drain_labels() {
        if let Some(window) = app.get_webview_window(&label) {
            let _ = window.close();
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::models::{
        DetachTabRequest, DetachedSessionTransfer, SessionBackendKind, SessionStatus,
    };

    use super::{DetachedWindowRegistry, MAX_DETACHED_WINDOWS};

    fn sample_request(title: &str) -> DetachTabRequest {
        DetachTabRequest {
            tab_json: json!({ "id": "tab-1", "title": title }),
            title: title.to_owned(),
            sessions: vec![DetachedSessionTransfer {
                pane_id: "pane-1".to_owned(),
                session_id: "sess-1".to_owned(),
                title: title.to_owned(),
                backend: SessionBackendKind::Ssh,
                status: SessionStatus::Connected,
                started_at: "2026-12-04T00:00:00Z".to_owned(),
                reconnect_source_json: json!({ "kind": "request" }),
            }],
        }
    }

    #[test]
    fn detached_registry_enforces_limit_take_once_and_merge_semantics() {
        let registry = DetachedWindowRegistry::default();
        assert_eq!(
            registry
                .register("detached-bad".to_owned(), sample_request("   "))
                .unwrap_err()
                .code,
            "DESKTOP-WINDOW-INVALID"
        );

        for idx in 0..MAX_DETACHED_WINDOWS {
            let info = registry
                .register(
                    format!("detached-{idx}"),
                    sample_request(&format!("Tab {idx}")),
                )
                .unwrap();
            assert_eq!(info.session_count, 1);
        }
        assert_eq!(
            registry
                .register("detached-overflow".to_owned(), sample_request("Overflow"))
                .unwrap_err()
                .code,
            "DESKTOP-WINDOW-LIMIT"
        );
        assert_eq!(registry.list().unwrap().len(), MAX_DETACHED_WINDOWS);

        let first = registry.take_payload("detached-0").unwrap();
        assert!(first.is_some());
        assert!(registry.take_payload("detached-0").unwrap().is_none());

        assert!(registry.mark_merging("detached-0").unwrap());
        let (merging, sessions) = registry.remove_on_close("detached-0").unwrap();
        assert!(merging);
        assert_eq!(sessions, vec!["sess-1"]);

        let (merging_other, sessions_other) = registry.remove_on_close("detached-1").unwrap();
        assert!(!merging_other);
        assert_eq!(sessions_other, vec!["sess-1"]);

        let remaining = registry.drain_labels();
        assert_eq!(remaining.len(), MAX_DETACHED_WINDOWS - 2);
        assert!(registry.list().unwrap().is_empty());
    }
}
