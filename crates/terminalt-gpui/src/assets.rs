use super::*;
use crate::tree::Row;
use terminalt_core::{
    assets::DEFAULT_GROUP_ID,
    error::AppError,
    models::{GroupNameRequest, JumpHostRequest, SaveConnectionRequest},
};

pub(super) enum Change {
    Save(Box<SaveConnectionRequest>),
    Favorite(String, bool),
    Connected(String),
    Group(GroupNameRequest),
    Delete(String, bool),
    Metadata {
        id: String,
        name: String,
        note: String,
        group: String,
    },
}

pub(super) fn profile(
    host: String,
    port: u16,
    username: String,
    auth_type: AuthType,
) -> SaveConnectionRequest {
    SaveConnectionRequest {
        id: None,
        name: format!("{username}@{host}:{port}"),
        host,
        port,
        username,
        auth_type,
        secret: None,
        remember_credential: false,
        private_key_path: None,
        certificate_path: None,
        agent_key_fingerprint: None,
        identity_id: None,
        proxy: None,
        jump_host_ids: vec![],
        environment_tag: None,
        tags: vec![],
        favorite: false,
        forward_agent: false,
        startup_command: None,
        term_type: "xterm-256color".into(),
        send_env: vec![],
        encoding: TerminalEncoding::Utf8,
        compression: false,
        algorithm_policy: SshAlgorithmPolicy::Strict,
        group_id: DEFAULT_GROUP_ID.into(),
        note: None,
        timeout_seconds: 15,
    }
}

fn resolve(
    core: &CoreServices,
    id: &str,
    secret: Option<String>,
) -> Result<ConnectionRequest, AppError> {
    let mut route = core.assets.connection_route_requests(id, secret)?;
    let mut target = route
        .pop()
        .ok_or_else(|| AppError::validation("未找到连接目标"))?;
    if !route.is_empty() {
        let known = core.known_hosts.list()?;
        for connection in route {
            let record = known
                .iter()
                .find(|r| r.host == connection.host && r.port == connection.port)
                .ok_or_else(|| AppError::validation("请先单独连接并核对跳板机指纹"))?;
            target.jump_hosts.push(JumpHostRequest {
                connection,
                expected_fingerprint: record.fingerprint_sha256.clone(),
            });
        }
    }
    Ok(target)
}

impl Workspace {
    pub(super) fn current(&self, id: &str) -> bool {
        self.operation
            .as_ref()
            .is_some_and(|(token, _)| token == id)
    }

