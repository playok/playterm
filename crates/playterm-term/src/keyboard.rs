//! Tracks extended keyboard protocols that `alacritty_terminal` leaves off or handles without
//! full support:
//! - Kitty keyboard protocol (`CSI > flags u`, `CSI < n u`, `CSI = flags ; mode u`, `CSI ? u`)
//!   with bounded primary / alternate screen stacks.
//! - xterm `modifyOtherKeys` (`CSI > 4 ; level m`, `CSI ? 4 m`).
//!
//! It also notes where the output leaves the alternate screen, for `Terminal` to undo what the
//! full-screen program left behind.

use alacritty_terminal::vte::{Params, Parser, Perform};

/// Kitty keyboard protocol bit 0: disambiguate escape codes (`CSI > 1 u`).
pub const KITTY_DISAMBIGUATE: u8 = 1 << 0;

/// Only flags whose key encoding we implement are kept and advertised in `CSI ? u` replies.
const SUPPORTED_KITTY_FLAGS: u8 = KITTY_DISAMBIGUATE;

/// Bound on each screen's Kitty keyboard mode stack so a remote host cannot grow it without limit.
const MAX_STACK_DEPTH: usize = 64;

/// xterm `modifyOtherKeys` resource level (`CSI > 4 ; level m`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ModifyOtherKeys {
    #[default]
    Off,
    /// Level 1: encode modified keys that have no legacy control representation (e.g. Shift+Enter).
    ExceptWellDefined,
    /// Level 2: encode all modified keys, including keys with legacy control codes.
    All,
}

impl ModifyOtherKeys {
    pub fn level(self) -> u8 {
        match self {
            Self::Off => 0,
            Self::ExceptWellDefined => 1,
            Self::All => 2,
        }
    }
}

/// Active keyboard encoding modes for a terminal session.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KeyboardMode {
    /// DECCKM (`CSI ? 1 h/l`): application cursor keys.
    pub app_cursor: bool,
    /// Active Kitty keyboard protocol flags (top of the current screen's stack).
    pub kitty_flags: u8,
    /// Active xterm `modifyOtherKeys` level.
    pub modify_other_keys: ModifyOtherKeys,
}

impl KeyboardMode {
    pub fn kitty_disambiguate(self) -> bool {
        self.kitty_flags & KITTY_DISAMBIGUATE != 0
    }
}

/// Feeds decoded VT output through a lightweight `vte::Parser` to track Kitty keyboard mode and
/// `modifyOtherKeys` state alongside `alacritty_terminal`.
pub(crate) struct KeyboardTracker {
    parser: Parser,
    state: KeyboardState,
    /// Whether `parser` is known to be in its ground state, where only ESC starts a sequence.
    ground: bool,
    /// See [`Self::alt_screen_exits`].
    alt_screen_exits: Vec<usize>,
}

impl Default for KeyboardTracker {
    fn default() -> Self {
        Self { parser: Parser::new(), state: KeyboardState::default(), ground: true, alt_screen_exits: Vec::new() }
    }
}

const ESC: u8 = 0x1b;

impl KeyboardTracker {
    /// Advances the tracker with decoded UTF-8 bytes from the remote side.
    ///
    /// When `emit_replies` is `false` (during a charset-detection redraw), query replies are
    /// suppressed so the remote host does not receive duplicate answers.
    pub(crate) fn advance(&mut self, bytes: &[u8], emit_replies: bool) -> Vec<String> {
        self.state.emit_replies = emit_replies;
        self.state.replies.clear();
        self.alt_screen_exits.clear();
        // In vte's ground state only ESC starts a sequence, and the text in between means
        // nothing here: while the parser is known to be there, skip ahead to the next ESC. Each
        // sequence is parsed up to its dispatch, which leaves the parser in ground again.
        // Anything else (an unfinished sequence, one vte drops) goes through byte by byte until
        // a later sequence settles it.
        let mut rest = bytes;
        loop {
            if self.ground {
                match memchr::memchr(ESC, rest) {
                    Some(start) => rest = &rest[start..],
                    None => break,
                }
            }
            self.state.dispatched = false;
            let was_alt = self.state.alt_screen;
            let parsed = self.parser.advance_until_terminated(&mut self.state, rest);
            rest = &rest[parsed..];
            self.ground = self.state.dispatched;
            if was_alt && !self.state.alt_screen {
                self.alt_screen_exits.push(bytes.len() - rest.len());
            }
            if rest.is_empty() {
                break;
            }
        }
        std::mem::take(&mut self.state.replies)
    }

