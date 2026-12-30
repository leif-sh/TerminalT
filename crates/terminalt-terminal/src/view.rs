use std::ops::Range;

use alacritty_terminal::{
    index::{Column, Line, Point},
    selection::SelectionType,
    term::{TermMode, cell::Flags},
    vte::ansi::{Color, CursorShape, NamedColor},
};
use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, Element, ElementId, ElementInputHandler,
    Entity, EntityInputHandler, EventEmitter, FocusHandle, Focusable, Font, FontStyle, FontWeight,
    GlobalElementId, Hsla, InspectorElementId, IntoElement, KeyDownEvent, LayoutId, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, PaintQuad, Pixels, Point as GpuiPoint,
    ScrollDelta, ScrollWheelEvent, ShapedLine, SharedString, Style, TextRun, UTF16Selection,
    UnderlineStyle, Window, div, fill, point, prelude::*, px, relative, size,
};

use crate::{
    colors::{TerminalPalette, resolve_color},
    emulator::{DEFAULT_SCROLLING_HISTORY, TerminalEmulator},
    input::{encode_paste, keystroke_to_terminal_bytes},
};

const DEFAULT_COLUMNS: u16 = 100;
const DEFAULT_ROWS: u16 = 30;
const DEFAULT_FONT_FAMILY: &str = "Cascadia Mono";
const DEFAULT_FONT_SIZE: f32 = 14.0;
const LINE_HEIGHT_RATIO: f32 = 1.38;

#[derive(Clone, Debug)]
pub enum TerminalViewEvent {
    Input(Vec<u8>),
    Resize { columns: u16, rows: u16 },
    TitleChanged(String),
    CwdChanged(String),
}

pub struct TerminalView {
    focus_handle: FocusHandle,
    emulator: TerminalEmulator,
    palette: TerminalPalette,
    font_family: SharedString,
    font_size: Pixels,
    cell_width: Pixels,
    line_height: Pixels,
    last_bounds: Option<Bounds<Pixels>>,
    is_selecting: bool,
    preedit_text: String,
    preedit_selected_range: Range<usize>,
    scroll_pixel_remainder: f32,
}

