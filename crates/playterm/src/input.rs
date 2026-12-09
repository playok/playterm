//! Keyboard → VT byte sequence translation (xterm, Kitty keyboard protocol, and modifyOtherKeys).

use eframe::egui::{Key, Modifiers};
use playterm_term::{KeyboardMode, ModifyOtherKeys};

/// xterm / Kitty modifier parameter: 1 + shift(1) + alt(2) + ctrl(4).
fn modifier_param(mods: Modifiers) -> u8 {
    1 + u8::from(mods.shift) + 2 * u8::from(mods.alt) + 4 * u8::from(mods.ctrl)
}

/// Cursor-style key (arrows, Home, End, F1-F4): `ESC [ X`, `ESC O X` or `ESC [ 1 ; m X`.
fn cursor_key(final_byte: u8, mods: Modifiers, app_cursor: bool) -> Vec<u8> {
    let m = modifier_param(mods);
    if m > 1 {
        format!("\x1b[1;{m}{}", final_byte as char).into_bytes()
    } else if app_cursor {
        vec![0x1b, b'O', final_byte]
    } else {
        vec![0x1b, b'[', final_byte]
    }
}

/// F1-F4 always use SS3 when unmodified.
fn ss3_key(final_byte: u8, mods: Modifiers) -> Vec<u8> {
    cursor_key(final_byte, mods, true)
}

/// Tilde-style key: `ESC [ n ~` or `ESC [ n ; m ~`.
fn tilde_key(code: u8, mods: Modifiers) -> Vec<u8> {
    let m = modifier_param(mods);
    if m > 1 { format!("\x1b[{code};{m}~") } else { format!("\x1b[{code}~") }.into_bytes()
}

/// Kitty keyboard protocol `CSI u` sequence: `ESC [ code u` or `ESC [ code ; m u`.
fn csi_u(code: u8, mods: Modifiers) -> Vec<u8> {
    let m = modifier_param(mods);
    if m > 1 { format!("\x1b[{code};{m}u") } else { format!("\x1b[{code}u") }.into_bytes()
}

/// xterm `modifyOtherKeys` sequence: `ESC [ 27 ; m ; code ~`.
fn modify_other_key(code: u8, mods: Modifiers) -> Vec<u8> {
    format!("\x1b[27;{};{code}~", modifier_param(mods)).into_bytes()
}

fn letter(key: Key) -> Option<u8> {
    let name = key.name();
    (name.len() == 1 && name.as_bytes()[0].is_ascii_uppercase()).then(|| name.as_bytes()[0])
}

/// Unshifted ASCII codepoint for printable keys (lowercase letters, digits, space, punctuation).
fn ascii_key(key: Key) -> Option<u8> {
    if let Some(upper) = letter(key) {
        return Some(upper.to_ascii_lowercase());
    }
    let b = match key {
        Key::Num0 => b'0',
        Key::Num1 => b'1',
        Key::Num2 => b'2',
        Key::Num3 => b'3',
        Key::Num4 => b'4',
        Key::Num5 => b'5',
        Key::Num6 => b'6',
        Key::Num7 => b'7',
        Key::Num8 => b'8',
        Key::Num9 => b'9',
        Key::Space => b' ',
        Key::Colon => b':',
        Key::Comma => b',',
        Key::Backslash => b'\\',
        Key::Slash => b'/',
        Key::Pipe => b'|',
        Key::Questionmark => b'?',
        Key::Exclamationmark => b'!',
        Key::OpenBracket => b'[',
        Key::CloseBracket => b']',
        Key::OpenCurlyBracket => b'{',
        Key::CloseCurlyBracket => b'}',
        Key::Backtick => b'`',
        Key::Minus => b'-',
        Key::Period => b'.',
        Key::Plus => b'+',
        Key::Equals => b'=',
        Key::Semicolon => b';',
        Key::Quote => b'\'',
        _ => return None,
    };
    Some(b)
}

