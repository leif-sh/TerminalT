use std::sync::{Arc, Mutex};

use alacritty_terminal::{
    Term,
    event::{Event, EventListener},
    grid::{Dimensions, Scroll},
    index::{Column, Line, Point, Side},
    selection::{Selection, SelectionType},
    term::{Config, RenderableContent, TermMode, cell::Flags},
    vte::ansi::Processor,
};

use crate::osc7::Osc7Scanner;

pub const DEFAULT_SCROLLING_HISTORY: usize = 5_000;
const MIN_DIMENSION: u16 = 1;
const MAX_DIMENSION: u16 = 1_000;

#[derive(Clone, Copy, Debug)]
pub struct TerminalDimensions {
    pub columns: usize,
    pub screen_lines: usize,
}

impl Dimensions for TerminalDimensions {
    fn total_lines(&self) -> usize {
        self.screen_lines
    }

    fn screen_lines(&self) -> usize {
        self.screen_lines
    }

    fn columns(&self) -> usize {
        self.columns
    }
}

#[derive(Clone, Default)]
pub struct EventCollector {
    events: Arc<Mutex<Vec<Event>>>,
}

impl EventCollector {
    pub fn drain(&self) -> Vec<Event> {
        self.events
            .lock()
            .map(|mut events| std::mem::take(&mut *events))
            .unwrap_or_default()
    }
}

impl EventListener for EventCollector {
    fn send_event(&self, event: Event) {
        if let Ok(mut events) = self.events.lock() {
            events.push(event);
        }
    }
}

#[derive(Default, Debug)]
pub struct TerminalFeedResult {
    pub pty_writes: Vec<Vec<u8>>,
    pub title_changed: Option<String>,
    pub cwd_changed: Option<String>,
    pub bell: bool,
}

pub struct TerminalEmulator {
    term: Term<EventCollector>,
    collector: EventCollector,
    processor: Processor,
    osc7: Osc7Scanner,
    columns: u16,
    rows: u16,
    title: Option<String>,
    cwd: Option<String>,
}

impl TerminalEmulator {
    pub fn new(columns: u16, rows: u16, scrolling_history: usize) -> Self {
        let columns = columns.clamp(MIN_DIMENSION, MAX_DIMENSION);
        let rows = rows.clamp(MIN_DIMENSION, MAX_DIMENSION);
        let config = Config {
            scrolling_history,
            ..Default::default()
        };
        let dims = TerminalDimensions {
            columns: usize::from(columns),
            screen_lines: usize::from(rows),
        };
        let collector = EventCollector::default();
        Self {
            term: Term::new(config, &dims, collector.clone()),
            collector,
            processor: Processor::new(),
            osc7: Osc7Scanner::new(),
            columns,
            rows,
            title: None,
            cwd: None,
        }
    }

    pub fn feed(&mut self, bytes: &[u8]) -> TerminalFeedResult {
        let mut result = TerminalFeedResult::default();
        for path in self.osc7.feed(bytes) {
            if self.cwd.as_deref() != Some(path.as_str()) {
                self.cwd = Some(path.clone());
                result.cwd_changed = Some(path);
            }
        }
        self.processor.advance(&mut self.term, bytes);
        for event in self.collector.drain() {
            match event {
                Event::PtyWrite(text) => result.pty_writes.push(text.into_bytes()),
                Event::Title(title) => {
                    self.title = Some(title.clone());
                    result.title_changed = Some(title);
                }
                Event::ResetTitle => {
                    self.title = None;
                    result.title_changed = Some(String::new());
                }
                Event::Bell => result.bell = true,
                _ => {}
            }
        }
        result
    }

    pub fn resize(&mut self, columns: u16, rows: u16) -> bool {
        let columns = columns.clamp(MIN_DIMENSION, MAX_DIMENSION);
        let rows = rows.clamp(MIN_DIMENSION, MAX_DIMENSION);
        if columns == self.columns && rows == self.rows {
            return false;
        }
        self.columns = columns;
        self.rows = rows;
        self.term.resize(TerminalDimensions {
            columns: usize::from(columns),
            screen_lines: usize::from(rows),
        });
        true
    }

    pub fn clear(&mut self) {
        self.term.selection = None;
        self.term.grid_mut().reset_region(..);
        self.term.scroll_display(Scroll::Bottom);
    }

    pub fn scroll_lines(&mut self, delta: i32) {
        if delta != 0 {
            self.term.scroll_display(Scroll::Delta(delta));
        }
    }

    pub fn scroll_to_bottom(&mut self) {
        self.term.scroll_display(Scroll::Bottom);
    }

    pub fn display_offset(&self) -> usize {
        self.term.grid().display_offset()
    }

    pub fn columns(&self) -> u16 {
        self.columns
    }

