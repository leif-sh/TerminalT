pub mod colors;
pub mod emulator;
pub mod input;
pub mod osc7;
pub mod view;

pub use colors::TerminalPalette;
pub use emulator::{DEFAULT_SCROLLING_HISTORY, TerminalEmulator, TerminalFeedResult};
pub use osc7::{Osc7Scanner, parse_osc7_path};
pub use view::{TerminalView, TerminalViewEvent};
