use std::ops::Range;

use gpui::{
    App, Bounds, Context, CursorStyle, Element, ElementId, ElementInputHandler, Entity,
    EntityInputHandler, FocusHandle, Focusable, GlobalElementId, InspectorElementId, IntoElement,
    KeyDownEvent, LayoutId, MouseButton, MouseDownEvent, Pixels, Point, SharedString, Style,
    UTF16Selection, Window, div, prelude::*, px, relative,
};
use zeroize::Zeroizing;

use crate::theme;

pub struct SimpleTextField {
    focus_handle: FocusHandle,
    value: Zeroizing<String>,
    placeholder: SharedString,
    masked: bool,
    preedit: Zeroizing<String>,
}

impl SimpleTextField {
    pub fn new(
        initial: &str,
        placeholder: impl Into<SharedString>,
        masked: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
            value: Zeroizing::new(initial.to_owned()),
            placeholder: placeholder.into(),
            masked,
            preedit: Zeroizing::default(),
        }
    }

    pub fn value(&self) -> String {
        self.value.as_str().to_owned()
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.value = Zeroizing::new(String::new());
        self.preedit.clear();
        cx.notify();
    }

    fn display_text(&self) -> (String, bool) {
        if self.value.is_empty() && self.preedit.is_empty() {
            return (self.placeholder.to_string(), true);
        }
        let mut shown = if self.masked {
            "•".repeat(self.value.chars().count())
        } else {
            self.value.as_str().to_owned()
        };
        if self.masked {
            shown.push_str(&"•".repeat(self.preedit.chars().count()));
        } else if !self.preedit.is_empty() {
            shown.push_str(&self.preedit);
        }
        (shown, false)
    }

    fn on_mouse_down(
        &mut self,
        _event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus_handle);
        cx.notify();
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        if !self.preedit.is_empty() {
            return;
        }
        let mods = event.keystroke.modifiers;
        let key = event.keystroke.key.as_str();
        match key {
            "backspace" => {
                self.value.pop();
                cx.stop_propagation();
                cx.notify();
            }
            "v" | "V" if mods.control && !mods.alt => {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    let cleaned: String = text
                        .chars()
                        .filter(|c| *c != '\r' && *c != '\n' && *c != '\0')
                        .collect();
                    self.value.push_str(&cleaned);
                    cx.stop_propagation();
                    cx.notify();
                }
            }
            _ => {}
        }
    }
}

impl Focusable for SimpleTextField {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl EntityInputHandler for SimpleTextField {
    fn text_for_range(
        &mut self,
        _range: Range<usize>,
        adjusted_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let end = self.preedit.encode_utf16().count();
        adjusted_range.replace(0..end);
        Some(self.preedit.to_string())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let end = self.preedit.encode_utf16().count();
        Some(UTF16Selection {
            range: end..end,
            reversed: false,
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        (!self.preedit.is_empty()).then(|| 0..self.preedit.encode_utf16().count())
    }

    fn unmark_text(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if !self.preedit.is_empty() {
            self.preedit.clear();
            cx.notify();
        }
    }

    fn replace_text_in_range(
        &mut self,
        _range: Option<Range<usize>>,
        new_text: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.preedit.clear();
        let cleaned: String = new_text
            .chars()
            .filter(|c| *c != '\r' && *c != '\n' && *c != '\0')
            .collect();
        if !cleaned.is_empty() {
            self.value.push_str(&cleaned);
        }
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _range: Option<Range<usize>>,
        new_text: &str,
        _new_selected_range: Option<Range<usize>>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.preedit.clear();
        self.preedit.push_str(new_text);
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        _range: Range<usize>,
        bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        Some(bounds)
    }

    fn character_index_for_point(
        &mut self,
        _point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.preedit.encode_utf16().count())
    }
}

struct InputHandlerBinder {
    field: Entity<SimpleTextField>,
}

impl IntoElement for InputHandlerBinder {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for InputHandlerBinder {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.0).into();
        style.size.height = px(0.0).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Self::PrepaintState {
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus = self.field.read(cx).focus_handle.clone();
        window.handle_input(
            &focus,
            ElementInputHandler::new(bounds, self.field.clone()),
            cx,
        );
    }
}

impl Render for SimpleTextField {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.focus_handle.is_focused(window);
        let (text, is_placeholder) = self.display_text();
        let border = if focused {
            theme::border_active()
        } else {
            theme::border_subtle()
        };
        let text_color = if is_placeholder {
            theme::text_muted()
        } else {
            theme::text_primary()
        };

        div()
            .id(self.placeholder.clone())
            .flex()
            .flex_col()
            .justify_center()
            .h(px(30.0))
            .px(px(10.0))
            .rounded(px(7.0))
            .bg(theme::bg_app())
            .border_1()
            .border_color(border)
            .cursor(CursorStyle::IBeam)
            .track_focus(&self.focus_handle)
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_key_down(cx.listener(Self::on_key_down))
            .overflow_hidden()
            .text_size(px(12.0))
            .text_color(text_color)
            .child(text)
            .child(InputHandlerBinder { field: cx.entity() })
    }
}
