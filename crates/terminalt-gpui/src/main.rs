mod assets;
mod bridge;
#[cfg(all(test, windows))]
mod dpi_tests;
mod interactive;
#[cfg(test)]
mod keyboard_tests;
mod text_field;
mod theme;
mod tree;

use std::{sync::Arc, time::Duration};

use bridge::{TokioBridge, default_app_dirs};
use gpui::{
    App, Application, Bounds, Context, Entity, Focusable, MouseButton, Subscription, Window,
    WindowBounds, WindowOptions, div, prelude::*, px, size,
};
use terminalt_core::{
    CoreEvent, CoreServices,
    local_pty::{detect_local_shells, start_local_session},
    models::{
        AuthType, ConnectionAssetSnapshot, ConnectionRequest, DetectedLocalShell, HostKeyAction,
        HostKeyApproval, HostKeyInspection, HostKeyStatus, SessionStatus, SshAlgorithmPolicy,
        StartLocalSessionRequest, TerminalEncoding,
    },
    ssh_client::{inspect_route_host_key, start_session},
};
use terminalt_terminal::{TerminalView, TerminalViewEvent};
use text_field::SimpleTextField;
use tokio::sync::mpsc;
use uuid::Uuid;

const MAX_EVENT_BATCH: usize = 128;

struct Workspace {
    core: Arc<CoreServices>,
    terminal: Entity<TerminalView>,
    _terminal_sub: Subscription,
    active_session_id: Option<String>,
    session_title: String,
    session_status: SessionStatus,
    status_message: Option<String>,
    detected_shells: Vec<DetectedLocalShell>,
    cwd_display: Option<String>,
    show_ssh_bar: bool,
    host_input: Entity<SimpleTextField>,
    port_input: Entity<SimpleTextField>,
    user_input: Entity<SimpleTextField>,
    secret_input: Entity<SimpleTextField>,
    challenge: Option<interactive::Challenge>,
    interactive: bool,
    pending_host_key: Option<(ConnectionRequest, HostKeyInspection)>,
    pending_asset_id: Option<String>,
    connecting_ssh: bool,
    operation: Option<(String, tokio::task::AbortHandle)>,
    assets: Option<ConnectionAssetSnapshot>,
    loading: bool,
    prompt: Option<String>,
    selected: usize,
    collapsed: std::collections::HashSet<String>,
    editor: Option<tree::Editor>,
    scroll: gpui::ScrollHandle,
    _filter_sub: Subscription,
    asset_filter: Entity<SimpleTextField>,
    asset_error: Option<String>,
}

impl Workspace {
    fn new(
        core: Arc<CoreServices>,
        mut event_rx: mpsc::Receiver<CoreEvent>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let terminal = cx.new(TerminalView::new);
        let focus = terminal.read(cx).focus_handle(cx);
        window.focus(&focus);

        let terminal_sub = cx.subscribe(&terminal, Self::on_terminal_event);
        let detected_shells = detect_local_shells();

        let host_input = cx.new(|cx| SimpleTextField::new("127.0.0.1", "主机地址", false, cx));
        let port_input = cx.new(|cx| SimpleTextField::new("22", "端口", false, cx));
        let user_input = cx.new(|cx| SimpleTextField::new("root", "用户名", false, cx));
        let secret_input = cx.new(|cx| SimpleTextField::new("", "SSH 密码", true, cx));
        let asset_filter = cx.new(|cx| SimpleTextField::new("", "筛选连接", false, cx));
        let filter_sub = cx.observe(&asset_filter, |view, _, cx| {
            view.select_first(cx);
            cx.notify();
        });
        // Foreground pump batching CoreEvents into GPUI state without starving frames.
        cx.spawn(async move |this, cx| {
            let mut batch = Vec::with_capacity(MAX_EVENT_BATCH);
            while let Some(first) = event_rx.recv().await {
                batch.push(first);
                while batch.len() < MAX_EVENT_BATCH {
                    match event_rx.try_recv() {
                        Ok(next) => batch.push(next),
                        Err(_) => break,
                    }
                }
                let drained = std::mem::take(&mut batch);
                let ok = this
                    .update(cx, |view, cx| {
                        view.handle_core_events(drained, cx);
                    })
                    .is_ok();
                if !ok {
                    break;
                }
            }
        })
        .detach();

        let mut view = Self {
            core,
            terminal,
            _terminal_sub: terminal_sub,
            active_session_id: None,
            session_title: "本地终端".to_owned(),
            session_status: SessionStatus::Disconnected,
            status_message: None,
            detected_shells,
            cwd_display: None,
            show_ssh_bar: false,
            host_input,
            port_input,
            user_input,
            secret_input,
            challenge: None,
            interactive: false,
            pending_host_key: None,
            pending_asset_id: None,
            connecting_ssh: false,
            assets: None,
            loading: false,
            prompt: None,
            selected: 0,
            collapsed: Default::default(),
            editor: None,
            scroll: gpui::ScrollHandle::new(),
            operation: None,
            _filter_sub: filter_sub,
            asset_filter,
            asset_error: None,
        };

        view.refresh(None, cx);
        view
    }

