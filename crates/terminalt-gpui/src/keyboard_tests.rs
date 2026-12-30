use super::*;
use russh::{
    Channel, ChannelId,
    keys::{Algorithm, PrivateKey},
    server::{self, Auth, Msg, Response, Session},
};
use std::borrow::Cow;

#[derive(Default)]
struct Loopback {
    second: bool,
    channel: Option<Channel<Msg>>,
}

impl server::Handler for Loopback {
    type Error = russh::Error;
    async fn auth_keyboard_interactive<'a>(
        &'a mut self,
        _: &str,
        _: &str,
        answer: Option<Response<'a>>,
    ) -> Result<Auth, Self::Error> {
        if let Some(mut values) = answer {
            if self.second {
                return Ok(if values.next().as_deref() == Some(b"42") {
                    Auth::Accept
                } else {
                    Auth::reject()
                });
            }
            if values.next().as_deref() != Some(b"dev") {
                return Ok(Auth::reject());
            }
            self.second = true;
        }
        Ok(Auth::Partial {
            name: Cow::Borrowed("Test"),
            instructions: Cow::Borrowed(""),
            prompts: Cow::Owned(vec![(
                Cow::Borrowed(if self.second { "Code" } else { "Account" }),
                !self.second,
            )]),
        })
    }
    async fn channel_open_session(
        &mut self,
        c: Channel<Msg>,
        reply: server::ChannelOpenHandle,
        _: &mut Session,
    ) -> Result<(), Self::Error> {
        self.channel = Some(c);
        reply.accept().await;
        Ok(())
    }
    async fn pty_request(
        &mut self,
        id: ChannelId,
        _: &str,
        _: u32,
        _: u32,
        _: u32,
        _: u32,
        _: &[(russh::Pty, u32)],
        s: &mut Session,
    ) -> Result<(), Self::Error> {
        s.channel_success(id)
    }
    async fn shell_request(&mut self, id: ChannelId, s: &mut Session) -> Result<(), Self::Error> {
        s.channel_success(id)
    }
}

async fn listen() -> (u16, tokio::task::JoinHandle<()>) {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    let config = Arc::new(server::Config {
        keys: vec![PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap()],
        auth_rejection_time_initial: Some(Duration::ZERO),
        ..Default::default()
    });
    (
        port,
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let config = config.clone();
                tokio::spawn(async move {
                    if let Ok(session) =
                        server::run_stream(config, stream, Loopback::default()).await
                    {
                        let _ = session.await;
                    }
                });
            }
        }),
    )
}