impl TerminalView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let font_size = px(DEFAULT_FONT_SIZE);
        Self {
            focus_handle: cx.focus_handle(),
            emulator: TerminalEmulator::new(
                DEFAULT_COLUMNS,
                DEFAULT_ROWS,
                DEFAULT_SCROLLING_HISTORY,
            ),
            palette: TerminalPalette::default(),
            font_family: SharedString::from(DEFAULT_FONT_FAMILY),
            font_size,
            cell_width: px(8.4),
            line_height: (font_size * LINE_HEIGHT_RATIO).ceil(),
            last_bounds: None,
            is_selecting: false,
            preedit_text: String::new(),
            preedit_selected_range: 0..0,
            scroll_pixel_remainder: 0.0,
        }
    }

    pub fn feed_bytes(&mut self, bytes: &[u8], cx: &mut Context<Self>) {
        let result = self.emulator.feed(bytes);
        for reply in result.pty_writes {
            cx.emit(TerminalViewEvent::Input(reply));
        }
        if let Some(title) = result.title_changed {
            cx.emit(TerminalViewEvent::TitleChanged(title));
        }
        if let Some(cwd) = result.cwd_changed {
            cx.emit(TerminalViewEvent::CwdChanged(cwd));
        }
        cx.notify();
    }

    pub fn clear_terminal(&mut self, cx: &mut Context<Self>) {
        self.emulator.clear();
        cx.notify();
    }

    pub fn copy_selection(&self, cx: &mut Context<Self>) -> bool {
        if let Some(text) = self.emulator.selected_text() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            true
        } else {
            false
        }
    }

    pub fn paste_clipboard(&mut self, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            let encoded = encode_paste(&text, self.emulator.mode());
            if !encoded.is_empty() {
                self.emulator.clear_selection();
                self.emulator.scroll_to_bottom();
                cx.emit(TerminalViewEvent::Input(encoded));
                cx.notify();
            }
        }
    }

    pub fn grid_size(&self) -> (u16, u16) {
        (self.emulator.columns(), self.emulator.rows())
    }

    pub fn cwd(&self) -> Option<&str> {
        self.emulator.cwd()
    }

    pub fn is_composing_ime(&self) -> bool {
        !self.preedit_text.is_empty()
    }

    pub fn export_scrollback_text(&self) -> String {
        self.emulator.export_scrollback_text()
    }

    fn position_to_cell(
        &self,
        position: GpuiPoint<Pixels>,
    ) -> Option<(usize, usize, alacritty_terminal::index::Side)> {
        let bounds = self.last_bounds?;
        let rel_x = (position.x - bounds.left()).max(px(0.0));
        let rel_y = (position.y - bounds.top()).max(px(0.0));
        let col_f = (rel_x / self.cell_width).max(0.0);
        let row_f = (rel_y / self.line_height).max(0.0);
        let col =
            (col_f.floor() as usize).min(usize::from(self.emulator.columns()).saturating_sub(1));
        let row = (row_f.floor() as usize).min(usize::from(self.emulator.rows()).saturating_sub(1));
        let side = if col_f.fract() >= 0.5 {
            alacritty_terminal::index::Side::Right
        } else {
            alacritty_terminal::index::Side::Left
        };
        Some((col, row, side))
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus_handle);
        if let Some((col, row, side)) = self.position_to_cell(event.position) {
            let selection_type = match event.click_count {
                2 => SelectionType::Semantic,
                3.. => SelectionType::Lines,
                _ => SelectionType::Simple,
            };
            self.is_selecting = true;
            self.emulator
                .start_selection(col, row, selection_type, side);
            cx.notify();
        }
    }

    fn on_right_mouse_down(
        &mut self,
        _event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus_handle);
        self.paste_clipboard(cx);
    }

    fn on_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_selecting
            && let Some((col, row, side)) = self.position_to_cell(event.position)
        {
            self.emulator.update_selection(col, row, side);
            cx.notify();
        }
    }

    fn on_mouse_up(
        &mut self,
        _event: &MouseUpEvent,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
        self.is_selecting = false;
    }

    fn on_scroll_wheel(
        &mut self,
        event: &ScrollWheelEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let delta_lines = match event.delta {
            ScrollDelta::Lines(lines) => (lines.y * 3.0).round() as i32,
            ScrollDelta::Pixels(pixels) => {
                let line_h = f32::from(self.line_height).max(1.0);
                let total = self.scroll_pixel_remainder + f32::from(pixels.y) / line_h;
                let whole = total.trunc() as i32;
                self.scroll_pixel_remainder = total - whole as f32;
                whole
            }
        };
        if delta_lines != 0 {
            self.emulator.scroll_lines(delta_lines);
            cx.notify();
        }
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        if !self.preedit_text.is_empty() {
            return;
        }
        let mods = event.keystroke.modifiers;
        let key = event.keystroke.key.as_str();

        // Copy / Paste shortcuts
        if mods.control && mods.shift && !mods.alt {
            if key.eq_ignore_ascii_case("c") {
                self.copy_selection(cx);
                cx.stop_propagation();
                return;
            }
            if key.eq_ignore_ascii_case("v") {
                self.paste_clipboard(cx);
                cx.stop_propagation();
                return;
            }
        }
        if mods.control
            && !mods.shift
            && !mods.alt
            && key.eq_ignore_ascii_case("c")
            && self.copy_selection(cx)
        {
            self.emulator.clear_selection();
            cx.stop_propagation();
            cx.notify();
            return;
        }

        if let Some(bytes) = keystroke_to_terminal_bytes(&event.keystroke, self.emulator.mode()) {
            self.emulator.clear_selection();
            self.emulator.scroll_to_bottom();
            cx.emit(TerminalViewEvent::Input(bytes));
            cx.stop_propagation();
            cx.notify();
        }
    }

    fn offset_from_utf16(&self, utf16_offset: usize) -> usize {
        let mut utf8 = 0;
        let mut u16_count = 0;
        for ch in self.preedit_text.chars() {
            if u16_count >= utf16_offset {
                break;
            }
            u16_count += ch.len_utf16();
            utf8 += ch.len_utf8();
        }
        utf8
    }

    fn offset_to_utf16(&self, utf8_offset: usize) -> usize {
        let clamped = utf8_offset.min(self.preedit_text.len());
        self.preedit_text[..clamped].encode_utf16().count()
    }

    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(range.start)..self.offset_to_utf16(range.end)
    }

    fn range_from_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_from_utf16(range.start)..self.offset_from_utf16(range.end)
    }
}

