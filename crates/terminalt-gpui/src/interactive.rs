use super::*;
use terminalt_core::models::{
    AuthenticationPromptAnswer, AuthenticationPromptPayload, AuthenticationPromptResponse,
};

pub(super) struct Challenge {
    prompt: AuthenticationPromptPayload,
    inputs: Vec<Entity<SimpleTextField>>,
    index: usize,
    focus: gpui::FocusHandle,
}

fn remote(text: &str) -> String {
    text.chars()
        .take(4096)
        .filter(|c| {
            *c == '\n'
                || (!c.is_control() && !matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
        })
        .collect()
}

fn response(
    prompt: AuthenticationPromptPayload,
    values: impl Iterator<Item = String>,
) -> AuthenticationPromptResponse {
    AuthenticationPromptResponse {
        operation_id: prompt.operation_id,
        prompt_id: prompt.prompt_id,
        answers: prompt
            .prompts
            .into_iter()
            .zip(values)
            .map(|(p, value)| AuthenticationPromptAnswer { id: p.id, value })
            .collect(),
    }
}

impl Challenge {
    pub(super) fn new(prompt: AuthenticationPromptPayload, cx: &mut Context<Workspace>) -> Self {
        let inputs = prompt
            .prompts
            .iter()
            .map(|p| {
                cx.new(|cx| {
                    SimpleTextField::new("", if p.echo { "回答" } else { "保密回答" }, !p.echo, cx)
                })
            })
            .collect();
        Self {
            prompt,
            inputs,
            index: 0,
            focus: cx.focus_handle(),
        }
    }

    pub(super) fn dialog(&self, w: &mut Window, cx: &mut Context<Workspace>) -> gpui::Div {
        let input = self.inputs.get(self.index);
        let focus = input.map_or_else(|| self.focus.clone(), |i| i.read(cx).focus_handle(cx));
        w.focus(&focus);
        let p = &self.prompt;
        let last = self.index + 1 >= self.inputs.len();
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(theme::bg_app())
            .text_color(theme::text_primary())
            .text_size(px(13.))
            .track_focus(&self.focus)
            .capture_key_down(cx.listener(|v, e: &gpui::KeyDownEvent, _, cx| {
                match e.keystroke.key.as_str() {
                    "escape" => v.cancel(cx),
                    "tab" => v.navigate(e.keystroke.modifiers.shift, cx),
                    "enter" => {
                        if !e.is_held {
                            v.advance(cx)
                        }
                    }
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .w(px(500.))
                    .max_h(px(520.))
                    .p(px(18.))
                    .gap(px(12.))
                    .bg(theme::bg_surface())
                    .border_1()
                    .border_color(theme::border_subtle())
                    .rounded(px(14.))
                    .child(
                        div()
                            .text_color(theme::accent_bright())
                            .child("SSH 交互认证"),
                    )
                    .child(div().truncate().child(p.connection_title.clone()))
                    .child(
                        div()
                            .max_h(px(80.))
                            .id("destination")
                            .overflow_y_scroll()
                            .child(p.target.clone()),
                    )
                    .child(
                        div()
                            .id(gpui::SharedString::from(format!(
                                "{}-{}",
                                p.prompt_id, self.index
                            )))
                            .min_h(px(0.))
                            .max_h(px(220.))
                            .overflow_y_scroll()
                            .text_color(theme::text_secondary())
                            .child(remote(&p.name))
                            .child(remote(&p.instructions))
                            .children(p.prompts.get(self.index).map(|q| {
                                div()
                                    .mt(px(10.))
                                    .text_color(theme::text_primary())
                                    .child(format!(
                                        "{} / {}   {}",
                                        self.index + 1,
                                        self.inputs.len(),
                                        remote(&q.text)
                                    ))
                            })),
                    )
                    .children(input.cloned())
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap(px(8.))
                            .child(
                                Workspace::action_button("cancel-auth", "取消", false)
                                    .on_click(cx.listener(|v, _, _, cx| v.cancel(cx))),
                            )
                            .when(self.index > 0, |d| {
                                d.child(
                                    Workspace::action_button("back", "上一项", false)
                                        .on_click(cx.listener(|v, _, _, cx| v.navigate(true, cx))),
                                )
                            })
                            .child(
                                Workspace::action_button(
                                    "submit-auth",
                                    if last { "提交" } else { "下一项" },
                                    true,
                                )
                                .on_click(cx.listener(|v, _, _, cx| v.advance(cx))),
                            ),
                    ),
            )
    }
}

impl Workspace {
    pub(super) fn mode(&mut self, interactive: bool, w: &mut Window, cx: &mut Context<Self>) {
        if self.interactive != interactive {
            self.secret_input.update(cx, |f, cx| f.clear(cx));
            self.interactive = interactive;
        }
        let field = if interactive {
            &self.user_input
        } else {
            &self.secret_input
        };
        w.focus(&field.read(cx).focus_handle(cx));
        cx.notify();
    }

    fn navigate(&mut self, back: bool, cx: &mut Context<Self>) {
        if let Some(round) = &mut self.challenge {
            let count = round.inputs.len().max(1);
            round.index = (round.index + if back { count - 1 } else { 1 }) % count;
            cx.notify();
        }
    }

    fn advance(&mut self, cx: &mut Context<Self>) {
        let Some(round) = self.challenge.as_ref() else {
            return;
        };
        if round.index + 1 < round.inputs.len() {
            self.navigate(false, cx);
            return;
        }
        let Some(round) = self.challenge.take() else {
            return;
        };
        if !self.current(&round.prompt.operation_id) {
            cx.notify();
            return;
        }
        let reply = response(
            round.prompt,
            round.inputs.into_iter().map(|i| {
                i.update(cx, |field, cx| {
                    let value = field.value();
                    field.clear(cx);
                    value
                })
            }),
        );
        self.status_message = Some(match self.core.auth_broker.respond(reply) {
            Ok(()) => "正在验证，等待服务器响应".into(),
            Err(e) => {
                self.cancel(cx);
                e.message
            }
        });
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use terminalt_core::{authentication::AuthenticationBroker, models::AuthenticationPromptField};

    #[test]
    fn answers_stay_bound_to_their_round() {
        let broker = AuthenticationBroker::default();
        let bridge = TokioBridge::new().unwrap();
        for count in [2, 0, 1] {
            let ids: Vec<_> = (0..count).map(|i| i.to_string()).collect();
            let pending = broker.register("op", ids.clone()).unwrap();
            let prompt = AuthenticationPromptPayload {
                operation_id: "op".into(),
                prompt_id: pending.prompt_id().into(),
                connection_title: "test".into(),
                target: "dev@example.test".into(),
                name: String::new(),
                instructions: String::new(),
                prompts: ids
                    .iter()
                    .map(|id| AuthenticationPromptField {
                        id: id.clone(),
                        text: String::new(),
                        echo: id == "0",
                    })
                    .collect(),
            };
            let reply = response(prompt, ids.iter().cloned());
            if count == 1 {
                broker.cancel_operation("op").unwrap();
                assert!(broker.respond(reply).is_err());
                assert!(bridge.runtime.block_on(pending.wait()).is_err());
            } else {
                broker.respond(reply.clone()).unwrap();
                assert_eq!(bridge.runtime.block_on(pending.wait()).unwrap(), ids);
                assert!(broker.respond(reply).is_err());
            }
        }
    }

    #[test]
    fn server_text_is_bounded_and_preserves_lines() {
        assert_eq!(remote("a\r\n\u{202e}b\0"), "a\nb");
        assert_eq!(remote(&"界".repeat(5000)).chars().count(), 4096);
    }
}