/// ASCII codepoint for `modifyOtherKeys` (uppercase letters when Shift is held).
fn modified_ascii_key(key: Key, shift: bool) -> Option<u8> {
    if let Some(upper) = letter(key) {
        return Some(if shift { upper } else { upper.to_ascii_lowercase() });
    }
    ascii_key(key)
}

/// Whether `key` is a printable key for which the OS may emit a trailing `Event::Text` when
/// pressed with Alt (Option on macOS). Non-printable keys (Enter, Tab, Escape, arrows, F-keys)
/// do not produce text events.
pub fn is_printable_key(key: Key) -> bool {
    ascii_key(key).is_some()
}

/// Bytes for a key press, or `None` if the key produces no terminal input by itself
/// (printable characters arrive separately as text events).
pub fn key_bytes(key: Key, mods: Modifiers, mode: KeyboardMode) -> Option<Vec<u8>> {
    let kitty = mode.kitty_disambiguate();
    let mok = mode.modify_other_keys;
    let modified = modifier_param(mods) > 1;
    let app_cursor = mode.app_cursor;

    let bytes = match key {
        Key::Enter => {
            if !modified {
                b"\r".to_vec()
            } else if kitty {
                csi_u(13, mods)
            } else if mok != ModifyOtherKeys::Off {
                modify_other_key(13, mods)
            } else if mods.alt && !mods.ctrl && !mods.shift {
                b"\x1b\r".to_vec()
            } else {
                b"\r".to_vec()
            }
        }
        Key::Backspace => {
            if !modified {
                vec![0x7f]
            } else if kitty {
                csi_u(127, mods)
            } else if mok == ModifyOtherKeys::All || (mok == ModifyOtherKeys::ExceptWellDefined && !(mods.ctrl && !mods.shift && !mods.alt))
            {
                modify_other_key(127, mods)
            } else if mods.ctrl {
                vec![0x08]
            } else {
                vec![0x7f]
            }
        }
        Key::Tab => {
            if !modified {
                b"\t".to_vec()
            } else if kitty {
                csi_u(9, mods)
            } else if mok == ModifyOtherKeys::All || (mok == ModifyOtherKeys::ExceptWellDefined && !(mods.shift && !mods.ctrl && !mods.alt))
            {
                modify_other_key(9, mods)
            } else if mods.shift {
                b"\x1b[Z".to_vec()
            } else {
                b"\t".to_vec()
            }
        }
        Key::Escape => {
            if kitty {
                csi_u(27, mods)
            } else if modified && mok != ModifyOtherKeys::Off {
                modify_other_key(27, mods)
            } else {
                vec![0x1b]
            }
        }

        Key::ArrowUp => cursor_key(b'A', mods, app_cursor),
        Key::ArrowDown => cursor_key(b'B', mods, app_cursor),
        Key::ArrowRight => cursor_key(b'C', mods, app_cursor),
        Key::ArrowLeft => cursor_key(b'D', mods, app_cursor),
        Key::Home => cursor_key(b'H', mods, app_cursor),
        Key::End => cursor_key(b'F', mods, app_cursor),

        Key::Insert => tilde_key(2, mods),
        Key::Delete => tilde_key(3, mods),
        Key::PageUp => tilde_key(5, mods),
        Key::PageDown => tilde_key(6, mods),

        Key::F1 => ss3_key(b'P', mods),
        Key::F2 => ss3_key(b'Q', mods),
        Key::F3 => ss3_key(b'R', mods),
        Key::F4 => ss3_key(b'S', mods),
        Key::F5 => tilde_key(15, mods),
        Key::F6 => tilde_key(17, mods),
        Key::F7 => tilde_key(18, mods),
        Key::F8 => tilde_key(19, mods),
        Key::F9 => tilde_key(20, mods),
        Key::F10 => tilde_key(21, mods),
        Key::F11 => tilde_key(23, mods),
        Key::F12 => tilde_key(24, mods),

        _ if mods.ctrl && !mods.alt => {
            if kitty {
                csi_u(ascii_key(key)?, mods)
            } else if mok == ModifyOtherKeys::All {
                modify_other_key(modified_ascii_key(key, mods.shift)?, mods)
            } else if mok == ModifyOtherKeys::ExceptWellDefined {
                if !mods.shift
                    && let Some(legacy) = ctrl_key(key)
                {
                    legacy
                } else {
                    modify_other_key(modified_ascii_key(key, mods.shift)?, mods)
                }
            } else {
                return ctrl_key(key);
            }
        }
        _ if mods.alt && !mods.ctrl => {
            if kitty {
                csi_u(ascii_key(key)?, mods)
            } else if mok == ModifyOtherKeys::All {
                modify_other_key(modified_ascii_key(key, mods.shift)?, mods)
            } else {
                // Meta: ESC prefix. Only letters, so AltGr layouts and text input stay untouched.
                let l = letter(key)?;
                let c = if mods.shift { l } else { l.to_ascii_lowercase() };
                vec![0x1b, c]
            }
        }
        _ => return None,
    };
    Some(bytes)
}