    pub fn rows(&self) -> u16 {
        self.rows
    }

    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    pub fn cwd(&self) -> Option<&str> {
        self.cwd.as_deref()
    }

    pub fn mode(&self) -> TermMode {
        *self.term.mode()
    }

    pub fn renderable_content(&self) -> RenderableContent<'_> {
        self.term.renderable_content()
    }

    pub fn start_selection(
        &mut self,
        col: usize,
        viewport_row: usize,
        selection_type: SelectionType,
        side: Side,
    ) {
        let point = self.viewport_to_grid_point(col, viewport_row);
        self.term.selection = Some(Selection::new(selection_type, point, side));
    }

    pub fn update_selection(&mut self, col: usize, viewport_row: usize, side: Side) {
        let point = self.viewport_to_grid_point(col, viewport_row);
        if let Some(selection) = self.term.selection.as_mut() {
            selection.update(point, side);
        }
    }

    pub fn clear_selection(&mut self) {
        self.term.selection = None;
    }

    pub fn selected_text(&self) -> Option<String> {
        self.term
            .selection_to_string()
            .filter(|text| !text.is_empty())
    }

    /// Exports the full scrollback history and active screen as plain text.
    pub fn export_scrollback_text(&self) -> String {
        let grid = self.term.grid();
        let top = grid.topmost_line().0;
        let bottom = grid.bottommost_line().0;
        let cols = grid.columns();
        let mut lines = Vec::with_capacity((bottom - top + 1).max(0) as usize);
        for line_idx in top..=bottom {
            let row = &grid[Line(line_idx)];
            let mut text = String::new();
            for col in 0..cols {
                let cell = &row[Column(col)];
                if cell
                    .flags
                    .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
                {
                    continue;
                }
                text.push(cell.c);
                if let Some(zero) = cell.zerowidth() {
                    for &ch in zero {
                        text.push(ch);
                    }
                }
            }
            lines.push(text.trim_end().to_owned());
        }
        lines.join("\n")
    }

    fn viewport_to_grid_point(&self, col: usize, viewport_row: usize) -> Point {
        let max_col = usize::from(self.columns).saturating_sub(1);
        let max_row = usize::from(self.rows).saturating_sub(1);
        let clamped_col = Column(col.min(max_col));
        let line_offset = i32::try_from(viewport_row.min(max_row)).unwrap_or(0);
        let display_offset = i32::try_from(self.term.grid().display_offset()).unwrap_or(0);
        Point::new(Line(line_offset - display_offset), clamped_col)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alacritty_terminal::vte::ansi::{Color, NamedColor};

    #[test]
    fn renders_sgr_colors_cjk_wide_chars_and_osc7_cwd() {
        let mut emu = TerminalEmulator::new(40, 10, 100);
        let res =
            emu.feed(b"\x1b]7;file://dev/srv/app\x07\x1b[32mOK\x1b[0m \xe4\xb8\xad\xe6\x96\x87");
        assert_eq!(res.cwd_changed.as_deref(), Some("/srv/app"));
        assert_eq!(emu.cwd(), Some("/srv/app"));

        let content = emu.renderable_content();
        let mut found_green_o = false;
        let mut found_wide_zh = false;
        for indexed in content.display_iter {
            if indexed.point == Point::new(Line(0), Column(0)) {
                assert_eq!(indexed.cell.c, 'O');
                assert_eq!(indexed.cell.fg, Color::Named(NamedColor::Green));
                found_green_o = true;
            }
            if indexed.point == Point::new(Line(0), Column(3)) {
                assert_eq!(indexed.cell.c, '中');
                assert!(indexed.cell.flags.contains(Flags::WIDE_CHAR));
                found_wide_zh = true;
            }
        }
        assert!(found_green_o);
        assert!(found_wide_zh);
    }

    #[test]
    fn scrollback_selection_resize_and_export_work() {
        let mut emu = TerminalEmulator::new(20, 4, 50);
        for i in 1..=10 {
            emu.feed(format!("line-{i}\r\n").as_bytes());
        }
        assert!(emu.export_scrollback_text().contains("line-1"));
        assert!(emu.export_scrollback_text().contains("line-10"));

        emu.scroll_lines(3);
        assert!(emu.display_offset() > 0);
        emu.scroll_to_bottom();
        assert_eq!(emu.display_offset(), 0);

        emu.feed(b"hello world");
        emu.start_selection(0, 3, SelectionType::Simple, Side::Left);
        emu.update_selection(4, 3, Side::Right);
        assert_eq!(emu.selected_text().as_deref(), Some("hello"));

        assert!(emu.resize(60, 15));
        assert_eq!((emu.columns(), emu.rows()), (60, 15));
        assert!(!emu.resize(60, 15));
    }
}