    fn on_terminal_event(
        &mut self,
        _emitter: Entity<TerminalView>,
        event: &TerminalViewEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            TerminalViewEvent::Input(bytes) => {
                if let Some(session_id) = self.active_session_id.as_deref()
                    && let Err(error) = self.core.sessions.write_data(session_id, bytes.clone())
                {
                    self.status_message = Some(format!("写入失败: {}", error.message));
                    cx.notify();
                }
            }
            TerminalViewEvent::Resize { columns, rows } => {
                if let Some(session_id) = self.active_session_id.as_deref() {
                    let _ = self.core.sessions.resize(session_id, *columns, *rows);
                }
            }
            TerminalViewEvent::TitleChanged(title) => {
                if !title.is_empty() {
                    self.session_title = title.clone();
                    cx.notify();
                }
            }
            TerminalViewEvent::CwdChanged(cwd) => {
                self.cwd_display = Some(cwd.clone());
                cx.notify();
            }
        }
    }

    fn handle_core_events(&mut self, events: Vec<CoreEvent>, cx: &mut Context<Self>) {
        let mut merged_output = Vec::new();
        for event in events {
            match event {
                CoreEvent::SessionOutput(payload) => {
                    if self.active_session_id.as_deref() == Some(payload.session_id.as_str()) {
                        merged_output.extend_from_slice(&payload.data);
                    }
                }
                CoreEvent::SessionStatus(payload) => {
                    if self.active_session_id.as_deref() == Some(payload.session_id.as_str()) {
                        self.session_status = payload.status;
                        self.status_message = payload.message;
                        if matches!(
                            payload.status,
                            SessionStatus::Disconnected | SessionStatus::Failed
                        ) {
                            self.active_session_id = None;
                        }
                        cx.notify();
                    }
                }
                CoreEvent::AuthenticationPrompt(payload) if self.current(&payload.operation_id) => {
                    self.challenge = Some(interactive::Challenge::new(payload, cx));
                    cx.notify();
                }
                CoreEvent::ConnectionProgress(payload) => {
                    if self.current(&payload.operation_id) {
                        self.session_status = payload.status;
                        self.status_message = Some(payload.message);
                        cx.notify();
                    }
                }
                _ => {}
            }
        }
        if !merged_output.is_empty() {
            self.terminal.update(cx, |term, cx| {
                term.feed_bytes(&merged_output, cx);
            });
        }
    }

    fn launch_local_shell(&mut self, shell_id: Option<String>, cx: &mut Context<Self>) {
        if let Some(old_id) = self.active_session_id.take() {
            let _ = self.core.sessions.close(&old_id);
        }
        self.cancel(cx);
        self.cwd_display = None;

        let selected = shell_id
            .and_then(|id| {
                self.detected_shells
                    .iter()
                    .find(|s| s.id == id && s.available)
                    .cloned()
            })
            .or_else(|| self.detected_shells.iter().find(|s| s.available).cloned());

        let (columns, rows) = self.terminal.read(cx).grid_size();
        let request = if let Some(shell) = selected {
            self.session_title = shell.name.clone();
            StartLocalSessionRequest {
                profile_id: None,
                title: Some(shell.name),
                executable: Some(shell.executable),
                args: Some(shell.args),
                working_directory: None,
                env: None,
                columns,
                rows,
            }
        } else {
            self.session_title = "默认本地终端".to_owned();
            StartLocalSessionRequest {
                profile_id: None,
                title: None,
                executable: None,
                args: None,
                working_directory: None,
                env: None,
                columns,
                rows,
            }
        };

        self.terminal.update(cx, |term, cx| {
            term.clear_terminal(cx);
        });
        self.session_status = SessionStatus::Connecting;
        self.status_message = Some("正在启动本地 ConPTY 终端...".to_owned());
        cx.notify();

        let core = Arc::clone(&self.core);
        let handle = core.tokio_handle.clone();
        let task = handle.spawn(async move {
            start_local_session(Arc::clone(&core), &core.local_profiles, request).await
        });

        cx.spawn(async move |this, cx| {
            let outcome = task.await;
            let _ = this.update(cx, |view, cx| match outcome {
                Ok(Ok(state)) => {
                    view.active_session_id = Some(state.id);
                    view.session_title = state.title;
                    view.session_status = state.status;
                    view.status_message = None;
                    cx.notify();
                }
                Ok(Err(error)) => {
                    view.session_status = SessionStatus::Failed;
                    view.status_message = Some(format!("{} ({})", error.message, error.code));
                    cx.notify();
                }
                Err(error) => {
                    view.session_status = SessionStatus::Failed;
                    view.status_message = Some(format!("启动任务异常: {error}"));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn begin_ssh_inspect(&mut self, save: bool, cx: &mut Context<Self>) {
        if self.connecting_ssh {
            return;
        }
        let host = self.host_input.read(cx).value().trim().to_owned();
        let port_str = self.port_input.read(cx).value();
        let port: u16 = match port_str.trim().parse() {
            Ok(p) if p > 0 => p,
            _ => {
                self.status_message = Some("端口无效，请输入 1～65535".to_owned());
                cx.notify();
                return;
            }
        };
        let username = self.user_input.read(cx).value().trim().to_owned();
        let auth_type = if self.interactive {
            AuthType::KeyboardInteractive
        } else {
            AuthType::Password
        };
        if save {
            self.refresh(
                Some(assets::Change::Save(Box::new(assets::profile(
                    host, port, username, auth_type,
                )))),
                cx,
            );
            return;
        }
        let secret = self.secret_input.read(cx).value();
        self.secret_input.update(cx, |field, cx| field.clear(cx));

        let (columns, rows) = self.terminal.read(cx).grid_size();
        let request = ConnectionRequest {
            name: format!("{username}@{host}:{port}"),
            host,
            port,
            username,
            auth_type,
            password: (!self.interactive && !secret.is_empty()).then_some(secret),
            private_key_path: None,
            certificate_path: None,
            private_key_passphrase: None,
            agent_key_fingerprint: None,
            proxy: None,
            jump_hosts: Vec::new(),
            columns,
            rows,
            timeout_seconds: 15,
            keepalive_enabled: true,
            keepalive_seconds: 30,
            forward_agent: false,
            startup_command: None,
            term_type: "xterm-256color".to_owned(),
            send_env: Vec::new(),
            encoding: TerminalEncoding::Utf8,
            compression: false,
            algorithm_policy: SshAlgorithmPolicy::Strict,
        };

        self.pending_asset_id = None;
        self.inspect(request, cx);
    }

    fn inspect(&mut self, request: ConnectionRequest, cx: &mut Context<Self>) {
        self.connecting_ssh = true;
        self.pending_host_key = None;
        self.session_status = SessionStatus::HostKeyCheck;
        self.status_message = Some("正在校验服务器主机指纹...".to_owned());
        cx.notify();

        let core = Arc::clone(&self.core);
        let operation_id = Uuid::new_v4().to_string();
        let token = operation_id.clone();
        let known_hosts_path = core.known_hosts_path();
        let req_clone = request.clone();
        let core_for_task = Arc::clone(&core);
        let task = core.spawn(async move {
            inspect_route_host_key(core_for_task, operation_id, req_clone, known_hosts_path).await
        });

        self.operation = Some((token.clone(), task.abort_handle()));
        cx.spawn(async move |this, cx| {
            let outcome = task.await;
            let _ = this.update(cx, |view, cx| {
                if !view.current(&token) {
                    return;
                }
                view.challenge = None;
                view.operation = None;
                match outcome {
                    Ok(Ok(inspection)) => {
                        if inspection.status == HostKeyStatus::Trusted {
                            let approval = HostKeyApproval {
                                fingerprint_sha256: inspection.fingerprint_sha256,
                                action: HostKeyAction::UseTrusted,
                            };
                            view.connect_ssh_with_approval(request, approval, cx);
                        } else {
                            view.status_message = Some(match inspection.status {
                                HostKeyStatus::Unknown => {
                                    "首次连接：请确认服务器主机指纹".to_owned()
                                }
                                HostKeyStatus::Changed => "警告：服务器主机指纹已变化！".to_owned(),
                                HostKeyStatus::Trusted => String::new(),
                            });
                            view.pending_host_key = Some((request, inspection));
                            cx.notify();
                        }
                    }
                    Ok(Err(error)) => {
                        view.connecting_ssh = false;
                        view.session_status = SessionStatus::Failed;
                        view.status_message = Some(format!("{} ({})", error.message, error.code));
                        cx.notify();
                    }
                    Err(_) => {
                        view.connecting_ssh = false;
                        view.status_message = Some("指纹检查失败".into());
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn approve_pending_host_key(&mut self, action: HostKeyAction, cx: &mut Context<Self>) {
        let Some((request, inspection)) = self.pending_host_key.take() else {
            return;
        };
        let approval = HostKeyApproval {
            fingerprint_sha256: inspection.fingerprint_sha256,
            action,
        };
        self.connect_ssh_with_approval(request, approval, cx);
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        self.challenge = None;
        if let Some((id, task)) = self.operation.take() {
            let _ = self.core.auth_broker.cancel_operation(&id);
            task.abort();
        }
        self.prompt = None;
        self.secret_input.update(cx, |field, cx| field.clear(cx));
        self.pending_asset_id = None;
        self.show_ssh_bar = false;
        self.session_status = if self.active_session_id.is_some() {
            SessionStatus::Connected
        } else {
            SessionStatus::Disconnected
        };
        self.pending_host_key = None;
        self.connecting_ssh = false;
        self.status_message = Some("已取消 SSH 连接".to_owned());
        cx.notify();
    }

    fn connect_ssh_with_approval(
        &mut self,
        request: ConnectionRequest,
        approval: HostKeyApproval,
        cx: &mut Context<Self>,
    ) {
        self.connecting_ssh = true;
        self.session_status = SessionStatus::Authenticating;
        self.status_message = Some("正在建立 SSH 会话...".to_owned());
        cx.notify();

        let core = Arc::clone(&self.core);
        let operation_id = Uuid::new_v4().to_string();
        let token = operation_id.clone();
        let known_hosts_path = core.known_hosts_path();
        let core_for_task = Arc::clone(&core);
        let task = core.spawn(async move {
            start_session(
                core_for_task,
                operation_id,
                request,
                approval,
                known_hosts_path,
            )
            .await
        });

        self.operation = Some((token.clone(), task.abort_handle()));
        cx.spawn(async move |this, cx| {
            let outcome = task.await;
            let _ = this.update(cx, |view, cx| {
                if !view.current(&token) {
                    if let Ok(Ok(state)) = outcome {
                        let _ = view.core.sessions.close(&state.id);
                    }
                    return;
                }
                view.challenge = None;
                view.operation = None;
                view.connecting_ssh = false;
                match outcome {
                    Ok(Ok(state)) => {
                        if let Some(old) = view.active_session_id.take() {
                            let _ = view.core.sessions.close(&old);
                        }
                        view.terminal.update(cx, |term, cx| term.clear_terminal(cx));
                        view.cwd_display = None;
                        if let Some(id) = view.pending_asset_id.take() {
                            view.refresh(Some(assets::Change::Connected(id)), cx);
                        }
                        view.active_session_id = Some(state.id);
                        view.session_title = state.title;
                        view.session_status = state.status;
                        view.status_message = None;
                        view.show_ssh_bar = false;
                        cx.notify();
                    }
                    Ok(Err(error)) => {
                        view.session_status = SessionStatus::Failed;
                        view.status_message = Some(format!("{} ({})", error.message, error.code));
                        cx.notify();
                    }
                    Err(error) => {
                        view.session_status = SessionStatus::Failed;
                        view.status_message = Some(format!("SSH 连接任务异常: {error}"));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn status_badge(&self) -> (&'static str, gpui::Hsla) {
        match self.session_status {
            SessionStatus::Connected => ("已连接", theme::success()),
            SessionStatus::Connecting => ("连接中", theme::accent_bright()),
            SessionStatus::HostKeyCheck => ("指纹校验", theme::warning()),
            SessionStatus::Authenticating => ("认证中", theme::accent_bright()),
            SessionStatus::Disconnected => ("已断开", theme::text_muted()),
            SessionStatus::Failed => ("失败", theme::danger()),
        }
    }

    fn action_button(
        id: &'static str,
        label: impl Into<gpui::SharedString>,
        primary: bool,
    ) -> gpui::Stateful<gpui::Div> {
        div()
            .id(id)
            .flex()
            .items_center()
            .h(px(28.0))
            .px(px(10.0))
            .rounded(px(7.0))
            .border_1()
            .border_color(if primary {
                theme::accent_bright()
            } else {
                theme::border_subtle()
            })
            .bg(if primary {
                theme::accent()
            } else {
                theme::bg_elevated()
            })
            .text_size(px(12.0))
            .text_color(theme::text_primary())
            .cursor_pointer()
            .child(label.into())
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(e) = &self.editor {
            return self.editor_view(e, window, cx);
        }
        if let Some(challenge) = &self.challenge {
            return challenge.dialog(window, cx);
        }
        let (status_label, status_color) = self.status_badge();
        let (cols, rows) = self.terminal.read(cx).grid_size();

        let busy = self.connecting_ssh || self.prompt.is_some();
        if self.prompt.is_some() {
            window.focus(&self.secret_input.read(cx).focus_handle(cx));
        } else if busy
            || (!self.show_ssh_bar
                && !self
                    .asset_filter
                    .read(cx)
                    .focus_handle(cx)
                    .is_focused(window))
        {
            window.focus(&self.terminal.read(cx).focus_handle(cx));
        }
        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .h(px(40.0))
            .px(px(12.0))
            .bg(theme::bg_surface())
            .border_b_1()
            .border_color(theme::border_subtle())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        div()
                            .text_size(px(13.0))
                            .text_color(theme::text_primary())
                            .child("TerminalT GPUI"),
                    )
                    .child(
                        div()
                            .px(px(8.0))
                            .py(px(2.0))
                            .rounded(px(6.0))
                            .bg(theme::bg_elevated())
                            .border_1()
                            .border_color(status_color)
                            .text_size(px(11.0))
                            .text_color(status_color)
                            .child(format!("● {status_label}")),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(theme::text_secondary())
                            .child(self.session_title.clone()),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        Self::action_button("btn-local", "重开本地终端", false).on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|view, _, _, cx| view.launch_local_shell(None, cx)),
                        ),
                    )
                    .child(
                        Self::action_button(
                            "btn-ssh-toggle",
                            if busy {
                                "取消"
                            } else if self.show_ssh_bar {
                                "收起 SSH"
                            } else {
                                "SSH 直连"
                            },
                            true,
                        )
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |view, _, _, cx| {
                                if view.show_ssh_bar || busy {
                                    view.cancel(cx);
                                } else {
                                    view.show_ssh_bar = true;
                                }
                                cx.notify();
                            }),
                        ),
                    ),
            );

        let ssh_bar = (self.show_ssh_bar && !busy).then(|| {
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .px(px(12.0))
                .py(px(8.0))
                .bg(theme::bg_elevated())
                .border_b_1()
                .border_color(theme::border_subtle())
                .child(div().w(px(145.0)).child(self.host_input.clone()))
                .child(div().w(px(72.0)).child(self.port_input.clone()))
                .child(div().w(px(100.0)).child(self.user_input.clone()))
                .child(
                    Self::action_button("password", "密码", !self.interactive)
                        .on_click(cx.listener(|v, _, w, cx| v.mode(false, w, cx))),
                )
                .child(
                    Self::action_button("interactive", "交互", self.interactive)
                        .on_click(cx.listener(|v, _, w, cx| v.mode(true, w, cx))),
                )
                .when(!self.interactive, |d| {
                    d.child(div().w(px(130.0)).child(self.secret_input.clone()))
                })
                .child(
                    Self::action_button("save", "保存", false)
                        .on_click(cx.listener(|v, _, _, cx| v.begin_ssh_inspect(true, cx))),
                )
                .child(
                    Self::action_button(
                        "btn-ssh-connect",
                        if self.connecting_ssh {
                            "连接中..."
                        } else {
                            "连接"
                        },
                        true,
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|view, _, _, cx| view.begin_ssh_inspect(false, cx)),
                    ),
                )
        });

        let prompt = self.prompt.as_ref().map(|id| {
            let name = self
                .assets
                .as_ref()
                .and_then(|a| a.connections.iter().find(|p| &p.id == id))
                .map(|p| {
                    format!(
                        "{} · {}@{}:{}  临时凭据",
                        p.name, p.username, p.host, p.port
                    )
                })
                .unwrap_or_default();
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .p(px(8.))
                .text_size(px(12.))
                .child(div().truncate().child(name))
                .child(div().w(px(180.)).child(self.secret_input.clone()))
                .child(
                    Self::action_button("submit", "连接", true)
                        .on_click(cx.listener(|v, _, _, cx| v.submit_secret(cx))),
                )
        });
        let host_key_banner = self.pending_host_key.as_ref().map(|(_, info)| {
            let is_changed = info.status == HostKeyStatus::Changed;
            let accent_border = if is_changed {
                theme::danger()
            } else {
                theme::warning()
            };
            let title = if is_changed {
                "警告：服务器主机指纹已变化，可能存在中间人风险"
            } else {
                "首次连接该服务器，请核对主机指纹"
            };
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .px(px(12.0))
                .py(px(10.0))
                .bg(theme::bg_elevated())
                .border_b_1()
                .border_color(accent_border)
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(accent_border)
                        .child(title),
                )
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(theme::text_primary())
                        .child(format!(
                            "目标: {}:{}  算法: {}  指纹: {}",
                            info.host, info.port, info.algorithm, info.fingerprint_sha256
                        )),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            Self::action_button("btn-hk-cancel", "取消", false).on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|view, _, _, cx| view.cancel(cx)),
                            ),
                        )
                        .child(
                            Self::action_button(
                                "btn-hk-approve",
                                if is_changed {
                                    "确认替换并连接"
                                } else {
                                    "信任并保存"
                                },
                                !is_changed,
                            )
                            .when(is_changed, |d| {
                                d.border_color(theme::danger()).text_color(theme::danger())
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |view, _, _, cx| {
                                    let action = if is_changed {
                                        HostKeyAction::ReplaceChanged
                                    } else {
                                        HostKeyAction::TrustNew
                                    };
                                    view.approve_pending_host_key(action, cx);
                                }),
                            ),
                        ),
                )
        });

        let footer = div()
            .flex()
            .items_center()
            .justify_between()
            .h(px(24.0))
            .px(px(12.0))
            .bg(theme::bg_surface())
            .border_t_1()
            .border_color(theme::border_subtle())
            .text_size(px(11.0))
            .text_color(theme::text_muted())
            .child(
                self.status_message
                    .clone()
                    .or_else(|| self.cwd_display.clone().map(|cwd| format!("CWD: {cwd}")))
                    .unwrap_or_else(|| "就绪".to_owned()),
            )
            .child(format!("{cols}×{rows}"));

        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(theme::bg_app())
            .text_color(theme::text_primary())
            .capture_key_down(cx.listener(Self::keys))
            .child(header)
            .children(prompt)
            .children(ssh_bar)
            .children(host_key_banner)
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h(px(0.0))
                    .child(self.sidebar(window, cx))
                    .child(div().flex_1().min_w(px(0.)).child(self.terminal.clone())),
            )
            .child(footer)
    }
}

fn main() {
    let bridge = TokioBridge::new().expect("failed to initialize Tokio runtime");
    let (data_dir, download_dir) = default_app_dirs();
    let (core, event_rx) = bridge.start_core_services(data_dir, download_dir);
    let shutdown_core = Arc::clone(&core);

    Application::new().run(move |cx: &mut App| {
        cx.set_global(bridge);
        let bounds = Bounds::centered(None, size(px(1120.0), px(720.0)), cx);
        let core_for_view = Arc::clone(&core);
        let mut event_rx_opt = Some(event_rx);

        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(800.0), px(600.0))),
                ..Default::default()
            },
            move |window, cx| {
                let rx = event_rx_opt.take().expect("event receiver already taken");
                cx.new(|cx| {
                    let mut view = Workspace::new(core_for_view, rx, window, cx);
                    view.launch_local_shell(None, cx);
                    view
                })
            },
        )
        .expect("failed to open TerminalT GPUI window");

        let shutdown_on_close = Arc::clone(&shutdown_core);
        cx.on_window_closed(move |cx| {
            if cx.windows().is_empty() {
                let bridge = cx.global::<TokioBridge>();
                let _ = bridge
                    .runtime
                    .block_on(shutdown_on_close.shutdown_bounded(Duration::from_secs(2)));
                cx.quit();
            }
        })
        .detach();

        cx.activate(true);
    });
}
