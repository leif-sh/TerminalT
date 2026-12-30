use super::*;
use terminalt_core::models::SessionState;

pub(super) struct Tab {
    pub terminal: Entity<TerminalView>,
    _subscription: Subscription,
    pub id: Option<String>,
    pub title: String,
    pub status: SessionStatus,
    pub cwd: Option<String>,
    pub message: Option<String>,
}

impl Tab {
    pub fn new(cx: &mut Context<Workspace>) -> Self {
        let terminal = cx.new(TerminalView::new);
        let subscription = cx.subscribe(&terminal, Workspace::on_terminal_event);
        Self {
            terminal,
            _subscription: subscription,
            id: None,
            title: "空闲".into(),
            status: SessionStatus::Disconnected,
            cwd: None,
            message: None,
        }
    }
    pub fn attach(&mut self, state: SessionState) {
        self.id = Some(state.id);
        self.title = state.title;
        self.status = state.status;
        self.message = None;
    }
}

impl Workspace {
    pub(super) fn active(&self) -> &Tab {
        &self.tabs[self.index]
    }

    fn activate(&mut self, i: usize, cx: &mut Context<Self>) {
        self.index = i;
        self.status_message = None;
        self.tab_scroll.scroll_to_item(i);
        cx.notify();
    }

    pub(super) fn open_tab(&mut self, cx: &mut Context<Self>) {
        if !self.empty {
            self.tabs.push(Tab::new(cx));
        }
        self.empty = false;
        self.activate(self.tabs.len() - 1, cx);
    }

    fn close_tab(&mut self, i: usize, cx: &mut Context<Self>) {
        if let Some(id) = &self.tabs[i].id
            && let Err(e) = self.core.sessions.close(id)
        {
            self.status_message = Some(e.message);
            cx.notify();
            return;
        }
        self.tabs.remove(i);
        if self.tabs.is_empty() {
            self.tabs.push(Tab::new(cx));
            self.empty = true;
        }
        self.activate(
            if i < self.index {
                self.index - 1
            } else {
                self.index.min(self.tabs.len() - 1)
            },
            cx,
        );
    }

    pub(super) fn tab_keys(
        &mut self,
        event: &gpui::KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let k = &event.keystroke;
        if !k.modifiers.control || k.modifiers.alt || self.connecting_ssh || self.prompt.is_some() {
            return false;
        }
        match k.key.as_str() {
            "tab" => {
                let n = self.tabs.len();
                self.activate(
                    (self.index + if k.modifiers.shift { n - 1 } else { 1 }) % n,
                    cx,
                );
            }
            "t" if k.modifiers.shift => {
                if !event.is_held {
                    self.launch_local_shell(None, cx)
                }
            }
            "w" if k.modifiers.shift => {
                if !event.is_held && !self.empty {
                    self.close_tab(self.index, cx)
                }
            }
            _ => return false,
        }
        w.focus(&self.active().terminal.read(cx).focus_handle(cx));
        cx.stop_propagation();
        true
    }

    pub(super) fn tab_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let busy = self.connecting_ssh || self.prompt.is_some();
        div()
            .id("tabs")
            .flex()
            .flex_shrink_0()
            .h(px(34.))
            .bg(theme::bg_surface())
            .overflow_x_scroll()
            .track_scroll(&self.tab_scroll)
            .text_size(px(12.))
            .children(self.tabs.iter().enumerate().map(|(i, tab)| {
                let active = i == self.index;
                let state = match tab.status {
                    SessionStatus::Connected => "●",
                    SessionStatus::Disconnected => "○",
                    SessionStatus::Failed => "!",
                    _ => "…",
                };
                div()
                    .id(("tab", i))
                    .flex()
                    .items_center()
                    .flex_shrink_0()
                    .w(px(150.))
                    .px(px(8.))
                    .border_r_1()
                    .border_color(theme::border_subtle())
                    .text_color(theme::text_secondary())
                    .when(active, |d| {
                        d.bg(theme::bg_elevated())
                            .border_b_2()
                            .border_color(theme::accent())
                            .text_color(theme::text_primary())
                    })
                    .child(
                        div()
                            .id(("select-tab", i))
                            .flex_1()
                            .min_w(px(0.))
                            .truncate()
                            .child(format!("{state}  {}", tab.title))
                            .when(!busy, |d| {
                                d.cursor_pointer().on_click(cx.listener(move |v, _, w, cx| {
                                    v.activate(i, cx);
                                    w.focus(&v.active().terminal.read(cx).focus_handle(cx))
                                }))
                            }),
                    )
                    .when(!self.empty && !busy, |d| {
                        d.child(
                            div()
                                .id(("close-tab", i))
                                .px(px(6.))
                                .cursor_pointer()
                                .hover(|d| d.text_color(theme::danger()))
                                .child("×")
                                .on_click(cx.listener(move |v, _, w, cx| {
                                    v.close_tab(i, cx);
                                    w.focus(&v.active().terminal.read(cx).focus_handle(cx))
                                })),
                        )
                    })
            }))
    }
}