impl EventEmitter<TerminalViewEvent> for TerminalView {}

impl Focusable for TerminalView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl EntityInputHandler for TerminalView {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        adjusted_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range_utf16);
        let safe_start = range.start.min(self.preedit_text.len());
        let safe_end = range.end.clamp(safe_start, self.preedit_text.len());
        let safe = safe_start..safe_end;
        adjusted_range.replace(self.range_to_utf16(&safe));
        Some(self.preedit_text[safe].to_owned())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.range_to_utf16(&self.preedit_selected_range),
            reversed: false,
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        (!self.preedit_text.is_empty()).then(|| 0..self.preedit_text.encode_utf16().count())
    }

    fn unmark_text(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if !self.preedit_text.is_empty() {
            self.preedit_text.clear();
            self.preedit_selected_range = 0..0;
            cx.notify();
        }
    }

    fn replace_text_in_range(
        &mut self,
        _range_utf16: Option<Range<usize>>,
        new_text: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.preedit_text.clear();
        self.preedit_selected_range = 0..0;
        if !new_text.is_empty() {
            self.emulator.clear_selection();
            self.emulator.scroll_to_bottom();
            cx.emit(TerminalViewEvent::Input(new_text.as_bytes().to_vec()));
        }
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.preedit_text.clear();
        self.preedit_text.push_str(new_text);
        self.preedit_selected_range = new_selected_range_utf16
            .map(|range| self.range_from_utf16(&range))
            .unwrap_or(self.preedit_text.len()..self.preedit_text.len());
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        _range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let cursor = self.emulator.renderable_content().cursor.point;
        let display_offset = i32::try_from(self.emulator.display_offset()).unwrap_or(0);
        let max_col = usize::from(self.emulator.columns()).saturating_sub(1);
        let max_row = usize::from(self.emulator.rows()).saturating_sub(1);
        let col = cursor.column.0.min(max_col);
        let viewport_row = (cursor.line.0 + display_offset).max(0) as usize;
        let row = viewport_row.min(max_row);

        let left = bounds.left() + self.cell_width * col as f32;
        let top = bounds.top() + self.line_height * row as f32;
        Some(Bounds::new(
            point(left, top),
            size(self.cell_width, self.line_height),
        ))
    }

    fn character_index_for_point(
        &mut self,
        _point: GpuiPoint<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.preedit_text.encode_utf16().count())
    }
}

impl Render for TerminalView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("terminalt-surface")
            .size_full()
            .key_context("TerminalView")
            .track_focus(&self.focus_handle(cx))
            .cursor(CursorStyle::IBeam)
            .bg(self.palette.background)
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::on_right_mouse_down))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_scroll_wheel(cx.listener(Self::on_scroll_wheel))
            .on_key_down(cx.listener(Self::on_key_down))
            .child(TerminalElement { view: cx.entity() })
    }
}

struct PositionedTextRun {
    origin: GpuiPoint<Pixels>,
    shaped: ShapedLine,
}

struct PrepaintState {
    background: PaintQuad,
    bg_quads: Vec<PaintQuad>,
    text_runs: Vec<PositionedTextRun>,
    cursor_quad: Option<PaintQuad>,
    preedit_bg: Option<PaintQuad>,
    preedit_line: Option<(GpuiPoint<Pixels>, ShapedLine)>,
    cell_width: Pixels,
    line_height: Pixels,
    pending_resize: Option<(u16, u16)>,
}

struct TerminalElement {
    view: Entity<TerminalView>,
}

impl IntoElement for TerminalElement {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for TerminalElement {
    type RequestLayoutState = ();
    type PrepaintState = PrepaintState;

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
        style.size.height = relative(1.0).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let (palette, font_family, font_size, is_focused, preedit_text, preedit_range) = {
            let view = self.view.read(cx);
            (
                view.palette.clone(),
                view.font_family.clone(),
                view.font_size,
                view.focus_handle.is_focused(window),
                view.preedit_text.clone(),
                view.preedit_selected_range.clone(),
            )
        };

