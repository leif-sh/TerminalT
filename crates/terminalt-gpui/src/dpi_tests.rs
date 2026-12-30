use super::*;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows_sys::Win32::{
    Foundation::RECT,
    UI::WindowsAndMessaging::{GetClientRect, GetWindowRect, SendMessageW, WM_DPICHANGED},
};

fn simulate_dpi(hwnd: std::num::NonZeroIsize, dpi: i32) {
    let handle = hwnd.get() as *mut std::ffi::c_void;
    let mut bounds = RECT::default();
    let mut client = RECT::default();
    // Only the test window owns this handle. The synchronous call keeps RECT alive.
    unsafe {
        assert_ne!(GetWindowRect(handle, &mut bounds), 0);
        assert_ne!(GetClientRect(handle, &mut client), 0);
        bounds.right += 800 * dpi / 96 - client.right;
        bounds.bottom += 600 * dpi / 96 - client.bottom;
        SendMessageW(
            handle,
            WM_DPICHANGED,
            (dpi | dpi << 16) as usize,
            std::ptr::addr_of!(bounds) as isize,
        );
    }
}

#[test]
#[ignore = "requires an interactive Windows desktop and native GPUI renderer"]
fn native_dpi_flow() {
    let dir = tempfile::tempdir().unwrap();
    let bridge = TokioBridge::new().unwrap();
    let (core, rx) = bridge.start_core_services(dir.path().into(), dir.path().into());
    let (tx, results) = std::sync::mpsc::sync_channel(12);
    Application::new().run(move |cx| {
        let window = cx
            .open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                        None,
                        size(px(900.), px(660.)),
                        cx,
                    ))),
                    window_min_size: Some(size(px(800.), px(600.))),
                    ..Default::default()
                },
                move |w, cx| cx.new(|cx| Workspace::new(core, rx, w, cx)),
            )
            .unwrap();
        let hwnd = window
            .update(cx, |_, w, _| {
                let RawWindowHandle::Win32(handle) =
                    HasWindowHandle::window_handle(w).unwrap().as_raw()
                else {
                    unreachable!()
                };
                eprintln!("initial scale {}", w.scale_factor());
                handle.hwnd
            })
            .unwrap();
        cx.spawn(async move |cx| {
            for dpi in [96, 120, 144, 96] {
                gpui::Timer::after(Duration::from_millis(150)).await;
                simulate_dpi(hwnd, dpi);
                for key in ["ctrl-shift-n", "tab", "escape"] {
                    gpui::Timer::after(Duration::from_millis(150)).await;
                    cx.update_window(window.into(), |_, w, cx| {
                        w.dispatch_keystroke(gpui::Keystroke::parse(key).unwrap(), cx);
                    })
                    .unwrap();
                    gpui::Timer::after(Duration::from_millis(150)).await;
                    window
                        .update(cx, |v, w, cx| {
                            let expected = match key {
                                "ctrl-shift-n" => v.host_input.read(cx).focus_handle(cx),
                                "tab" => v.port_input.read(cx).focus_handle(cx),
                                _ => v.active().terminal.read(cx).focus_handle(cx),
                            };
                            let grid = v.active().terminal.read(cx).grid_size();
                            eprintln!(
                                "{dpi} {key} scale={} viewport={:?} grid={grid:?}",
                                w.scale_factor(),
                                w.viewport_size()
                            );
                            tx.send((
                                dpi,
                                key,
                                w.scale_factor(),
                                w.viewport_size(),
                                grid,
                                expected.is_focused(w),
                            ))
                            .unwrap();
                        })
                        .unwrap();
                }
            }
            cx.update(|cx| cx.quit()).unwrap();
        })
        .detach();
    });
    let samples: Vec<_> = results.try_iter().collect();
    assert_eq!(samples.len(), 12);
    let open_grid = samples[0].4;
    let closed_grid = samples[2].4;
    assert!(closed_grid.1 > open_grid.1);
    for (dpi, key, scale, viewport, grid, focused) in samples {
        assert_eq!(scale, dpi as f32 / 96.);
        assert_eq!(viewport, size(px(800.), px(600.)));
        assert!(grid.0 > 0 && grid.1 > 0);
        assert_eq!(
            grid,
            if key == "escape" {
                closed_grid
            } else {
                open_grid
            }
        );
        assert!(focused, "focus lost after {key} at {dpi} DPI");
    }
}