#[track_caller]
fn wait_for(
    cx: &mut gpui::VisualTestContext,
    view: &Entity<Workspace>,
    ready: impl Fn(&Workspace) -> bool,
) {
    let start = std::time::Instant::now();
    loop {
        cx.run_until_parked();
        if cx.update(|_, cx| ready(view.read(cx))) {
            return;
        }
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "window did not reach expected state"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[gpui::test]
fn keyboard_flow(cx: &mut gpui::TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let bridge = TokioBridge::new().unwrap();
    let (core, rx) = bridge.start_core_services(dir.path().into(), dir.path().into());
    let (view, cx) = cx.add_window_view(|w, cx| Workspace::new(core.clone(), rx, w, cx));
    let minimum = size(px(800.), px(600.));
    cx.simulate_resize(minimum);
    cx.run_until_parked();
    cx.update(|w, _| assert_eq!(w.viewport_size(), minimum));
    cx.simulate_keystrokes("ctrl-shift-n");
    cx.update(|w, cx| {
        let v = view.read(cx);
        assert!(v.show_ssh_bar);
        assert!(v.host_input.read(cx).focus_handle(cx).is_focused(w));
    });
    cx.simulate_keystrokes("shift-tab");
    cx.update(|w, cx| {
        assert!(
            view.read(cx)
                .secret_input
                .read(cx)
                .focus_handle(cx)
                .is_focused(w)
        )
    });
    cx.simulate_keystrokes("ctrl-shift-i tab");
    cx.update(|w, cx| {
        let v = view.read(cx);
        assert!(v.interactive);
        assert!(v.host_input.read(cx).focus_handle(cx).is_focused(w));
    });
    cx.simulate_keystrokes("escape");
    cx.update(|w, cx| {
        assert!(
            view.read(cx)
                .active()
                .terminal
                .read(cx)
                .focus_handle(cx)
                .is_focused(w)
        )
    });
    let (port, listener) = bridge.runtime.block_on(listen());
    #[cfg(windows)]
    let local = {
        cx.simulate_keystrokes("ctrl-shift-t");
        wait_for(cx, &view, |v| v.active().id.is_some());
        cx.update(|_, cx| view.read(cx).active().id.clone().unwrap())
    };
    cx.simulate_keystrokes("ctrl-shift-n tab backspace backspace");
    cx.simulate_input(&port.to_string());
    for cancel in [true, false] {
        if !cancel {
            cx.simulate_keystrokes("ctrl-shift-n");
        }
        cx.simulate_keystrokes("enter");
        wait_for(cx, &view, |v| v.pending_host_key.is_some());
        cx.simulate_keystrokes("enter");
        cx.update(|_, cx| assert!(view.read(cx).pending_host_key.is_some()));
        cx.simulate_keystrokes("ctrl-enter");
        wait_for(cx, &view, |v| v.challenge.is_some());
        cx.simulate_input("dev");
        cx.simulate_keystrokes("enter");
        wait_for(cx, &view, |v| v.challenge.is_some());
        if cancel {
            cx.simulate_keystrokes("escape");
            cx.update(|w, cx| {
                let v = view.read(cx);
                assert!(v.operation.is_none() && v.challenge.is_none());
                assert!(v.active().terminal.read(cx).focus_handle(cx).is_focused(w));
            });
            assert!(core.known_hosts.list().unwrap().is_empty());
        } else {
            cx.simulate_input("42");
            cx.simulate_keystrokes("enter");
            wait_for(cx, &view, |v| !v.connecting_ssh && v.active().id.is_some());
            cx.update(|w, cx| {
                assert!(
                    view.read(cx)
                        .active()
                        .terminal
                        .read(cx)
                        .focus_handle(cx)
                        .is_focused(w)
                )
            });
            assert_eq!(core.known_hosts.list().unwrap().len(), 1);
        }
    }
    #[cfg(windows)]
    {
        let ssh = cx.update(|_, cx| {
            let v = view.read(cx);
            assert_eq!(v.tabs.len(), 2);
            v.active().id.clone().unwrap()
        });
        assert_ne!(local, ssh);
        cx.simulate_keystrokes("ctrl-tab");
        cx.update(|w, cx| {
            view.update(cx, |v, cx| {
                assert_eq!(v.active().id.as_ref(), Some(&local));
                assert!(v.active().terminal.read(cx).focus_handle(cx).is_focused(w));
                v.handle_core_events(
                    vec![CoreEvent::SessionOutput(
                        terminalt_core::models::SessionOutputPayload {
                            session_id: ssh.clone(),
                            data: b"background-marker".to_vec(),
                        },
                    )],
                    cx,
                );
                assert!(
                    !v.active()
                        .terminal
                        .read(cx)
                        .export_scrollback_text()
                        .contains("background-marker")
                );
            })
        });
        cx.simulate_keystrokes("ctrl-shift-tab");
        cx.update(|_, cx| {
            assert!(
                view.read(cx)
                    .active()
                    .terminal
                    .read(cx)
                    .export_scrollback_text()
                    .contains("background-marker")
            )
        });
        cx.simulate_keystrokes("ctrl-shift-w");
        assert!(!core.sessions.contains(&ssh).unwrap());
        assert!(core.sessions.contains(&local).unwrap());
        cx.simulate_keystrokes("ctrl-shift-w");
        assert!(!core.sessions.contains(&local).unwrap());
        cx.update(|_, cx| assert!(view.read(cx).empty));
    }
    listener.abort();
    bridge
        .runtime
        .block_on(core.shutdown_bounded(Duration::from_secs(2)))
        .unwrap();
}