        let base_font = Font {
            family: font_family,
            features: Default::default(),
            fallbacks: None,
            weight: FontWeight::NORMAL,
            style: FontStyle::Normal,
        };
        let measure_run = TextRun {
            len: 1,
            font: base_font.clone(),
            color: palette.foreground,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let cell_width = window
            .text_system()
            .shape_line(SharedString::from("M"), font_size, &[measure_run], None)
            .width
            .max(px(6.0));
        let line_height = (font_size * LINE_HEIGHT_RATIO).ceil();

        let cols = (bounds.size.width / cell_width)
            .floor()
            .clamp(10.0, 1_000.0) as u16;
        let rows = (bounds.size.height / line_height)
            .floor()
            .clamp(2.0, 1_000.0) as u16;

        let pending_resize = self.view.update(cx, |view, _cx| {
            let changed = view.emulator.resize(cols, rows);
            changed.then_some((cols, rows))
        });

        let view = self.view.read(cx);
        let content = view.emulator.renderable_content();
        let display_offset = i32::try_from(content.display_offset).unwrap_or(0);
        let selection = content.selection;
        let cursor = content.cursor;
        let cursor_shape = cursor.shape;
        let mode = content.mode;

        let mut bg_quads = Vec::new();
        let mut text_runs = Vec::new();

        let mut current_row: Option<usize> = None;
        let mut row_bg_start: Option<(usize, Hsla)> = None;
        let mut narrow_buf = String::new();
        let mut narrow_runs: Vec<TextRun> = Vec::new();
        let mut narrow_start_col: usize = 0;
        let mut narrow_has_combining = false;

        let flush_bg = |row: usize,
                        end_col: usize,
                        row_bg_start: &mut Option<(usize, Hsla)>,
                        bg_quads: &mut Vec<PaintQuad>| {
            if let Some((start_col, color)) = row_bg_start.take()
                && end_col > start_col
            {
                let x = bounds.left() + cell_width * start_col as f32;
                let y = bounds.top() + line_height * row as f32;
                let w = cell_width * (end_col - start_col) as f32;
                bg_quads.push(fill(Bounds::new(point(x, y), size(w, line_height)), color));
            }
        };

        let flush_narrow = |row: usize,
                            start_col: usize,
                            buf: &mut String,
                            runs: &mut Vec<TextRun>,
                            has_combining: &mut bool,
                            text_runs: &mut Vec<PositionedTextRun>| {
            if buf.is_empty() {
                runs.clear();
                *has_combining = false;
                return;
            }
            let text = SharedString::from(std::mem::take(buf));
            let force = (!*has_combining).then_some(cell_width);
            let shaped = window
                .text_system()
                .shape_line(text, font_size, runs, force);
            runs.clear();
            *has_combining = false;
            text_runs.push(PositionedTextRun {
                origin: point(
                    bounds.left() + cell_width * start_col as f32,
                    bounds.top() + line_height * row as f32,
                ),
                shaped,
            });
        };

        for indexed in content.display_iter {
            let line_signed = indexed.point.line.0 + display_offset;
            if line_signed < 0 {
                continue;
            }
            let row = line_signed as usize;
            if row >= usize::from(rows) {
                break;
            }
            let col = indexed.point.column.0;
            if col >= usize::from(cols) {
                continue;
            }

            if current_row != Some(row) {
                if let Some(prev_row) = current_row {
                    flush_bg(
                        prev_row,
                        usize::from(cols),
                        &mut row_bg_start,
                        &mut bg_quads,
                    );
                    flush_narrow(
                        prev_row,
                        narrow_start_col,
                        &mut narrow_buf,
                        &mut narrow_runs,
                        &mut narrow_has_combining,
                        &mut text_runs,
                    );
                }
                current_row = Some(row);
                narrow_start_col = col;
            }

            let cell = indexed.cell;
            let flags = cell.flags;
            let is_spacer =
                flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER);
            let is_selected = selection
                .is_some_and(|sel| sel.contains_cell(&indexed, cursor.point, cursor_shape));

            let mut fg = resolve_color(cell.fg, &palette, flags.contains(Flags::DIM));
            let mut bg = resolve_color(cell.bg, &palette, false);
            if flags.contains(Flags::INVERSE) {
                std::mem::swap(&mut fg, &mut bg);
            }
            if is_selected {
                bg = palette.selection;
            }

            let bg_differs = is_selected
                || flags.contains(Flags::INVERSE)
                || !matches!(cell.bg, Color::Named(NamedColor::Background));
            if bg_differs {
                match row_bg_start {
                    Some((_, active_color)) if active_color == bg => {}
                    Some(_) => {
                        flush_bg(row, col, &mut row_bg_start, &mut bg_quads);
                        row_bg_start = Some((col, bg));
                    }
                    None => {
                        row_bg_start = Some((col, bg));
                    }
                }
            } else if row_bg_start.is_some() {
                flush_bg(row, col, &mut row_bg_start, &mut bg_quads);
            }

            if is_spacer {
                continue;
            }

            let is_wide = flags.contains(Flags::WIDE_CHAR);
            let is_hidden = flags.contains(Flags::HIDDEN);
            let is_blank_space = cell.c == ' '
                && cell.zerowidth().is_none()
                && !flags.intersects(Flags::ALL_UNDERLINES | Flags::STRIKEOUT);

            if is_blank_space || is_hidden {
                if !narrow_buf.is_empty() {
                    flush_narrow(
                        row,
                        narrow_start_col,
                        &mut narrow_buf,
                        &mut narrow_runs,
                        &mut narrow_has_combining,
                        &mut text_runs,
                    );
                }
                continue;
            }

            let weight = if flags.contains(Flags::BOLD) {
                FontWeight::BOLD
            } else {
                FontWeight::NORMAL
            };
            let font_style = if flags.contains(Flags::ITALIC) {
                FontStyle::Italic
            } else {
                FontStyle::Normal
            };
            let underline = flags
                .intersects(Flags::ALL_UNDERLINES)
                .then_some(UnderlineStyle {
                    color: Some(fg),
                    thickness: px(1.0),
                    wavy: flags.contains(Flags::UNDERCURL),
                });
            let strikethrough =
                flags
                    .contains(Flags::STRIKEOUT)
                    .then_some(gpui::StrikethroughStyle {
                        color: Some(fg),
                        thickness: px(1.0),
                    });
            let mut font = base_font.clone();
            font.weight = weight;
            font.style = font_style;

            if is_wide {
                // Flush pending narrow run before drawing wide CJK glyph at exact column X.
                flush_narrow(
                    row,
                    narrow_start_col,
                    &mut narrow_buf,
                    &mut narrow_runs,
                    &mut narrow_has_combining,
                    &mut text_runs,
                );
                let mut glyph_text = String::with_capacity(4);
                glyph_text.push(cell.c);
                if let Some(zero) = cell.zerowidth() {
                    for &ch in zero {
                        glyph_text.push(ch);
                    }
                }
                let run = TextRun {
                    len: glyph_text.len(),
                    font,
                    color: fg,
                    background_color: None,
                    underline,
                    strikethrough,
                };
                let shaped = window.text_system().shape_line(
                    SharedString::from(glyph_text),
                    font_size,
                    &[run],
                    None,
                );
                text_runs.push(PositionedTextRun {
                    origin: point(
                        bounds.left() + cell_width * col as f32,
                        bounds.top() + line_height * row as f32,
                    ),
                    shaped,
                });
            } else {
                if narrow_buf.is_empty() {
                    narrow_start_col = col;
                }
                let start_len = narrow_buf.len();
                narrow_buf.push(cell.c);
                if let Some(zero) = cell.zerowidth() {
                    narrow_has_combining = true;
                    for &ch in zero {
                        narrow_buf.push(ch);
                    }
                }
                let run_len = narrow_buf.len() - start_len;
                narrow_runs.push(TextRun {
                    len: run_len,
                    font,
                    color: fg,
                    background_color: None,
                    underline,
                    strikethrough,
                });
            }
        }