    /// Where the bytes last given to [`Self::advance`] left the alternate screen: the offsets just
    /// after those sequences, in order.
    pub(crate) fn alt_screen_exits(&self) -> &[usize] {
        &self.alt_screen_exits
    }

    pub(crate) fn kitty_flags(&self) -> u8 {
        self.state.kitty_flags()
    }

    pub(crate) fn modify_other_keys(&self) -> ModifyOtherKeys {
        self.state.modify_other_keys
    }

    /// Clears all keyboard protocol modes on both screens (called by `Terminal::reset_modes`).
    pub(crate) fn reset(&mut self) {
        self.parser = Parser::new();
        self.ground = true;
        self.state.reset();
    }
}

#[derive(Default)]
struct KeyboardState {
    stack: Vec<u8>,
    inactive_stack: Vec<u8>,
    alt_screen: bool,
    modify_other_keys: ModifyOtherKeys,
    emit_replies: bool,
    replies: Vec<String>,
    /// Set when vte dispatches a sequence after which it is back in ground; it stops
    /// `advance_until_terminated` there.
    dispatched: bool,
}

impl KeyboardState {
    fn kitty_flags(&self) -> u8 {
        self.stack.last().copied().unwrap_or(0)
    }

    fn reset(&mut self) {
        self.stack.clear();
        self.inactive_stack.clear();
        self.alt_screen = false;
        self.modify_other_keys = ModifyOtherKeys::Off;
    }

    fn set_alt_screen(&mut self, alt: bool) {
        if self.alt_screen != alt {
            self.alt_screen = alt;
            std::mem::swap(&mut self.stack, &mut self.inactive_stack);
        }
    }
}

fn param_at(params: &Params, idx: usize) -> Option<u16> {
    params.iter().nth(idx).and_then(|sub| sub.first().copied())
}

impl Perform for KeyboardState {
    fn csi_dispatch(&mut self, params: &Params, intermediates: &[u8], ignore: bool, action: char) {
        self.dispatched = true;
        if ignore {
            return;
        }
        match (action, intermediates) {
            // Kitty keyboard protocol query: `CSI ? u` -> `CSI ? <flags> u`.
            ('u', [b'?']) if params.len() <= 1 && param_at(params, 0).unwrap_or(0) == 0 => {
                if self.emit_replies {
                    self.replies.push(format!("\x1b[?{}u", self.kitty_flags()));
                }
            }
            // Kitty keyboard protocol push: `CSI > [flags] u`.
            ('u', [b'>']) => {
                let flags = (param_at(params, 0).unwrap_or(0) as u8) & SUPPORTED_KITTY_FLAGS;
                if self.stack.len() >= MAX_STACK_DEPTH {
                    self.stack.remove(0);
                }
                self.stack.push(flags);
            }
            // Kitty keyboard protocol pop: `CSI < [count] u` (0 or omitted pops 1).
            ('u', [b'<']) => {
                let count = match param_at(params, 0) {
                    None | Some(0) => 1,
                    Some(n) => n as usize,
                };
                let new_len = self.stack.len().saturating_sub(count);
                self.stack.truncate(new_len);
            }
            // Kitty keyboard protocol set: `CSI = flags [; mode] u`.
            ('u', [b'=']) => {
                let flags = (param_at(params, 0).unwrap_or(0) as u8) & SUPPORTED_KITTY_FLAGS;
                let mode = match param_at(params, 1) {
                    None | Some(0) => 1,
                    Some(m) => m,
                };
                let current = self.kitty_flags();
                let next = match mode {
                    2 => current | flags,
                    3 => current & !flags,
                    _ => flags,
                };
                if let Some(top) = self.stack.last_mut() {
                    *top = next;
                } else {
                    self.stack.push(next);
                }
            }
            // xterm modifyOtherKeys set/reset: `CSI > 4 ; level m`, `CSI > 4 m`, or `CSI > m`.
            ('m', [b'>']) => match param_at(params, 0) {
                None | Some(0) => self.modify_other_keys = ModifyOtherKeys::Off,
                Some(4) => match param_at(params, 1).unwrap_or(0) {
                    0 => self.modify_other_keys = ModifyOtherKeys::Off,
                    1 => self.modify_other_keys = ModifyOtherKeys::ExceptWellDefined,
                    2 => self.modify_other_keys = ModifyOtherKeys::All,
                    _ => {}
                },
                _ => {}
            },
            // xterm modifyOtherKeys query: `CSI ? 4 m` -> `CSI > 4 ; level m`.
            ('m', [b'?']) if param_at(params, 0) == Some(4) => {
                if self.emit_replies {
                    self.replies.push(format!("\x1b[>4;{}m", self.modify_other_keys.level()));
                }
            }
            // Alternate screen enter/leave swaps Kitty keyboard stacks, matching Kitty/Alacritty.
            ('h', [b'?']) => {
                for sub in params.iter() {
                    if matches!(sub.first(), Some(47 | 1047 | 1049)) {
                        self.set_alt_screen(true);
                    }
                }
            }
            ('l', [b'?']) => {
                for sub in params.iter() {
                    if matches!(sub.first(), Some(47 | 1047 | 1049)) {
                        self.set_alt_screen(false);
                    }
                }
            }
            // DECSTR (soft terminal reset): `CSI ! p`.
            ('p', [b'!']) => {
                self.stack.clear();
                self.inactive_stack.clear();
                self.modify_other_keys = ModifyOtherKeys::Off;
            }
            _ => {}
        }
    }

