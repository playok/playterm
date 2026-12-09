//! Tracks extended keyboard protocols that `alacritty_terminal` leaves off or handles without
//! full support:
//! - Kitty keyboard protocol (`CSI > flags u`, `CSI < n u`, `CSI = flags ; mode u`, `CSI ? u`)
//!   with bounded primary / alternate screen stacks.
//! - xterm `modifyOtherKeys` (`CSI > 4 ; level m`, `CSI ? 4 m`).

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
}

impl Default for KeyboardTracker {
    fn default() -> Self {
        Self { parser: Parser::new(), state: KeyboardState::default() }
    }
}

impl KeyboardTracker {
    /// Advances the tracker with decoded UTF-8 bytes from the remote side.
    ///
    /// When `emit_replies` is `false` (during a charset-detection redraw), query replies are
    /// suppressed so the remote host does not receive duplicate answers.
    pub(crate) fn advance(&mut self, bytes: &[u8], emit_replies: bool) -> Vec<String> {
        self.state.emit_replies = emit_replies;
        self.state.replies.clear();
        self.parser.advance(&mut self.state, bytes);
        std::mem::take(&mut self.state.replies)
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

    fn esc_dispatch(&mut self, intermediates: &[u8], ignore: bool, byte: u8) {
        // RIS (full terminal reset): `ESC c`.
        if !ignore && intermediates.is_empty() && byte == b'c' {
            self.reset();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