        if let Some(prev_row) = current_row {
            flush_bg(
                prev_row,
                usize::from(cols),
                &mut row_bg_start,
                &mut bg_quads,
            );
            flush_narrow(
                prev_row,
                narrow_start_col,
                &mut narrow_buf,
                &mut narrow_runs,
                &mut narrow_has_combining,
                &mut text_runs,
            );
        }

        // Cursor quad
        let cursor_viewport_row = cursor.point.line.0 + display_offset;
        let show_cursor = mode.contains(TermMode::SHOW_CURSOR)
            && cursor_viewport_row >= 0
            && (cursor_viewport_row as usize) < usize::from(rows)
            && cursor.point.column.0 < usize::from(cols);

        let cursor_origin = point(
            bounds.left()
                + cell_width
                    * cursor
                        .point
                        .column
                        .0
                        .min(usize::from(cols).saturating_sub(1)) as f32,
            bounds.top() + line_height * cursor_viewport_row.max(0).min(i32::from(rows) - 1) as f32,
        );

        let cursor_quad = show_cursor.then(|| {
            if !is_focused {
                let mut quad = fill(
                    Bounds::new(cursor_origin, size(cell_width, line_height)),
                    gpui::transparent_black(),
                );
                quad.border_color = palette.cursor;
                quad.border_widths = gpui::Edges::all(px(1.0));
                quad
            } else {
                match cursor_shape {
                    CursorShape::Beam => fill(
                        Bounds::new(cursor_origin, size(px(2.0), line_height)),
                        palette.cursor,
                    ),
                    CursorShape::Underline => fill(
                        Bounds::new(
                            point(cursor_origin.x, cursor_origin.y + line_height - px(2.0)),
                            size(cell_width, px(2.0)),
                        ),
                        palette.cursor,
                    ),
                    CursorShape::Hidden => fill(Bounds::default(), gpui::transparent_black()),
                    _ => fill(
                        Bounds::new(cursor_origin, size(cell_width, line_height)),
                        palette.cursor.opacity(0.65),
                    ),
                }
            }
        });