    fn osc_dispatch(&mut self, _params: &[&[u8]], bell_terminated: bool) {
        // A string ended by ESC leaves the parser in that escape, not in ground.
        self.dispatched = bell_terminated;
    }

    fn terminated(&self) -> bool {
        self.dispatched
    }

    fn esc_dispatch(&mut self, intermediates: &[u8], ignore: bool, byte: u8) {
        self.dispatched = true;
        // RIS (full terminal reset): `ESC c`.
        if !ignore && intermediates.is_empty() && byte == b'c' {
            self.reset();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every byte through the parser, as the tracker worked before it skipped text.
    #[derive(Default)]
    struct Reference {
        parser: Parser,
        state: KeyboardState,
    }

    impl Reference {
        fn advance(&mut self, bytes: &[u8]) -> Vec<String> {
            self.state.emit_replies = true;
            self.state.replies.clear();
            self.parser.advance(&mut self.state, bytes);
            std::mem::take(&mut self.state.replies)
        }
    }

    #[test]
    fn skipping_text_tracks_the_same_modes() {
        let pieces: [&[u8]; 24] = [
            b"plain text ",
            b"\x1b]0;unterminated",
            b"\x1b]0;x\x1b",
            "한글 ✓ ".as_bytes(),
            b"\r\n",
            b"\x1b[1;32m",
            b"\x1b[>1u",
            b"\x1b[<u",
            b"\x1b[=1;2u",
            b"\x1b[?u",
            b"\x1b[>4;2m",
            b"\x1b[>4;1m",
            b"\x1b[?4m",
            b"\x1b[?1049h",
            b"\x1b[?1049l",
            b"\x1b[!p",
            b"\x1bc",
            b"\x1b]0;title\x07",
            b"\x1b]8;;http://x\x1b\\",
            b"\x1bP1$q\x1b\\",
            b"\x1b_apc text\x1b\\",
            b"\x1b[1;2;3;4;5;6;7;8;9;10;11;12;13;14;15;16;17;18;19;20;21;22;23;24;25;26;27;28;29;30;31;32;33;34m",
            b"\x1b[",
            b"\x18",
        ];
        let mut seed = 0x1234_5678_u32;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed as usize
        };
        for _ in 0..3000 {
            let stream: Vec<u8> = (0..40).flat_map(|_| pieces[next() % pieces.len()].iter().copied()).collect();
            let (mut fast, mut slow) = (KeyboardTracker::default(), Reference::default());
            let mut at = 0;
            while at < stream.len() {
                let end = (at + 1 + next() % 24).min(stream.len());
                let chunk = &stream[at..end];
                assert_eq!(fast.advance(chunk, true), slow.advance(chunk), "{stream:?} at {at}..{end}");
                assert_eq!(fast.state.stack, slow.state.stack);
                assert_eq!(fast.state.inactive_stack, slow.state.inactive_stack);
                assert_eq!(fast.modify_other_keys(), slow.state.modify_other_keys);
                at = end;
            }
        }
    }

    #[test]
    fn a_sequence_split_across_reads_is_still_seen() {
        let mut tracker = KeyboardTracker::default();
        assert!(tracker.advance(b"text \x1b[>", true).is_empty());
        assert!(tracker.advance(b"1", true).is_empty());
        assert!(tracker.advance(b"u more text", true).is_empty());
        assert_eq!(tracker.kitty_flags(), KITTY_DISAMBIGUATE);
        assert!(tracker.advance(b"plain text only", true).is_empty());
        assert_eq!(tracker.advance(b"\x1b[?u", true), vec!["\x1b[?1u"]);
    }

    #[test]
    fn a_string_ended_by_esc_leaves_the_parser_in_an_escape() {
        // The ESC that ends the string starts the next sequence, here cut off at the read.
        let mut tracker = KeyboardTracker::default();
        tracker.advance(b"\x1b]0;title\x1b", true);
        tracker.advance(b"[>1u", true);
        assert_eq!(tracker.kitty_flags(), KITTY_DISAMBIGUATE);
    }

    #[test]
    fn kitty_push_query_set_pop() {
        let mut tracker = KeyboardTracker::default();
        assert_eq!(tracker.advance(b"\x1b[?u", true), vec!["\x1b[?0u"]);
        assert_eq!(tracker.kitty_flags(), 0);

        // Push disambiguate; unsupported bits are masked out.
        assert!(tracker.advance(b"\x1b[>31u", true).is_empty());
        assert_eq!(tracker.kitty_flags(), KITTY_DISAMBIGUATE);
        assert_eq!(tracker.advance(b"\x1b[?u", true), vec!["\x1b[?1u"]);

        // Difference clears bit 0.
        tracker.advance(b"\x1b[=1;3u", true);
        assert_eq!(tracker.kitty_flags(), 0);

        // Union sets bit 0 back.
        tracker.advance(b"\x1b[=1;2u", true);
        assert_eq!(tracker.kitty_flags(), KITTY_DISAMBIGUATE);

        // Pop restores empty stack (0).
        tracker.advance(b"\x1b[<u", true);
        assert_eq!(tracker.kitty_flags(), 0);
    }

    #[test]
    fn kitty_stacks_are_separate_per_screen() {
        let mut tracker = KeyboardTracker::default();
        tracker.advance(b"\x1b[>1u", true);
        assert_eq!(tracker.kitty_flags(), KITTY_DISAMBIGUATE);

        // Entering alternate screen starts with its own empty stack.
        tracker.advance(b"\x1b[?1049h", true);
        assert_eq!(tracker.kitty_flags(), 0);

        // Leaving alternate screen restores the primary screen's flags.
        tracker.advance(b"\x1b[?1049l", true);
        assert_eq!(tracker.kitty_flags(), KITTY_DISAMBIGUATE);
    }

    #[test]
    fn kitty_stack_push_flood_is_bounded() {
        let mut tracker = KeyboardTracker::default();
        for _ in 0..5000 {
            tracker.advance(b"\x1b[>1u", true);
        }
        assert_eq!(tracker.kitty_flags(), KITTY_DISAMBIGUATE);
        assert!(tracker.state.stack.len() <= MAX_STACK_DEPTH);
    }

    #[test]
    fn modify_other_keys_set_query_reset() {
        let mut tracker = KeyboardTracker::default();
        assert_eq!(tracker.advance(b"\x1b[?4m", true), vec!["\x1b[>4;0m"]);

        tracker.advance(b"\x1b[>4;2m", true);
        assert_eq!(tracker.modify_other_keys(), ModifyOtherKeys::All);
        assert_eq!(tracker.advance(b"\x1b[?4m", true), vec!["\x1b[>4;2m"]);

        tracker.advance(b"\x1b[>4;1m", true);
        assert_eq!(tracker.modify_other_keys(), ModifyOtherKeys::ExceptWellDefined);

        // `CSI > 4 m` resets modifyOtherKeys.
        tracker.advance(b"\x1b[>4m", true);
        assert_eq!(tracker.modify_other_keys(), ModifyOtherKeys::Off);

        // `CSI > m` also resets.
        tracker.advance(b"\x1b[>4;2m\x1b[>m", true);
        assert_eq!(tracker.modify_other_keys(), ModifyOtherKeys::Off);
    }

    #[test]
    fn sequences_inside_osc_are_ignored() {
        let mut tracker = KeyboardTracker::default();
        tracker.advance(b"\x1b]0;\x1b[>1u\x1b[>4;2m\x07", true);
        // OSC ended early at the embedded ESC; verify a clean OSC without ESC does not trigger.
        tracker.reset();
        tracker.advance(b"\x1b]0;title [>1u [>4;2m\x07", true);
        assert_eq!(tracker.kitty_flags(), 0);
        assert_eq!(tracker.modify_other_keys(), ModifyOtherKeys::Off);
    }

    #[test]
    fn split_chunks_and_ris_reset() {
        let mut tracker = KeyboardTracker::default();
        tracker.advance(b"\x1b[>", true);
        tracker.advance(b"4;2", true);
        tracker.advance(b"m", true);
        assert_eq!(tracker.modify_other_keys(), ModifyOtherKeys::All);

        tracker.advance(b"\x1bc", true);
        assert_eq!(tracker.modify_other_keys(), ModifyOtherKeys::Off);
        assert_eq!(tracker.kitty_flags(), 0);
    }
}