fn ctrl_key(key: Key) -> Option<Vec<u8>> {
    if let Some(l) = letter(key) {
        return Some(vec![l - b'A' + 1]);
    }
    let b = match key {
        Key::Space | Key::Num2 => 0x00,
        Key::OpenBracket | Key::Num3 => 0x1b,
        Key::Backslash | Key::Num4 => 0x1c,
        Key::CloseBracket | Key::Num5 => 0x1d,
        Key::Num6 => 0x1e,
        Key::Minus | Key::Num7 => 0x1f,
        Key::Slash => 0x1f,
        Key::Num8 => 0x7f,
        _ => return None,
    };
    Some(vec![b])
}

/// Prepares clipboard text for sending: newlines become CR (what Enter sends), and
/// bracketed-paste markers are added when the remote application asked for them.
pub fn paste_bytes(text: &str, bracketed: bool) -> String {
    let normalized = text.replace("\r\n", "\r").replace('\n', "\r");
    if bracketed {
        // Pasted text must not end the paste early: an end marker in it (even one that only
        // forms once another is removed, "\x1b[20\x1b[201~1~") would let the rest run as typed
        // commands. Like xterm, no escape (ESC, or the 8-bit CSI) goes through at all.
        let inner: String = normalized.chars().filter(|&c| c != '\x1b' && c != '\u{9b}').collect();
        format!("\x1b[200~{inner}\x1b[201~")
    } else {
        normalized
    }
}

#[cfg(test)]
mod tests {
    use playterm_term::KITTY_DISAMBIGUATE;

    use super::*;

    const NONE: Modifiers = Modifiers::NONE;
    const LEGACY: KeyboardMode = KeyboardMode { app_cursor: false, kitty_flags: 0, modify_other_keys: ModifyOtherKeys::Off };
    const APP_CURSOR: KeyboardMode = KeyboardMode { app_cursor: true, ..LEGACY };
    const KITTY: KeyboardMode = KeyboardMode { kitty_flags: KITTY_DISAMBIGUATE, ..LEGACY };
    const MOK1: KeyboardMode = KeyboardMode { modify_other_keys: ModifyOtherKeys::ExceptWellDefined, ..LEGACY };
    const MOK2: KeyboardMode = KeyboardMode { modify_other_keys: ModifyOtherKeys::All, ..LEGACY };

    #[test]
    fn arrows_follow_cursor_mode() {
        assert_eq!(key_bytes(Key::ArrowUp, NONE, LEGACY).unwrap(), b"\x1b[A");
        assert_eq!(key_bytes(Key::ArrowUp, NONE, APP_CURSOR).unwrap(), b"\x1bOA");
        assert_eq!(key_bytes(Key::ArrowLeft, Modifiers::CTRL, APP_CURSOR).unwrap(), b"\x1b[1;5D");
    }

