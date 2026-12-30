const MAX_OSC7_PATH_LENGTH: usize = 4096;
const MAX_OSC7_PAYLOAD_BYTES: usize = MAX_OSC7_PATH_LENGTH * 2;

/// Parses and strictly normalizes an untrusted OSC 7 terminal CWD payload
/// (e.g. `file://host/var/log/app%20logs/../nginx`) into an absolute POSIX path.
/// Returns `None` if the payload is malformed, uses a non-file scheme, or contains unsafe bytes.
pub fn parse_osc7_path(payload: &str) -> Option<String> {
    if payload.is_empty() || payload.len() > MAX_OSC7_PAYLOAD_BYTES {
        return None;
    }
    if payload.len() < 7 || !payload[..7].eq_ignore_ascii_case("file://") {
        return None;
    }

    let without_scheme = &payload[7..];
    let first_slash = without_scheme.find('/')?;
    let raw_path = &without_scheme[first_slash..];
    if raw_path.is_empty() || raw_path.contains('\0') || raw_path.contains('\\') {
        return None;
    }

    let decoded = percent_decode_utf8(raw_path)?;
    if !decoded.starts_with('/') || decoded.len() > MAX_OSC7_PATH_LENGTH {
        return None;
    }
    if decoded
        .bytes()
        .any(|byte| byte < 0x20 || byte == 0x7f || byte == b'\\')
    {
        return None;
    }

    let mut segments: Vec<&str> = Vec::new();
    for part in decoded.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            segments.pop();
            continue;
        }
        segments.push(part);
    }

    let normalized = format!("/{}", segments.join("/"));
    (normalized.len() <= MAX_OSC7_PATH_LENGTH).then_some(normalized)
}

