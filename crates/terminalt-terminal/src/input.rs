use alacritty_terminal::term::TermMode;
use gpui::{Keystroke, Modifiers};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipboardShortcut {
    Copy,
    Paste,
}

/// Classifies copy/paste keyboard shortcuts before falling back to terminal byte encoding.
pub fn classify_clipboard_shortcut(
    keystroke: &Keystroke,
    has_selection: bool,
) -> Option<ClipboardShortcut> {
    let mods = keystroke.modifiers;
    let key = keystroke.key.as_str();

    if mods.alt || mods.platform {
        return None;
    }

    if mods.control && key.eq_ignore_ascii_case("v") {
        return Some(ClipboardShortcut::Paste);
    }
    if mods.shift && !mods.control && key == "insert" {
        return Some(ClipboardShortcut::Paste);
    }
    if mods.control && mods.shift && key.eq_ignore_ascii_case("c") {
        return Some(ClipboardShortcut::Copy);
    }
    if mods.control && !mods.shift && key == "insert" {
        return Some(ClipboardShortcut::Copy);
    }
    if mods.control && !mods.shift && key.eq_ignore_ascii_case("c") {
        return has_selection.then_some(ClipboardShortcut::Copy);
    }

    None
}

/// Encodes a GPUI `Keystroke` into terminal escape bytes.
///
/// On Windows, plain printable characters (no `control` and no `alt` modifiers)
/// MUST return `None` here because GPUI delivers `WM_CHAR` and IME `GCS_RESULTSTR`
/// via `EntityInputHandler::replace_text_in_range`. Returning bytes for plain
/// printable keys would double-type characters and break IME composition.
pub fn keystroke_to_terminal_bytes(keystroke: &Keystroke, mode: TermMode) -> Option<Vec<u8>> {
    let mods = keystroke.modifiers;
    let key = keystroke.key.as_str();
    let app_cursor = mode.contains(TermMode::APP_CURSOR);

    // Ignore Windows AltGr (Ctrl+Alt) printable combinations; WM_CHAR delivers them.
    if mods.control && mods.alt {
        return None;
    }

    match key {
        "enter" => {
            return Some(if mods.alt {
                b"\x1b\r".to_vec()
            } else {
                b"\r".to_vec()
            });
        }
        "backspace" => {
            return Some(if mods.alt {
                b"\x1b\x7f".to_vec()
            } else {
                b"\x7f".to_vec()
            });
        }
        "tab" => {
            return Some(if mods.shift {
                b"\x1b[Z".to_vec()
            } else if mods.alt {
                b"\x1b\t".to_vec()
            } else {
                b"\t".to_vec()
            });
        }
        "escape" => return Some(b"\x1b".to_vec()),
        "up" => return Some(cursor_key(b'A', mods, app_cursor)),
        "down" => return Some(cursor_key(b'B', mods, app_cursor)),
        "right" => return Some(cursor_key(b'C', mods, app_cursor)),
        "left" => return Some(cursor_key(b'D', mods, app_cursor)),
        "home" => return Some(cursor_key(b'H', mods, app_cursor)),
        "end" => return Some(cursor_key(b'F', mods, app_cursor)),
        "insert" => return Some(tilde_key(2, mods)),
        "delete" => return Some(tilde_key(3, mods)),
        "pageup" => return Some(tilde_key(5, mods)),
        "pagedown" => return Some(tilde_key(6, mods)),
        "f1" => return Some(ss3_or_csi_f(b'P', mods)),
        "f2" => return Some(ss3_or_csi_f(b'Q', mods)),
        "f3" => return Some(ss3_or_csi_f(b'R', mods)),
        "f4" => return Some(ss3_or_csi_f(b'S', mods)),
        "f5" => return Some(tilde_key(15, mods)),
        "f6" => return Some(tilde_key(17, mods)),
        "f7" => return Some(tilde_key(18, mods)),
        "f8" => return Some(tilde_key(19, mods)),
        "f9" => return Some(tilde_key(20, mods)),
        "f10" => return Some(tilde_key(21, mods)),
        "f11" => return Some(tilde_key(23, mods)),
        "f12" => return Some(tilde_key(24, mods)),
        _ => {}
    }

    if mods.control {
        if let Some(ctrl) = control_byte(key, mods.shift) {
            return Some(vec![ctrl]);
        }
        return None;
    }

    if mods.alt && !mods.platform {
        let text = keystroke
            .key_char
            .as_deref()
            .filter(|s| s.chars().count() == 1)
            .or_else(|| (key.chars().count() == 1).then_some(key))
            .or_else(|| (key == "space").then_some(" "))?;
        let mut bytes = Vec::with_capacity(1 + text.len());
        bytes.push(0x1b);
        bytes.extend_from_slice(text.as_bytes());
        return Some(bytes);
    }

    // Plain printable keystrokes are delivered via EntityInputHandler::replace_text_in_range.
    None
}