    #[test]
    fn control_letters() {
        assert_eq!(key_bytes(Key::C, Modifiers::CTRL, LEGACY).unwrap(), vec![0x03]);
        assert_eq!(key_bytes(Key::Z, Modifiers::CTRL, LEGACY).unwrap(), vec![0x1a]);
        assert_eq!(key_bytes(Key::OpenBracket, Modifiers::CTRL, LEGACY).unwrap(), vec![0x1b]);
        assert_eq!(key_bytes(Key::Space, Modifiers::CTRL, LEGACY).unwrap(), vec![0x00]);
        assert_eq!(key_bytes(Key::A, NONE, LEGACY), None);
    }

    #[test]
    fn function_and_editing_keys() {
        assert_eq!(key_bytes(Key::F1, NONE, LEGACY).unwrap(), b"\x1bOP");
        assert_eq!(key_bytes(Key::F5, NONE, LEGACY).unwrap(), b"\x1b[15~");
        assert_eq!(key_bytes(Key::Delete, Modifiers::SHIFT, LEGACY).unwrap(), b"\x1b[3;2~");
        assert_eq!(key_bytes(Key::Tab, Modifiers::SHIFT, LEGACY).unwrap(), b"\x1b[Z");
    }

    #[test]
    fn alt_letter_is_meta() {
        assert_eq!(key_bytes(Key::B, Modifiers::ALT, LEGACY).unwrap(), b"\x1bb");
        // AltGr (Ctrl+Alt) must not be intercepted.
        assert_eq!(key_bytes(Key::Q, Modifiers::ALT | Modifiers::CTRL, LEGACY), None);
        assert_eq!(key_bytes(Key::Q, Modifiers::ALT | Modifiers::CTRL, KITTY), None);
    }

    #[test]
    fn modified_enter_in_legacy_mode() {
        assert_eq!(key_bytes(Key::Enter, NONE, LEGACY).unwrap(), b"\r");
        assert_eq!(key_bytes(Key::Enter, Modifiers::SHIFT, LEGACY).unwrap(), b"\r");
        assert_eq!(key_bytes(Key::Enter, Modifiers::CTRL, LEGACY).unwrap(), b"\r");
        assert_eq!(key_bytes(Key::Enter, Modifiers::ALT, LEGACY).unwrap(), b"\x1b\r");
    }

    #[test]
    fn kitty_disambiguate_encodes_modified_enter_and_controls() {
        // Plain Enter, Tab, Backspace keep legacy bytes; Escape is disambiguated.
        assert_eq!(key_bytes(Key::Enter, NONE, KITTY).unwrap(), b"\r");
        assert_eq!(key_bytes(Key::Tab, NONE, KITTY).unwrap(), b"\t");
        assert_eq!(key_bytes(Key::Backspace, NONE, KITTY).unwrap(), vec![0x7f]);
        assert_eq!(key_bytes(Key::Escape, NONE, KITTY).unwrap(), b"\x1b[27u");

        // Modified Enter (Claude Code multiline newline).
        assert_eq!(key_bytes(Key::Enter, Modifiers::SHIFT, KITTY).unwrap(), b"\x1b[13;2u");
        assert_eq!(key_bytes(Key::Enter, Modifiers::ALT, KITTY).unwrap(), b"\x1b[13;3u");
        assert_eq!(key_bytes(Key::Enter, Modifiers::CTRL, KITTY).unwrap(), b"\x1b[13;5u");
        assert_eq!(key_bytes(Key::Enter, Modifiers::CTRL | Modifiers::SHIFT, KITTY).unwrap(), b"\x1b[13;6u");

        // Modified Tab, Backspace, Ctrl/Alt keys.
        assert_eq!(key_bytes(Key::Tab, Modifiers::SHIFT, KITTY).unwrap(), b"\x1b[9;2u");
        assert_eq!(key_bytes(Key::Backspace, Modifiers::CTRL, KITTY).unwrap(), b"\x1b[127;5u");
        assert_eq!(key_bytes(Key::C, Modifiers::CTRL, KITTY).unwrap(), b"\x1b[99;5u");
        assert_eq!(key_bytes(Key::C, Modifiers::CTRL | Modifiers::SHIFT, KITTY).unwrap(), b"\x1b[99;6u");
        assert_eq!(key_bytes(Key::B, Modifiers::ALT, KITTY).unwrap(), b"\x1b[98;3u");

        // Plain and Shift-only printable keys still flow through text / IME events.
        assert_eq!(key_bytes(Key::A, NONE, KITTY), None);
        assert_eq!(key_bytes(Key::A, Modifiers::SHIFT, KITTY), None);
    }