fn percent_decode_utf8(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            if index + 2 >= bytes.len() {
                return None;
            }
            let hi = hex_nibble(bytes[index + 1])?;
            let lo = hex_nibble(bytes[index + 2])?;
            out.push((hi << 4) | lo);
            index += 3;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ScanState {
    Ground,
    SawEsc,
    SawOsc,
    SawOsc7,
    Payload,
    PayloadSawEsc,
    Discard,
    DiscardSawEsc,
}

/// Stateful, bounded scanner for `ESC ] 7 ; <payload> (BEL | ESC \)` across chunk boundaries.
#[derive(Debug)]
pub struct Osc7Scanner {
    state: ScanState,
    buffer: Vec<u8>,
}

impl Default for Osc7Scanner {
    fn default() -> Self {
        Self::new()
    }
}

impl Osc7Scanner {
    pub fn new() -> Self {
        Self {
            state: ScanState::Ground,
            buffer: Vec::new(),
        }
    }

    /// Scans raw terminal output bytes and returns every valid normalized path seen.
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<String> {
        let mut results = Vec::new();
        for &byte in bytes {
            match self.state {
                ScanState::Ground => {
                    if byte == 0x1b {
                        self.state = ScanState::SawEsc;
                    }
                }
                ScanState::SawEsc => {
                    if byte == b']' {
                        self.state = ScanState::SawOsc;
                    } else if byte == 0x1b {
                        self.state = ScanState::SawEsc;
                    } else {
                        self.state = ScanState::Ground;
                    }
                }
                ScanState::SawOsc => {
                    if byte == b'7' {
                        self.state = ScanState::SawOsc7;
                    } else if byte == 0x1b {
                        self.state = ScanState::SawEsc;
                    } else {
                        self.state = ScanState::Ground;
                    }
                }
                ScanState::SawOsc7 => {
                    if byte == b';' {
                        self.buffer.clear();
                        self.state = ScanState::Payload;
                    } else if byte == 0x1b {
                        self.state = ScanState::SawEsc;
                    } else {
                        self.state = ScanState::Ground;
                    }
                }
                ScanState::Payload => {
                    if byte == 0x07 {
                        self.finish_payload(&mut results);
                        self.state = ScanState::Ground;
                    } else if byte == 0x1b {
                        self.state = ScanState::PayloadSawEsc;
                    } else if self.buffer.len() < MAX_OSC7_PAYLOAD_BYTES {
                        self.buffer.push(byte);
                    } else {
                        self.buffer.clear();
                        self.state = ScanState::Discard;
                    }
                }
                ScanState::PayloadSawEsc => {
                    if byte == b'\\' {
                        self.finish_payload(&mut results);
                        self.state = ScanState::Ground;
                    } else {
                        self.buffer.clear();
                        self.state = if byte == 0x1b {
                            ScanState::SawEsc
                        } else {
                            ScanState::Ground
                        };
                    }
                }
                ScanState::Discard => {
                    if byte == 0x07 {
                        self.state = ScanState::Ground;
                    } else if byte == 0x1b {
                        self.state = ScanState::DiscardSawEsc;
                    }
                }
                ScanState::DiscardSawEsc => {
                    if byte == b'\\' {
                        self.state = ScanState::Ground;
                    } else if byte == 0x1b {
                        self.state = ScanState::DiscardSawEsc;
                    } else {
                        self.state = ScanState::Discard;
                    }
                }
            }
        }
        results
    }

    fn finish_payload(&mut self, results: &mut Vec<String>) {
        if let Ok(payload) = std::str::from_utf8(&self.buffer)
            && let Some(path) = parse_osc7_path(payload)
        {
            results.push(path);
        }
        self.buffer.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_file_uris_including_percent_encoded_utf8_and_dot_segments() {
        assert_eq!(
            parse_osc7_path("file://prod-01/srv/app").as_deref(),
            Some("/srv/app")
        );
        assert_eq!(
            parse_osc7_path("file:///var/log/nginx/").as_deref(),
            Some("/var/log/nginx")
        );
        assert_eq!(
            parse_osc7_path("file://host/%E6%97%A5%E5%BF%97%202026/sub/../final").as_deref(),
            Some("/日志 2026/final")
        );
        assert_eq!(
            parse_osc7_path("file://host/../../../../etc").as_deref(),
            Some("/etc")
        );
        assert_eq!(parse_osc7_path("file://localhost/").as_deref(), Some("/"));
    }

    #[test]
    fn rejects_non_file_schemes_control_chars_backslashes_and_malformed_encodings() {
        assert_eq!(parse_osc7_path(""), None);
        assert_eq!(parse_osc7_path("https://example.com/srv"), None);
        assert_eq!(parse_osc7_path("file://host"), None);
        assert_eq!(parse_osc7_path("file://host/tmp/%00evil"), None);
        assert_eq!(parse_osc7_path("file://host/tmp/a\nb"), None);
        assert_eq!(parse_osc7_path("file://host/tmp\\evil"), None);
        assert_eq!(parse_osc7_path("file://host/%ZZ"), None);
        assert_eq!(parse_osc7_path("file://host/%FF"), None);
        assert_eq!(
            parse_osc7_path(&format!("file://host/{}", "a".repeat(5000))),
            None
        );
    }

    #[test]
    fn scanner_handles_split_chunks_bel_and_st_terminators_and_oversized_payloads() {
        let mut scanner = Osc7Scanner::new();
        assert!(scanner.feed(b"hello \x1b]").is_empty());
        assert!(scanner.feed(b"7;file://host/var/").is_empty());
        assert_eq!(scanner.feed(b"log\x07world"), vec!["/var/log".to_owned()]);

        assert!(scanner.feed(b"\x1b]7;file://host/opt/app\x1b").is_empty());
        assert_eq!(scanner.feed(b"\\"), vec!["/opt/app".to_owned()]);

        let mut oversized = b"\x1b]7;file://host/".to_vec();
        oversized.extend(std::iter::repeat_n(b'x', MAX_OSC7_PAYLOAD_BYTES + 128));
        oversized.extend_from_slice(b"\x07\x1b]7;file://host/ok\x07");
        assert_eq!(scanner.feed(&oversized), vec!["/ok".to_owned()]);
    }
}