        // IME preedit overlay at cursor
        let (preedit_bg, preedit_line) = if !preedit_text.is_empty() {
            let run = TextRun {
                len: preedit_text.len(),
                font: base_font,
                color: palette.foreground,
                background_color: None,
                underline: Some(UnderlineStyle {
                    color: Some(palette.cursor),
                    thickness: px(1.5),
                    wavy: false,
                }),
                strikethrough: None,
            };
            let _ = preedit_range;
            let shaped = window.text_system().shape_line(
                SharedString::from(preedit_text),
                font_size,
                &[run],
                None,
            );
            let overlay_w = (shaped.width + px(8.0)).max(cell_width);
            let max_x = (bounds.right() - overlay_w).max(bounds.left());
            let overlay_origin = point(cursor_origin.x.min(max_x), cursor_origin.y);
            let mut quad = fill(
                Bounds::new(overlay_origin, size(overlay_w, line_height)),
                gpui::rgb(0x081525),
            );
            quad.border_color = palette.cursor;
            quad.border_widths = gpui::Edges::all(px(1.0));
            (
                Some(quad),
                Some((point(overlay_origin.x + px(4.0), overlay_origin.y), shaped)),
            )
        } else {
            (None, None)
        };

        // Keep reference to Point/Line/Column for clarity
        let _ = (Point::new(Line(0), Column(0)),);

        PrepaintState {
            background: fill(bounds, palette.background),
            bg_quads,
            text_runs,
            cursor_quad,
            preedit_bg,
            preedit_line,
            cell_width,
            line_height,
            pending_resize,
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus_handle = self.view.read(cx).focus_handle.clone();
        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, self.view.clone()),
            cx,
        );

        window.paint_quad(prepaint.background.clone());
        for quad in prepaint.bg_quads.drain(..) {
            window.paint_quad(quad);
        }
        if let Some(cursor_quad) = prepaint.cursor_quad.take() {
            window.paint_quad(cursor_quad);
        }
        for run in prepaint.text_runs.drain(..) {
            let _ = run
                .shaped
                .paint(run.origin, prepaint.line_height, window, cx);
        }
        if let Some(preedit_bg) = prepaint.preedit_bg.take() {
            window.paint_quad(preedit_bg);
        }
        if let Some((origin, preedit_line)) = prepaint.preedit_line.take() {
            let _ = preedit_line.paint(origin, prepaint.line_height, window, cx);
        }

        let cell_width = prepaint.cell_width;
        let line_height = prepaint.line_height;
        let pending_resize = prepaint.pending_resize;
        self.view.update(cx, |view, cx| {
            view.last_bounds = Some(bounds);
            view.cell_width = cell_width;
            view.line_height = line_height;
            if let Some((columns, rows)) = pending_resize {
                cx.emit(TerminalViewEvent::Resize { columns, rows });
            }
        });
    }
}