    #[test]
    fn modify_other_keys_encodes_modified_enter() {
        for mode in [MOK1, MOK2] {
            assert_eq!(key_bytes(Key::Enter, NONE, mode).unwrap(), b"\r");
            assert_eq!(key_bytes(Key::Enter, Modifiers::SHIFT, mode).unwrap(), b"\x1b[27;2;13~");
            assert_eq!(key_bytes(Key::Enter, Modifiers::ALT, mode).unwrap(), b"\x1b[27;3;13~");
            assert_eq!(key_bytes(Key::Enter, Modifiers::CTRL, mode).unwrap(), b"\x1b[27;5;13~");
        }
        // Level 1 keeps well-defined Ctrl+C and Shift+Tab; level 2 encodes them.
        assert_eq!(key_bytes(Key::C, Modifiers::CTRL, MOK1).unwrap(), vec![0x03]);
        assert_eq!(key_bytes(Key::Tab, Modifiers::SHIFT, MOK1).unwrap(), b"\x1b[Z");
        assert_eq!(key_bytes(Key::C, Modifiers::CTRL | Modifiers::SHIFT, MOK1).unwrap(), b"\x1b[27;6;67~");
        assert_eq!(key_bytes(Key::C, Modifiers::CTRL, MOK2).unwrap(), b"\x1b[27;5;99~");
        assert_eq!(key_bytes(Key::Tab, Modifiers::SHIFT, MOK2).unwrap(), b"\x1b[27;2;9~");

        // Kitty protocol takes precedence when both are enabled.
        let both = KeyboardMode { kitty_flags: KITTY_DISAMBIGUATE, modify_other_keys: ModifyOtherKeys::All, ..LEGACY };
        assert_eq!(key_bytes(Key::Enter, Modifiers::SHIFT, both).unwrap(), b"\x1b[13;2u");
    }

    #[test]
    fn paste_normalizes_newlines() {
        assert_eq!(paste_bytes("a\r\nb\nc", false), "a\rb\rc");
        assert_eq!(paste_bytes("x\x1b[201~y", true), "\x1b[200~x[201~y\x1b[201~");
    }

    #[test]
    fn pasted_text_cannot_end_a_bracketed_paste() {
        for payload in ["a\x1b[201~rm -rf ~\n", "\x1b[20\x1b[201~1~rm -rf ~\n", "a\u{9b}201~b", "\x1b\x1b[201~[201~x"] {
            let sent = paste_bytes(payload, true);
            let inner = &sent["\x1b[200~".len()..sent.len() - "\x1b[201~".len()];
            assert!(!inner.contains('\x1b') && !inner.contains('\u{9b}'), "{payload:?} -> {sent:?}");
            assert_eq!(sent.matches("\x1b[201~").count(), 1, "only the real end marker: {sent:?}");
        }
        // Without bracketed paste the text goes as it is (newlines as Enter).
        assert_eq!(paste_bytes("a\nb", false), "a\rb");
    }
}
