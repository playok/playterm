use serde::{Deserialize, Serialize};
use std::time::Duration;

/// Slows pasted text down for devices whose input buffer overflows when a long
/// configuration arrives at once (network equipment consoles, slow embedded boards).
/// Both delays at 0 send a paste in one write, as before.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct PasteDelay {
    /// Wait after each line (after every `\r` sent), in milliseconds.
    pub line_ms: u32,
    /// Wait after each byte, in milliseconds.
    pub char_ms: u32,
}

impl PasteDelay {
    pub const MAX_LINE_MS: u32 = 10_000;
    pub const MAX_CHAR_MS: u32 = 1_000;

    pub fn is_off(&self) -> bool {
        self.line_ms == 0 && self.char_ms == 0
    }

    /// The same delays, kept within the ranges the form offers.
    pub fn clamped(self) -> Self {
        Self { line_ms: self.line_ms.min(Self::MAX_LINE_MS), char_ms: self.char_ms.min(Self::MAX_CHAR_MS) }
    }

    /// Splits pasted bytes into the writes to make and the pause after each one.
    pub fn chunks(&self, data: &[u8]) -> Vec<(Vec<u8>, Duration)> {
        let line = Duration::from_millis(self.line_ms.into());
        let byte = Duration::from_millis(self.char_ms.into());
        let mut out = Vec::new();
        if self.is_off() {
            if !data.is_empty() {
                out.push((data.to_vec(), Duration::ZERO));
            }
            return out;
        }
        if self.char_ms > 0 {
            for &b in data {
                out.push((vec![b], if b == b'\r' { byte + line } else { byte }));
            }
        } else {
            for piece in data.split_inclusive(|&b| b == b'\r') {
                let pause = if piece.last() == Some(&b'\r') { line } else { Duration::ZERO };
                out.push((piece.to_vec(), pause));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn off_sends_everything_at_once() {
        let d = PasteDelay::default();
        assert_eq!(d.chunks(b"a\rb\r"), vec![(b"a\rb\r".to_vec(), Duration::ZERO)]);
        assert!(d.chunks(b"").is_empty());
    }

    #[test]
    fn line_delay_waits_after_each_line() {
        let d = PasteDelay { line_ms: 200, char_ms: 0 };
        assert_eq!(
            d.chunks(b"int g0/1\rshut\rend"),
            vec![(b"int g0/1\r".to_vec(), ms(200)), (b"shut\r".to_vec(), ms(200)), (b"end".to_vec(), Duration::ZERO)]
        );
    }

    #[test]
    fn char_delay_waits_after_each_byte_and_adds_the_line_delay() {
        let d = PasteDelay { line_ms: 100, char_ms: 5 };
        assert_eq!(d.chunks(b"a\rb"), vec![(b"a".to_vec(), ms(5)), (b"\r".to_vec(), ms(105)), (b"b".to_vec(), ms(5))]);
    }

    #[test]
    fn clamps_to_the_form_ranges() {
        let d = PasteDelay { line_ms: u32::MAX, char_ms: u32::MAX }.clamped();
        assert_eq!((d.line_ms, d.char_ms), (PasteDelay::MAX_LINE_MS, PasteDelay::MAX_CHAR_MS));
    }
}