/// Normalizes pasted text for terminal input and wraps it in bracketed-paste markers if active.
pub fn encode_paste(text: &str, mode: TermMode) -> Vec<u8> {
    let cleaned = text.replace('\0', "");
    let normalized = cleaned.replace("\r\n", "\r").replace('\n', "\r");
    if mode.contains(TermMode::BRACKETED_PASTE) {
        let mut bytes = Vec::with_capacity(normalized.len() + 12);
        bytes.extend_from_slice(b"\x1b[200~");
        bytes.extend_from_slice(normalized.as_bytes());
        bytes.extend_from_slice(b"\x1b[201~");
        bytes
    } else {
        normalized.into_bytes()
    }
}

fn modifier_param(mods: Modifiers) -> Option<u8> {
    let mut param = 1u8;
    if mods.shift {
        param += 1;
    }
    if mods.alt {
        param += 2;
    }
    if mods.control {
        param += 4;
    }
    (param > 1).then_some(param)
}

fn cursor_key(final_byte: u8, mods: Modifiers, app_cursor: bool) -> Vec<u8> {
    if let Some(param) = modifier_param(mods) {
        format!("\x1b[1;{param}{}", final_byte as char).into_bytes()
    } else if app_cursor {
        vec![0x1b, b'O', final_byte]
    } else {
        vec![0x1b, b'[', final_byte]
    }
}

fn ss3_or_csi_f(final_byte: u8, mods: Modifiers) -> Vec<u8> {
    if let Some(param) = modifier_param(mods) {
        format!("\x1b[1;{param}{}", final_byte as char).into_bytes()
    } else {
        vec![0x1b, b'O', final_byte]
    }
}

fn tilde_key(code: u8, mods: Modifiers) -> Vec<u8> {
    if let Some(param) = modifier_param(mods) {
        format!("\x1b[{code};{param}~").into_bytes()
    } else {
        format!("\x1b[{code}~").into_bytes()
    }
}