    pub(super) fn refresh(&mut self, change: Option<Change>, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        self.loading = true;
        self.asset_error = None;
        cx.notify();
        let core = self.core.clone();
        let task = core.tokio_handle.clone().spawn_blocking(move || {
            match change {
                Some(Change::Save(req)) => {
                    core.assets.save_connection(*req)?;
                }
                Some(Change::Favorite(id, value)) => {
                    core.assets.toggle_connection_favorite(&id, value)?;
                }
                Some(Change::Connected(id)) => core.assets.mark_connected(&id)?,
                Some(Change::Group(req)) => {
                    core.assets.save_group(req)?;
                }
                Some(Change::Metadata {
                    id,
                    name,
                    note,
                    group,
                }) => core
                    .assets
                    .update_connection_metadata(&id, &name, &note, &group)?,
                Some(Change::Delete(id, true)) => core.assets.delete_connection(&id)?,
                Some(Change::Delete(id, false)) => core.assets.delete_group(&id)?,
                None => {}
            }
            core.assets.snapshot()
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |view, cx| {
                view.loading = false;
                match result {
                    Ok(Ok(snapshot)) => {
                        view.editor = None;
                        view.assets = Some(snapshot);
                        view.select_first(cx);
                    }
                    Ok(Err(e)) => view.asset_error = Some(e.message),
                    Err(_) => view.asset_error = Some("资产读取失败".into()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn saved(&mut self, id: String, secret: Option<String>, cx: &mut Context<Self>) {
        if self.connecting_ssh {
            return;
        }
        self.cancel(cx);
        self.connecting_ssh = true;
        self.status_message = Some("正在读取连接配置".into());
        let token = Uuid::new_v4().to_string();
        let core = self.core.clone();
        let key = id.clone();
        let task = core
            .tokio_handle
            .clone()
            .spawn_blocking(move || resolve(&core, &key, secret));
        self.operation = Some((token.clone(), task.abort_handle()));
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |view, cx| {
                if !view.current(&token) {
                    return;
                }
                view.operation = None;
                view.connecting_ssh = false;
                match result {
                    Ok(Ok(mut request)) => {
                        (request.columns, request.rows) =
                            view.active().terminal.read(cx).grid_size();
                        view.pending_asset_id = Some(id);
                        view.inspect(request, cx);
                    }
                    Ok(Err(e)) if e.code == "CREDENTIAL-MISSING" => {
                        view.prompt = Some(id);
                        view.status_message = Some("需要临时凭据".into());
                    }
                    Ok(Err(e)) => view.status_message = Some(e.message),
                    Err(_) => view.status_message = Some("读取连接失败".into()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn submit_secret(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.prompt.clone() {
            let value = self.secret_input.read(cx).value();
            if !value.is_empty() {
                self.saved(id, Some(value), cx);
            }
        }
    }

    pub(super) fn select_first(&mut self, cx: &App) {
        self.selected = self
            .matches(cx)
            .iter()
            .position(|r| matches!(r, Row::Server(..)))
            .unwrap_or_default();
        self.scroll.scroll_to_item(self.selected);
    }

    pub(super) fn matches(&self, cx: &App) -> Vec<Row<'_>> {
        self.assets
            .as_ref()
            .map(|data| tree::rows(data, &self.collapsed, &self.asset_filter.read(cx).value()))
            .unwrap_or_default()
    }

    fn toggle(&mut self, id: String, i: usize, cx: &mut Context<Self>) {
        if self.asset_filter.read(cx).value().trim().is_empty() && !self.collapsed.remove(&id) {
            self.collapsed.insert(id);
        }
        self.selected = i;
        cx.notify();
    }

    pub(super) fn keys(
        &mut self,
        event: &gpui::KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.tab_keys(event, w, cx) {
            return;
        }
        let k = &event.keystroke;
        let search = self.asset_filter.read(cx).focus_handle(cx);
        let fields = [
            &self.host_input,
            &self.port_input,
            &self.user_input,
            &self.secret_input,
        ];
        let focused = fields
            .iter()
            .position(|field| field.read(cx).focus_handle(cx).is_focused(w));
        match k.key.as_str() {
            "escape"
                if self.connecting_ssh
                    || self.prompt.is_some()
                    || self.show_ssh_bar
                    || search.is_focused(w) =>
            {
                self.cancel(cx);
                w.focus(&self.active().terminal.read(cx).focus_handle(cx));
            }
            "enter" if self.pending_host_key.is_some() && k.modifiers.control && !event.is_held => {
                if self
                    .pending_host_key
                    .as_ref()
                    .is_some_and(|(_, info)| info.status == HostKeyStatus::Unknown)
                {
                    self.approve_pending_host_key(HostKeyAction::TrustNew, cx);
                }
            }
            _ if self.connecting_ssh => {}
            "enter" if self.prompt.is_some() => self.submit_secret(cx),
            _ if self.prompt.is_some() => return,
            "f" if k.modifiers.control && k.modifiers.shift => w.focus(&search),
            "n" if k.modifiers.control && k.modifiers.shift => {
                self.show_ssh_bar = true;
                w.focus(&fields[0].read(cx).focus_handle(cx));
            }
            "i" if self.show_ssh_bar
                && focused.is_some()
                && k.modifiers.control
                && k.modifiers.shift =>
            {
                self.mode(!self.interactive, w, cx)
            }
            "tab" if self.show_ssh_bar && focused.is_some() => {
                let count = if self.interactive { 3 } else { 4 };
                let i = (focused.unwrap_or_default()
                    + if k.modifiers.shift { count - 1 } else { 1 })
                    % count;
                w.focus(&fields[i].read(cx).focus_handle(cx));
            }
            "enter" if focused.is_some() && self.show_ssh_bar => self.begin_ssh_inspect(false, cx),
            "s" if focused.is_some() && self.show_ssh_bar && k.modifiers.control => {
                self.begin_ssh_inspect(true, cx)
            }
            "f2" if search.is_focused(w) => self.edit(Some(self.selected), w, cx),
            "up" | "down" | "enter" if search.is_focused(w) => {
                let rows = self.matches(cx);
                if k.key == "enter" {
                    if !self.loading
                        && let Some(row) = rows.get(self.selected)
                    {
                        match row {
                            Row::Folder(g, _) => self.toggle(g.id.clone(), self.selected, cx),
                            Row::Server(p, _) => self.saved(p.id.clone(), None, cx),
                        }
                    }
                } else if k.key == "up" {
                    self.selected = self.selected.saturating_sub(1)
                } else {
                    self.selected = (self.selected + 1).min(rows.len().saturating_sub(1))
                }
                self.scroll.scroll_to_item(self.selected);
            }
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    pub(super) fn sidebar(&self, w: &Window, cx: &mut Context<Self>) -> gpui::Div {
        let rows = self.matches(cx);
        let busy = self.connecting_ssh || self.prompt.is_some() || self.loading;
        div()
            .flex()
            .flex_col()
            .w(px(if w.viewport_size().width < px(960.) {
                188.
            } else {
                236.
            }))
            .flex_shrink_0()
            .p(px(10.))
            .gap(px(8.))
            .bg(theme::bg_surface())
            .border_r_1()
            .border_color(theme::border_subtle())
            .text_size(px(12.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(format!("连接资产  {}", rows.len()))
                    .child(
                        Self::action_button(
                            "refresh",
                            if self.loading { "读取中" } else { "刷新" },
                            false,
                        )
                        .on_click(cx.listener(|v, _, _, cx| v.refresh(None, cx))),
                    ),
            )
            .child(self.asset_filter.clone())
            .child(
                Self::action_button("new-group", "新建分组", false)
                    .on_click(cx.listener(|v, _, w, cx| v.edit(None, w, cx))),
            )
            .children(
                self.asset_error
                    .clone()
                    .map(|e| div().text_color(theme::danger()).child(e)),
            )
            .when(rows.is_empty() && !self.loading, |d| {
                d.child(
                    div().text_color(theme::text_secondary()).child(
                        if self
                            .assets
                            .as_ref()
                            .is_some_and(|s| s.connections.is_empty())
                        {
                            "暂无连接"
                        } else {
                            "无匹配结果"
                        },
                    ),
                )
            })
            .child(
                div()
                    .id("assets")
                    .flex_1()
                    .min_h(px(0.))
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .when(busy, |d| d.opacity(0.55))
                    .children(rows.into_iter().enumerate().map(|(i, row)| {
                        let edit = div()
                            .id(("edit", i))
                            .text_color(theme::text_secondary())
                            .p(px(4.))
                            .child("编辑")
                            .when(!busy, |d| {
                                d.cursor_pointer().on_click(
                                    cx.listener(move |v, _, w, cx| v.edit(Some(i), w, cx)),
                                )
                            });
                        let (p, depth) = match row {
                            Row::Server(p, depth) => (p, depth),
                            Row::Folder(g, depth) => {
                                let id = g.id.clone();
                                let folded = self.collapsed.contains(&id)
                                    && self.asset_filter.read(cx).value().trim().is_empty();
                                return div()
                                    .id(("folder", i))
                                    .flex()
                                    .items_center()
                                    .h(px(32.))
                                    .pl(px(depth as f32 * 8.))
                                    .when(i == self.selected, |d| {
                                        d.bg(theme::bg_elevated())
                                            .border_l_2()
                                            .border_color(theme::accent())
                                    })
                                    .child(
                                        div()
                                            .id(("toggle", i))
                                            .flex_1()
                                            .truncate()
                                            .child(format!(
                                                "{} {}",
                                                if folded { "▸" } else { "▾" },
                                                g.name
                                            ))
                                            .when(!busy, |d| {
                                                d.cursor_pointer().on_click(cx.listener(
                                                    move |v, _, _, cx| v.toggle(id.clone(), i, cx),
                                                ))
                                            }),
                                    )
                                    .when(g.id != DEFAULT_GROUP_ID, |d| d.child(edit));
                            }
                        };
                        let id = p.id.clone();
                        let star = id.clone();
                        let favorite = p.favorite;
                        div()
                            .id(("row", i))
                            .flex()
                            .items_center()
                            .h(px(48.))
                            .rounded(px(7.))
                            .pl(px(depth as f32 * 6.))
                            .when(i == self.selected, |d| {
                                d.bg(theme::bg_elevated())
                                    .border_l_2()
                                    .border_color(theme::accent())
                            })
                            .hover(|d| d.bg(theme::bg_elevated()))
                            .child(
                                div()
                                    .id(("open", i))
                                    .flex_1()
                                    .min_w(px(0.))
                                    .when(!busy, |d| {
                                        d.cursor_pointer().on_click(cx.listener(
                                            move |v, _, _, cx| v.saved(id.clone(), None, cx),
                                        ))
                                    })
                                    .child(div().truncate().child(p.name.clone()))
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(px(11.))
                                            .text_color(theme::text_secondary())
                                            .child(format!("{}@{}:{}", p.username, p.host, p.port)),
                                    ),
                            )
                            .child(edit)
                            .child(
                                div()
                                    .id(("star", i))
                                    .p(px(5.))
                                    .text_color(if favorite {
                                        theme::warning()
                                    } else {
                                        theme::text_secondary()
                                    })
                                    .child(if favorite { "★" } else { "☆" })
                                    .when(!busy, |d| {
                                        d.cursor_pointer().on_click(cx.listener(
                                            move |v, _, _, cx| {
                                                v.refresh(
                                                    Some(Change::Favorite(star.clone(), !favorite)),
                                                    cx,
                                                )
                                            },
                                        ))
                                    }),
                            )
                    })),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_password_target_requires_temporary_secret_and_never_persists_it() {
        let dir = tempfile::tempdir().unwrap();
        let bridge = TokioBridge::new().unwrap();
        let (core, _rx) = bridge.start_core_services(dir.path().into(), dir.path().into());
        let p = core
            .assets
            .save_connection(profile(
                "example.test".into(),
                2222,
                "dev".into(),
                AuthType::Password,
            ))
            .unwrap();
        assert!(p.credential_ref.is_none());
        assert!(matches!(resolve(&core,&p.id,None),Err(e) if e.code=="CREDENTIAL-MISSING"));
        let request = resolve(&core, &p.id, Some("temporary-test-value".into())).unwrap();
        assert_eq!(request.port, 2222);
        assert!(request.password.is_some());
        core.assets.toggle_connection_favorite(&p.id, true).unwrap();
        core.assets.mark_connected(&p.id).unwrap();
        let snapshot = core.assets.snapshot().unwrap();
        assert!(snapshot.connections[0].favorite);
        assert!(snapshot.connections[0].last_connected_at.is_some());
        assert!(
            !std::fs::read_to_string(dir.path().join("connections.json"))
                .unwrap()
                .contains("temporary-test-value")
        );
        assert!(resolve(&core, &p.id, None).is_err());
    }

    #[test]
    fn invalid_target_never_creates_asset() {
        let dir = tempfile::tempdir().unwrap();
        let bridge = TokioBridge::new().unwrap();
        let (core, _rx) = bridge.start_core_services(dir.path().into(), dir.path().into());
        assert!(
            core.assets
                .save_connection(profile(String::new(), 0, "dev".into(), AuthType::Password))
                .is_err()
        );
        assert!(core.assets.snapshot().unwrap().connections.is_empty());
    }

    #[test]
    fn interactive_profile_resolves_without_a_password() {
        let dir = tempfile::tempdir().unwrap();
        let bridge = TokioBridge::new().unwrap();
        let (core, _rx) = bridge.start_core_services(dir.path().into(), dir.path().into());
        let saved = core
            .assets
            .save_connection(profile(
                "example.test".into(),
                22,
                "dev".into(),
                AuthType::KeyboardInteractive,
            ))
            .unwrap();
        let mut request = resolve(&core, &saved.id, None).unwrap();
        request.validate().unwrap();
        assert_eq!(request.auth_type, AuthType::KeyboardInteractive);
        assert!(request.password.is_none() && saved.credential_ref.is_none());
    }
}