fn control_byte(key: &str, shift: bool) -> Option<u8> {
    if key == "space" {
        return Some(0x00);
    }
    if key.len() != 1 {
        return None;
    }
    let ch = key.as_bytes()[0].to_ascii_lowercase();
    match ch {
        b'a'..=b'z' => Some(ch - b'a' + 1),
        b'@' | b'2' => Some(0x00),
        b'[' | b'3' => Some(0x1b),
        b'\\' | b'4' => Some(0x1c),
        b']' | b'5' => Some(0x1d),
        b'^' | b'6' => Some(0x1e),
        b'_' | b'7' => Some(0x1f),
        b'-' if shift => Some(0x1f),
        b'8' => Some(0x7f),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ks(key: &str, control: bool, alt: bool, shift: bool) -> Keystroke {
        Keystroke {
            modifiers: Modifiers {
                control,
                alt,
                shift,
                ..Default::default()
            },
            key: key.to_owned(),
            key_char: (key.chars().count() == 1).then(|| key.to_owned()),
        }
    }

    #[test]
    fn plain_printable_keys_return_none_to_avoid_windows_double_typing() {
        assert_eq!(
            keystroke_to_terminal_bytes(&ks("a", false, false, false), TermMode::NONE),
            None
        );
        assert_eq!(
            keystroke_to_terminal_bytes(&ks("A", false, false, true), TermMode::NONE),
            None
        );
    }

    #[test]
    fn encodes_navigation_app_cursor_ctrl_alt_and_function_keys() {
        assert_eq!(
            keystroke_to_terminal_bytes(&ks("enter", false, false, false), TermMode::NONE),
            Some(b"\r".to_vec())
        );
        assert_eq!(
            keystroke_to_terminal_bytes(&ks("backspace", false, false, false), TermMode::NONE),
            Some(b"\x7f".to_vec())
        );
        assert_eq!(
            keystroke_to_terminal_bytes(&ks("tab", false, false, true), TermMode::NONE),
            Some(b"\x1b[Z".to_vec())
        );
        assert_eq!(
            keystroke_to_terminal_bytes(&ks("up", false, false, false), TermMode::NONE),
            Some(b"\x1b[A".to_vec())
        );
        assert_eq!(
            keystroke_to_terminal_bytes(&ks("up", false, false, false), TermMode::APP_CURSOR),
            Some(b"\x1bOA".to_vec())
        );
        assert_eq!(
            keystroke_to_terminal_bytes(&ks("right", true, false, false), TermMode::APP_CURSOR),
            Some(b"\x1b[1;5C".to_vec())
        );
        assert_eq!(
            keystroke_to_terminal_bytes(&ks("c", true, false, false), TermMode::NONE),
            Some(vec![0x03])
        );
        assert_eq!(
            keystroke_to_terminal_bytes(&ks("f", false, true, false), TermMode::NONE),
            Some(b"\x1bf".to_vec())
        );
        assert_eq!(
            keystroke_to_terminal_bytes(&ks("f1", false, false, false), TermMode::NONE),
            Some(b"\x1bOP".to_vec())
        );
        assert_eq!(
            keystroke_to_terminal_bytes(&ks("pageup", false, false, false), TermMode::NONE),
            Some(b"\x1b[5~".to_vec())
        );
    }

    #[test]
    fn encodes_paste_with_and_without_bracketed_paste_mode() {
        assert_eq!(
            encode_paste("echo 1\r\necho\0 2\n", TermMode::NONE),
            b"echo 1\recho 2\r".to_vec()
        );
        assert_eq!(
            encode_paste("ls\n", TermMode::BRACKETED_PASTE),
            b"\x1b[200~ls\r\x1b[201~".to_vec()
        );
    }

    #[test]
    fn classifies_clipboard_shortcuts_for_copy_paste_and_sigint() {
        assert_eq!(
            classify_clipboard_shortcut(&ks("v", true, false, false), false),
            Some(ClipboardShortcut::Paste)
        );
        assert_eq!(
            classify_clipboard_shortcut(&ks("v", true, false, true), false),
            Some(ClipboardShortcut::Paste)
        );
        assert_eq!(
            classify_clipboard_shortcut(&ks("insert", false, false, true), false),
            Some(ClipboardShortcut::Paste)
        );
        assert_eq!(
            classify_clipboard_shortcut(&ks("c", true, false, true), false),
            Some(ClipboardShortcut::Copy)
        );
        assert_eq!(
            classify_clipboard_shortcut(&ks("insert", true, false, false), false),
            Some(ClipboardShortcut::Copy)
        );
        assert_eq!(
            classify_clipboard_shortcut(&ks("c", true, false, false), true),
            Some(ClipboardShortcut::Copy)
        );
        assert_eq!(
            classify_clipboard_shortcut(&ks("c", true, false, false), false),
            None
        );
        assert_eq!(
            classify_clipboard_shortcut(&ks("v", true, true, false), false),
            None
        );
    }
}
