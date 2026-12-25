//! Terminal widget: paints the grid and turns keyboard/IME/wheel input into session input.

use std::time::Duration;

use eframe::egui::{self, Color32, Event, EventFilter, FontFamily, FontId, ImeEvent, Pos2, Rect, Sense, Shape, Stroke, Vec2};
use playterm_config::{ClipboardKeys, CursorLook};
use playterm_i18n::{t, tr};
use playterm_term::{Cell, CursorShape, Flags, Link, Point, Rgb, SearchMatch, SelectionType, Side, TermMode};

use crate::clip_keys::{self, ClipAction};
use crate::input::{is_printable_key, key_bytes, paste_bytes};
use crate::mouse::{self, MouseAction, MouseButton, MouseMods};
use crate::search_bar::{self, BarAction};
use crate::session::{Session, SessionState};
use crate::{boxdraw, clipboard, cursor, toast};

/// How the terminal is drawn (from the app settings).
#[derive(Clone, Debug)]
pub struct ViewStyle {
    pub font_size: f32,
    pub selection: Color32,
    pub clipboard: ClipboardKeys,
    /// Sites connected to lately, newest first, for the start screen.
    pub recent: Vec<RecentSite>,
    /// Alt (Option on macOS) + key is sent as Meta: ESC and the key.
    pub alt_is_meta: bool,
    /// Ctrl+click (Cmd+click on macOS) opens the http(s) link under the pointer (#251).
    pub clickable_links: bool,
    /// The cursor blinks, unless the program asks for a steady one (#334).
    pub cursor_blink: bool,
    /// The cursor while the program has not asked for a shape (#339).
    pub cursor_look: CursorLook,
}

/// A recently connected site, as the start screen lists it.
#[derive(Clone, Debug)]
pub struct RecentSite {
    pub id: String,
    pub name: String,
    pub protocol: playterm_net::Protocol,
}

/// What the terminal widget asks of the app this frame.
#[derive(Default)]
pub struct ViewOutput {
    /// Ctrl+wheel notches or a touchpad pinch, in font size steps (positive = larger).
    pub zoom_steps: f32,
    /// What was typed in this tab, for simultaneous input to other tabs.
    pub inputs: Vec<UserInput>,
    /// The view has the keyboard focus.
    pub focused: bool,
    /// Something clicked in the view asks the app for this (the connection line).
    pub command: Option<crate::menu::Command>,
    /// The connection line's "Reconnect" was clicked (the tab's index is the dock's to know).
    pub reconnect: bool,
}

/// Keyboard input as typed (before encoding), so it can be repeated in another tab with that
/// tab's own key modes and charset.
#[derive(Clone, Debug)]
pub enum UserInput {
    Text(String),
    Key {
        key: egui::Key,
        modifiers: egui::Modifiers,
    },
    /// Control bytes that are the same everywhere (Ctrl+C, Ctrl+X).
    Bytes(Vec<u8>),
    Paste(String),
}

impl UserInput {
    /// Types this into `session`.
    pub fn send_to(&self, session: &mut Session) {
        // A remote desktop takes typed text; terminal key sequences mean nothing there.
        if session.is_rdp() {
            if let UserInput::Text(text) | UserInput::Paste(text) = self {
                session.send_text(text);
            }
            return;
        }
        match self {
            UserInput::Text(text) => session.send_text(text),
            UserInput::Key { key, modifiers } => {
                let keyboard = session.terminal.keyboard_mode();
                if let Some(bytes) = key_bytes(*key, *modifiers, keyboard) {
                    session.send_bytes(bytes);
                }
            }
            UserInput::Bytes(bytes) => session.send_bytes(bytes.clone()),
            UserInput::Paste(text) => paste(session, text),
        }
    }
}
/// Max time between presses that still counts as a double/triple click, in seconds.
const MULTI_CLICK_SECS: f64 = 0.4;

pub fn bold_family() -> FontFamily {
    FontFamily::Name("mono-bold".into())
}

#[derive(Clone, Copy)]
struct CellSize {
    w: f32,
    h: f32,
}

fn cell_size(ctx: &egui::Context, font_size: f32) -> CellSize {
    let font = FontId::monospace(font_size);
    ctx.fonts_mut(|f| CellSize { w: f.glyph_width(&font, 'M'), h: f.row_height(&font) })
}

fn c32(rgb: Rgb) -> Color32 {
    Color32::from_rgb(rgb.r, rgb.g, rgb.b)
}

/// Shows the terminal of `session` in all remaining space of `ui`.
///
/// `autofocus` grabs keyboard focus when nothing else has it (false while a dialog is open).
pub fn show(ui: &mut egui::Ui, session: &mut Session, autofocus: bool, style: &ViewStyle) -> ViewOutput {
    let mut output = ViewOutput::default();
    let cell = cell_size(ui.ctx(), style.font_size);
    // The whole area takes clicks and is painted in the terminal background; the text grid
    // sits inside it with a margin, so the first column does not touch the border.
    let full = ui.available_rect_before_wrap();
    // Where input goes, on a line of its own above the terminal (remote tabs).
    let line = session.connection_line();
    let area = match &line {
        Some(text) => {
            let (strip, rest) = full.split_top_bottom_at_y(full.top() + LINE_HEIGHT);
            match connection_line(ui, session, strip, text) {
                Some(LineAction::EditSite(id)) => output.command = Some(crate::menu::Command::EditSite(id)),
                Some(LineAction::Reconnect) => output.reconnect = true,
                None => {}
            }
            rest
        }
        None => full,
    };
    let response = ui.allocate_rect(area, Sense::click_and_drag());
    // The find bar takes a strip of its own at the top: it never covers output.
    let (bar_strip, grid_area) = match session.search {
        Some(_) => {
            let (strip, rest) = area.split_top_bottom_at_y(area.top() + search_bar::HEIGHT);
            (Some(strip), rest)
        }
        None => (None, area),
    };
    let rect = text_rect(grid_area);

    if response.clicked() || (autofocus && ui.memory(|m| m.focused().is_none())) {
        response.request_focus();
    }
    // A modal above the terminal (confirmations, SFTP prompts) must not leak keys into the
    // shell even though the terminal may still hold keyboard focus underneath it.
    let behind_modal = !ui.memory(|m| m.allows_interaction(ui.layer_id()));
    let focused = response.has_focus() && !behind_modal;
    if focused {
        // Keep Tab/arrows/Escape for the terminal instead of egui focus navigation.
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(response.id, EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true })
        });
    }

    let cols = (rect.width() / cell.w).floor().max(2.0) as usize;
    let rows = (rect.height() / cell.h).floor().max(1.0) as usize;
    session.resize(cols, rows);

    let mode = *session.terminal.term().mode();
    // Focus reports follow the OS window as well (switching to another application).
    let has_focus = focused && ui.input(|i| i.focused);
    if let Some(report) = mouse::focus(mode, has_focus).filter(|_| has_focus != session.mouse.last_focus) {
        session.send_bytes(report.to_vec());
    }
    let now = ui.input(|i| i.time);
    if has_focus != session.mouse.last_focus {
        session.blink_since = now;
    }
    session.mouse.last_focus = has_focus;

    output.focused = response.has_focus();
    let was_composing = !session.preedit.is_empty();
    if focused {
        handle_keyboard(ui, session, &style.clipboard, style.alt_is_meta, &mut output.inputs);
    }

    // Mouse goes to the application when it asked for it (vim `mouse=a`, htop, mc, tmux),
    // except with Shift held, which always selects locally like xterm and Windows Terminal.
    // A gesture already in progress keeps its route until the button is released.
    let shift = ui.input(|i| i.modifiers.shift);
    let report = !session.click.dragging && (session.mouse.pressed.is_some() || (mouse::reporting(mode) && !shift && !behind_modal));
    // With Ctrl (Cmd on macOS) held, a link under the pointer takes the click, before
    // selection and mouse reporting.
    let link = hovered_link(ui, session, &response, rect, cell, style.clickable_links && !behind_modal);
    if let Some(link) = &link {
        if ui.input(|i| i.pointer.primary_pressed()) {
            ui.ctx().open_url(egui::OpenUrl::new_tab(&link.uri));
        }
    } else if report {
        report_mouse(ui, session, &response, rect, cell, mode);
    } else {
        handle_mouse(ui, session, &response, rect, cell, &style.clipboard);
    }
    if response.hovered() && !behind_modal {
        ui.ctx().set_cursor_icon(match (&link, report) {
            (Some(_), _) => egui::CursorIcon::PointingHand,
            (None, true) => egui::CursorIcon::Default,
            (None, false) => egui::CursorIcon::Text,
        });
        if let Some(link) = &link {
            // The address itself: an OSC 8 link's text can say anything.
            response.clone().on_hover_text_at_pointer(&link.uri);
        }
        // Ctrl+wheel (and a touchpad pinch) sizes the font instead of scrolling.
        let (zoom, ctrl) = ui.input(|i| (i.zoom_delta(), i.modifiers.ctrl));
        if ctrl {
            output.zoom_steps = zoom_wheel_steps(ui);
        } else if zoom != 1.0 {
            // A pinch: about one step per 10 %.
            output.zoom_steps = zoom.ln() / 1.1f32.ln();
        } else {
            handle_wheel(ui, session, rect, cell, report);
        }
    }
    if !report {
        let ctrl = ui.input(|i| i.modifiers.ctrl);
        if clip_keys::paste_click(&response, &style.clipboard, ctrl) {
            if let Some(text) = clipboard::read_text() {
                request_paste(session, text, &mut output.inputs, &style.clipboard);
            }
        } else {
            response.context_menu(|ui| context_menu(ui, session, &style.clipboard));
        }
    }

    let matches = match session.search.as_mut() {
        Some(bar) => bar.visible_matches(&session.terminal),
        None => Vec::new(),
    };
    // The cursor stays on screen while typing, pasting and composing.
    if was_composing || !session.preedit.is_empty() || !output.inputs.is_empty() {
        session.blink_since = now;
    }
    let mut cursor_lit = true;
    if has_focus && style.cursor_blink && cursor_can_blink(session) {
        let (lit, next) = blink_phase(now - session.blink_since);
        cursor_lit = lit;
        ui.ctx().request_repaint_after(next);
    }
    paint(ui, session, area, rect, cell, focused, cursor_lit, style, &matches, link.as_ref());
    if session.start_screen && session.state == SessionState::Local {
        output.command = output.command.or(start_screen(ui, rect, style));
    }
    if let (Some(bar), Some(strip)) = (session.search.as_mut(), bar_strip)
        && let BarAction::Close = bar.show(ui, &mut session.terminal, strip)
    {
        session.search = None;
    }

    if focused {
        let cursor = cursor_rect(session, rect.min, cell);
        ui.ctx().output_mut(|o| {
            o.ime = Some(egui::output::IMEOutput {
                purpose: egui::IMEPurpose::Terminal,
                rect,
                cursor_rect: cursor,
                should_interrupt_composition: false,
            })
        });
    }
    output
}

/// How long a blinking cursor stays lit, then dark, in seconds (as in Windows).
const BLINK_SECS: f64 = 0.53;

/// Whether the cursor is lit `elapsed` seconds into its blinking, and the time until that changes.
fn blink_phase(elapsed: f64) -> (bool, Duration) {
    let elapsed = elapsed.max(0.0);
    let phase = (elapsed / BLINK_SECS).floor();
    (phase % 2.0 == 0.0, Duration::from_secs_f64(((phase + 1.0) * BLINK_SECS - elapsed).max(0.0)))
}

/// Whether there is a cursor to blink: the program shows one and did not ask for a steady one,
/// no composition is drawn in its place, and the view is not scrolled into the history. Otherwise
/// nothing needs redrawing.
fn cursor_can_blink(session: &Session) -> bool {
    let term = session.terminal.term();
    session.terminal.cursor_blinking()
        && term.mode().contains(TermMode::SHOW_CURSOR)
        && term.grid().display_offset() == 0
        && session.preedit.is_empty()
}

fn handle_keyboard(ui: &egui::Ui, session: &mut Session, keys: &ClipboardKeys, alt_is_meta: bool, inputs: &mut Vec<UserInput>) {
    let events = ui.input(|i| i.events.clone());
    let keyboard = session.terminal.keyboard_mode();
    // Alt+printable is sent from the key event; drop the text event that may follow.
    let mut skip_text = false;

    for event in events {
        match event {
            Event::Text(text) => {
                if !std::mem::take(&mut skip_text) {
                    session.send_text(&text);
                    inputs.push(UserInput::Text(text));
                }
            }
            Event::Key { key, pressed: true, modifiers, .. }
                if let Some(action) = clip_keys::terminal_action(key, modifiers, keys, session.terminal.has_selection()) =>
            {
                skip_text = false;
                match action {
                    ClipAction::Copy => {
                        copy_selection(ui.ctx(), session);
                    }
                    ClipAction::Paste => {
                        if let Some(text) = clipboard::read_text() {
                            request_paste(session, text, inputs, keys);
                        }
                    }
                }
            }
            Event::Key { key, pressed: true, modifiers, .. } => {
                skip_text = false;
                // Option not as Meta (macOS setting): the character macOS made of it comes as
                // text; the key itself is sent as without Option.
                let modifiers = if alt_is_meta { modifiers } else { egui::Modifiers { alt: false, ..modifiers } };
                if let Some(bytes) = key_bytes(key, modifiers, keyboard) {
                    skip_text = modifiers.alt && !modifiers.ctrl && is_printable_key(key);
                    session.send_bytes(bytes);
                    inputs.push(UserInput::Key { key, modifiers });
                }
            }
            // egui's clipboard shortcuts are off (see `clip_keys`); a keyboard's own Copy / Cut /
            // Paste keys still arrive this way.
            Event::Copy => {
                if !copy_selection(ui.ctx(), session) {
                    session.send_bytes(vec![0x03]);
                    inputs.push(UserInput::Bytes(vec![0x03]));
                }
            }
            Event::Cut => {
                session.send_bytes(vec![0x18]);
                inputs.push(UserInput::Bytes(vec![0x18]));
            }
            Event::Paste(text) => request_paste(session, text, inputs, keys),
            Event::Ime(ImeEvent::Preedit { text, .. }) => session.preedit = text,
            Event::Ime(ImeEvent::Commit(text)) => {
                session.preedit.clear();
                session.send_text(&text);
                inputs.push(UserInput::Text(text));
            }
            _ => {}
        }
    }
}

/// Copies the selection to the clipboard and clears it. Returns `false` if nothing was selected.
pub fn copy_selection(ctx: &egui::Context, session: &mut Session) -> bool {
    match session.terminal.selection_text() {
        Some(text) => {
            toast::copied(ctx, &text);
            ctx.copy_text(text);
            session.terminal.clear_selection();
            true
        }
        None => false,
    }
}

/// Pastes `text` (recording it in `inputs` for simultaneous input), or holds it in
/// [`Session::pending_paste`] for the user to confirm first (see [`needs_paste_confirm`]).
pub fn request_paste(session: &mut Session, text: String, inputs: &mut Vec<UserInput>, keys: &ClipboardKeys) {
    if keys.confirm_multiline_paste && needs_paste_confirm(session, &text) {
        session.pending_paste = Some(text);
    } else {
        paste(session, &text);
        inputs.push(UserInput::Paste(text));
    }
}

/// Whether pasting `text` would run several commands: more than one line (a single trailing
/// line break aside) into a connected tab whose program did not ask for bracketed paste, so
/// every line ends with Enter.
pub fn needs_paste_confirm(session: &Session, text: &str) -> bool {
    let body = text.strip_suffix("\r\n").or_else(|| text.strip_suffix('\n')).unwrap_or(text);
    session.state == SessionState::Connected
        && !session.terminal.term().mode().contains(TermMode::BRACKETED_PASTE)
        && body.contains(['\n', '\r'])
}

pub fn paste(session: &mut Session, text: &str) {
    let bracketed = session.terminal.term().mode().contains(TermMode::BRACKETED_PASTE);
    session.send_paste(&paste_bytes(text, bracketed));
}

fn context_menu(ui: &mut egui::Ui, session: &mut Session, keys: &ClipboardKeys) {
    let copy = egui::Button::new(t!("common.copy")).shortcut_text(clip_keys::copy_hint(keys));
    if ui.add_enabled(session.terminal.has_selection(), copy).clicked() {
        copy_selection(ui.ctx(), session);
        ui.close();
    }
    if ui.add(egui::Button::new(t!("common.paste")).shortcut_text(clip_keys::paste_hint(keys))).clicked() {
        if let Some(text) = clipboard::read_text() {
            request_paste(session, text, &mut Vec::new(), keys);
        }
        ui.close();
    }
    ui.separator();
    if ui.button(t!("common.select_all")).clicked() {
        session.terminal.select_all();
        ui.close();
    }
}

/// Grid point and cell half under a screen position (clamped to the terminal area).
fn cell_at(session: &Session, rect: Rect, cell: CellSize, pos: Pos2) -> (Point, Side) {
    let x = ((pos.x - rect.left()) / cell.w).max(0.0);
    let y = ((pos.y - rect.top()) / cell.h).max(0.0);
    let col = x.floor() as usize;
    let side = if col >= session.terminal.cols() || x.fract() >= 0.5 { Side::Right } else { Side::Left };
    (session.terminal.viewport_point(y.floor() as usize, col), side)
}

fn handle_mouse(ui: &egui::Ui, session: &mut Session, response: &egui::Response, rect: Rect, cell: CellSize, keys: &ClipboardKeys) {
    let (pressed, down, pos, shift, time) =
        ui.input(|i| (i.pointer.primary_pressed(), i.pointer.primary_down(), i.pointer.interact_pos(), i.modifiers.shift, i.time));
    let Some(pos) = pos else { return };

    if pressed && response.hovered() {
        let (point, side) = cell_at(session, rect, cell, pos);
        let click = &mut session.click;
        click.count = match click.last {
            Some((t, p)) if time - t < MULTI_CLICK_SECS && p == point => click.count % 3 + 1,
            _ => 1,
        };
        click.last = Some((time, point));
        click.dragging = true;

        if click.count == 1 && shift && session.terminal.has_selection() {
            session.terminal.update_selection(point, side);
        } else {
            let ty = match click.count {
                1 => SelectionType::Simple,
                2 => SelectionType::Semantic,
                _ => SelectionType::Lines,
            };
            session.terminal.start_selection(ty, point, side);
        }
    } else if session.click.dragging {
        if !down {
            session.click.dragging = false;
            // Copy on select: the selection stays on screen.
            if keys.copy_on_select
                && let Some(text) = session.terminal.selection_text().filter(|t| !t.is_empty())
            {
                toast::copied(ui.ctx(), &text);
                ui.ctx().copy_text(text);
            }
            return;
        }
        // Dragging past the top/bottom edge scrolls through the history.
        if pos.y < rect.top() {
            session.terminal.scroll_lines(1);
            ui.ctx().request_repaint();
        } else if pos.y > rect.bottom() {
            session.terminal.scroll_lines(-1);
            ui.ctx().request_repaint();
        }
        let clamped = Pos2::new(pos.x, pos.y.clamp(rect.top(), rect.bottom() - 1.0));
        let (point, side) = cell_at(session, rect, cell, clamped);
        session.terminal.update_selection(point, side);
    }
}

/// The link under the pointer while Ctrl (Cmd on macOS) is held and no gesture is under way.
fn hovered_link(ui: &egui::Ui, session: &Session, response: &egui::Response, rect: Rect, cell: CellSize, enabled: bool) -> Option<Link> {
    let (command, pos) = ui.input(|i| (i.modifiers.command, i.pointer.hover_pos()));
    if !enabled || !command || !response.hovered() || session.click.dragging || session.mouse.pressed.is_some() {
        return None;
    }
    let pos = pos.filter(|p| rect.contains(*p))?;
    let col = ((pos.x - rect.left()) / cell.w).floor() as usize;
    let row = ((pos.y - rect.top()) / cell.h).floor() as usize;
    if col >= session.terminal.cols() || row >= session.terminal.rows() {
        return None;
    }
    session.terminal.link_at(session.terminal.viewport_point(row, col))
}

/// 0-based viewport cell under a screen position, clamped to the grid.
fn viewport_cell(session: &Session, rect: Rect, cell: CellSize, pos: Pos2) -> (usize, usize) {
    let col = ((pos.x - rect.left()) / cell.w).floor().max(0.0) as usize;
    let row = ((pos.y - rect.top()) / cell.h).floor().max(0.0) as usize;
    (col.min(session.terminal.cols() - 1), row.min(session.terminal.rows() - 1))
}

fn mouse_mods(m: egui::Modifiers) -> MouseMods {
    MouseMods { shift: m.shift, alt: m.alt, ctrl: m.ctrl }
}

/// Forwards clicks, drags and motion to the application as xterm mouse reports.
fn report_mouse(ui: &egui::Ui, session: &mut Session, response: &egui::Response, rect: Rect, cell: CellSize, mode: TermMode) {
    let (events, modifiers) = ui.input(|i| (i.events.clone(), i.modifiers));
    let over_terminal = |pos: Pos2| response.hovered() && rect.contains(pos);

    for event in events {
        match event {
            Event::PointerButton { pos, button, pressed, modifiers } => {
                let button = match button {
                    egui::PointerButton::Primary => MouseButton::Left,
                    egui::PointerButton::Secondary => MouseButton::Right,
                    egui::PointerButton::Middle => MouseButton::Middle,
                    _ => continue,
                };
                let (col, row) = viewport_cell(session, rect, cell, pos);
                let action = if pressed {
                    // Presses outside the terminal belong to other widgets.
                    if !over_terminal(pos) || session.mouse.pressed.is_some() {
                        continue;
                    }
                    session.mouse.pressed = Some(button);
                    MouseAction::Press
                } else {
                    // Releases are reported wherever they happen, but only for our own press.
                    if session.mouse.pressed != Some(button) {
                        continue;
                    }
                    session.mouse.pressed = None;
                    MouseAction::Release
                };
                session.mouse.last_cell = Some((col, row));
                if let Some(bytes) = mouse::encode(mode, button, action, col, row, mouse_mods(modifiers)) {
                    session.send_bytes(bytes);
                }
            }
            Event::PointerMoved(pos) => {
                let at = viewport_cell(session, rect, cell, pos);
                if session.mouse.last_cell == Some(at) {
                    continue; // only cell changes are reported
                }
                let button = match session.mouse.pressed {
                    Some(b) => b,
                    None if over_terminal(pos) => MouseButton::None,
                    None => continue,
                };
                session.mouse.last_cell = Some(at);
                if let Some(bytes) = mouse::encode(mode, button, MouseAction::Motion, at.0, at.1, mouse_mods(modifiers)) {
                    session.send_bytes(bytes);
                }
            }
            _ => {}
        }
    }
}

/// Wheel events for the application: one report per wheel notch, like xterm. Uses the raw
/// events (smoothed deltas would turn one notch into 1 or 2 reports depending on rounding).
fn report_wheel(ui: &egui::Ui, session: &mut Session, rect: Rect, cell: CellSize) {
    let (events, hover) = ui.input(|i| (i.events.clone(), i.pointer.hover_pos()));
    let Some(pos) = hover else { return };
    let mode = *session.terminal.term().mode();
    for event in events {
        let Event::MouseWheel { unit, delta, modifiers, .. } = event else { continue };
        session.mouse.wheel_accum += match unit {
            egui::MouseWheelUnit::Line => delta.y,
            egui::MouseWheelUnit::Point => delta.y / cell.h, // precision touchpads
            egui::MouseWheelUnit::Page => delta.y * session.terminal.rows() as f32,
        };
        let notches = session.mouse.wheel_accum.trunc() as i32;
        if notches == 0 {
            continue;
        }
        session.mouse.wheel_accum -= notches as f32;
        let (col, row) = viewport_cell(session, rect, cell, pos);
        // Content moving down (positive delta) means scrolling up.
        let button = if notches > 0 { MouseButton::WheelUp } else { MouseButton::WheelDown };
        let one = mouse::encode(mode, button, MouseAction::Press, col, row, mouse_mods(modifiers)).unwrap_or_default();
        session.send_bytes(one.repeat(notches.unsigned_abs() as usize));
    }
}

/// Ctrl+wheel: one step per wheel notch (touchpads scroll in points; 50 points = one notch).
fn zoom_wheel_steps(ui: &egui::Ui) -> f32 {
    ui.input(|i| {
        i.events
            .iter()
            .map(|e| match e {
                Event::MouseWheel { unit: egui::MouseWheelUnit::Line, delta, .. } => delta.y,
                Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta, .. } => delta.y / 50.0,
                Event::MouseWheel { unit: egui::MouseWheelUnit::Page, delta, .. } => delta.y * 3.0,
                _ => 0.0,
            })
            .sum()
    })
}

fn handle_wheel(ui: &egui::Ui, session: &mut Session, rect: Rect, cell: CellSize, report: bool) {
    if report {
        report_wheel(ui, session, rect, cell);
        return;
    }
    let dy = ui.input(|i| i.smooth_scroll_delta().y);
    if dy == 0.0 {
        return;
    }
    session.scroll_accum += dy;
    let lines = (session.scroll_accum / cell.h).trunc() as i32;
    if lines == 0 {
        return;
    }
    session.scroll_accum -= lines as f32 * cell.h;

    let mode = *session.terminal.term().mode();
    if mode.contains(TermMode::ALT_SCREEN) {
        // Full-screen apps (less, vim, ...) have no scrollback: send arrow keys instead.
        if mode.contains(TermMode::ALTERNATE_SCROLL) {
            let keyboard = session.terminal.keyboard_mode();
            let key = if lines > 0 { egui::Key::ArrowUp } else { egui::Key::ArrowDown };
            let one = key_bytes(key, egui::Modifiers::NONE, keyboard).unwrap_or_default();
            session.send_bytes(one.repeat(lines.unsigned_abs() as usize));
        }
    } else {
        session.terminal.scroll_lines(lines);
    }
}

fn cursor_rect(session: &Session, origin: Pos2, cell: CellSize) -> Rect {
    let term = session.terminal.term();
    let point = term.grid().cursor.point;
    let row = point.line.0 + term.grid().display_offset() as i32;
    Rect::from_min_size(Pos2::new(origin.x + point.column.0 as f32 * cell.w, origin.y + row as f32 * cell.h), Vec2::new(cell.w, cell.h))
}

/// A horizontal run of narrow ASCII glyphs sharing one style, drawn as a single galley.
struct TextRun {
    row: i32,
    start_col: usize,
    next_col: usize,
    text: String,
    color: Color32,
    bold: bool,
}

struct BgRun {
    row: i32,
    start_col: usize,
    end_col: usize,
    color: Color32,
}

struct Frame<'a> {
    painter: &'a egui::Painter,
    origin: Pos2,
    cell: CellSize,
    regular: FontId,
    bold: FontId,
    backgrounds: Vec<Shape>,
    foregrounds: Vec<Shape>,
    run: Option<TextRun>,
    bg_run: Option<BgRun>,
}

impl Frame<'_> {
    fn pos(&self, row: i32, col: usize) -> Pos2 {
        Pos2::new(self.origin.x + col as f32 * self.cell.w, self.origin.y + row as f32 * self.cell.h)
    }

    fn font(&self, bold: bool) -> FontId {
        if bold { self.bold.clone() } else { self.regular.clone() }
    }

    fn background(&mut self, row: i32, col: usize, width: usize, color: Option<Color32>) {
        if let (Some(run), Some(color)) = (&mut self.bg_run, color)
            && run.row == row
            && run.end_col == col
            && run.color == color
        {
            run.end_col = col + width;
            return;
        }
        self.flush_background();
        if let Some(color) = color {
            self.bg_run = Some(BgRun { row, start_col: col, end_col: col + width, color });
        }
    }

    fn flush_background(&mut self) {
        if let Some(run) = self.bg_run.take() {
            let min = self.pos(run.row, run.start_col);
            let max = self.pos(run.row + 1, run.end_col);
            self.backgrounds.push(Shape::rect_filled(Rect::from_min_max(min, max), 0.0, run.color));
        }
    }

    fn text(&mut self, row: i32, col: usize, ch: char, color: Color32, bold: bool) {
        if let Some(run) = &mut self.run
            && run.row == row
            && run.next_col == col
            && (ch == ' ' || (run.color == color && run.bold == bold))
        {
            run.text.push(ch);
            run.next_col += 1;
            return;
        }
        self.flush_text();
        if ch != ' ' {
            self.run = Some(TextRun { row, start_col: col, next_col: col + 1, text: ch.into(), color, bold });
        }
    }

    fn flush_text(&mut self) {
        let Some(run) = self.run.take() else { return };
        let text = run.text.trim_end().to_owned();
        if text.is_empty() {
            return;
        }
        let cells = text.chars().count();
        let galley = self.painter.layout_no_wrap(text.clone(), self.font(run.bold), run.color);
        // One galley per run is cheap, but only stays on the grid when every glyph is exactly
        // one cell wide (not true of some fonts' bold faces); otherwise place each glyph.
        if (galley.size().x - cells as f32 * self.cell.w).abs() < 0.5 {
            self.foregrounds.push(Shape::galley(self.pos(run.row, run.start_col), galley, run.color));
            return;
        }
        for (i, ch) in text.chars().enumerate().filter(|(_, c)| *c != ' ') {
            let galley = self.painter.layout_no_wrap(ch.into(), self.font(run.bold), run.color);
            self.foregrounds.push(Shape::galley(self.pos(run.row, run.start_col + i), galley, run.color));
        }
    }

    /// Non-ASCII or wide glyphs are drawn one by one so fallback fonts with different advances
    /// cannot shift the rest of the line off the grid.
    fn glyph(&mut self, row: i32, col: usize, width: usize, text: String, color: Color32, bold: bool) {
        self.flush_text();
        let galley = self.painter.layout_no_wrap(text, self.font(bold), color);
        let slot = width as f32 * self.cell.w;
        let mut pos = self.pos(row, col);
        if width > 1 {
            pos.x += ((slot - galley.size().x) / 2.0).max(0.0);
        }
        self.foregrounds.push(Shape::galley(pos, galley, color));
    }

    fn decorations(&mut self, row: i32, col: usize, width: usize, flags: Flags, color: Color32) {
        let left = self.pos(row, col);
        let right_x = left.x + width as f32 * self.cell.w;
        let stroke = Stroke::new(1.0, color);
        if flags.intersects(Flags::ALL_UNDERLINES) {
            let y = left.y + self.cell.h - 1.5;
            self.foregrounds.push(Shape::line_segment([Pos2::new(left.x, y), Pos2::new(right_x, y)], stroke));
        }
        if flags.contains(Flags::STRIKEOUT) {
            let y = left.y + self.cell.h / 2.0;
            self.foregrounds.push(Shape::line_segment([Pos2::new(left.x, y), Pos2::new(right_x, y)], stroke));
        }
    }
}

fn cell_text(cell: &Cell) -> String {
    let mut s = String::from(cell.c);
    if let Some(zw) = cell.zerowidth() {
        s.extend(zw);
    }
    s
}

/// What a fresh local tab shows over its terminal: recent sites and ways to connect, and how
/// to use the prompt instead. Gone as soon as something is typed.
fn start_screen(ui: &mut egui::Ui, rect: Rect, style: &ViewStyle) -> Option<crate::menu::Command> {
    // Inside the pane, whatever its size (#145): too small for the card, the prompt's own
    // hint says what to type.
    if rect.width() < 240.0 || rect.height() < 200.0 {
        return None;
    }
    let width = 440.0_f32.min(rect.width() - 24.0);
    // Centred on the card's height of the last frame (about 260 points the first time).
    let height_id = egui::Id::unique("start-card-height");
    let height: f32 = ui.data(|d| d.get_temp(height_id)).unwrap_or(260.0);
    let top = (rect.center().y - rect.height() * 0.1 - height / 2.0)
        .clamp(rect.top() + 12.0, (rect.bottom() - height - 12.0).max(rect.top() + 12.0));
    let card = Rect::from_min_max(egui::pos2(rect.center().x - width / 2.0, top), egui::pos2(rect.center().x + width / 2.0, rect.bottom()));
    // A low pane: the card ends above the pane's bottom and its content scrolls, instead of
    // its lower part (the import buttons, the hint) being cut off.
    let frame = egui::Frame::popup(ui.style()).inner_margin(CARD_MARGIN);
    let max_content = rect.bottom() - 12.0 - top - frame.total_margin().sum().y;
    let mut command = None;
    let shown = ui.scope_builder(egui::UiBuilder::new().max_rect(card), |ui| {
        ui.set_clip_rect(rect.intersect(ui.clip_rect()));
        frame
            .show(ui, |ui| {
                ui.set_width(width - 2.0 * CARD_MARGIN);
                // A solid bar, there whenever the content is taller than the card: the usual
                // thin one only shows under the pointer, hiding that there is more below.
                ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
                egui::ScrollArea::vertical()
                    .id_salt("start-card")
                    .max_height(max_content)
                    .auto_shrink([false, true])
                    .show(ui, |ui| start_card(ui, style, &mut command));
            })
            .response
            .rect
            .height()
    });
    ui.data_mut(|d| d.insert_temp(height_id, shown.inner));
    command
}

/// Room between the start card's edge and its content.
const CARD_MARGIN: f32 = 16.0;

/// What the start card holds; `command` is set by what is clicked.
fn start_card(ui: &mut egui::Ui, style: &ViewStyle, command: &mut Option<crate::menu::Command>) {
    use crate::menu::Command;
    ui.heading("playterm");
    ui.weak(t!("view.choose_where_to_connect"));
    ui.add_space(8.0);
    if !style.recent.is_empty() {
        ui.strong(t!("view.recent"));
        for site in &style.recent {
            ui.horizontal(|ui| {
                // A long name ends in "…" inside the card instead of pushing its
                // right edge out of the pane; the tooltip has all of it.
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                crate::site_tree::badge(ui, site.protocol);
                let tip = format!("{} — {}", site.name, t!("common.connect"));
                if ui.link(&site.name).on_hover_text(tip).clicked() {
                    *command = Some(Command::ConnectSite(site.id.clone()));
                }
            });
        }
        ui.add_space(8.0);
    }
    ui.horizontal_wrapped(|ui| {
        if ui.add(crate::icon::primary(ui, crate::icon::QUICK_CONNECT, t!("common.quick_connect"))).clicked() {
            *command = Some(Command::QuickConnect);
        }
        if ui.add(crate::icon::button(crate::icon::NEW_SITE, t!("common.new_site"))).clicked() {
            *command = Some(Command::NewSite);
        }
        if ui.add(crate::icon::button(crate::icon::IMPORT, t!("common.import_putty"))).clicked() {
            *command = Some(Command::ImportPutty);
        }
        if ui.add(crate::icon::button(crate::icon::IMPORT, t!("common.import_xshell"))).clicked() {
            *command = Some(Command::ImportXshell);
        }
        if ui.add(crate::icon::button(crate::icon::IMPORT, t!("common.import_securecrt"))).clicked() {
            *command = Some(Command::ImportSecureCrt);
        }
        if ui.add(crate::icon::button(crate::icon::IMPORT, t!("common.import_exported_sites"))).clicked() {
            *command = Some(Command::ImportSites);
        }
    });
    ui.add_space(8.0);
    ui.weak(t!("view.to_use_commands_just_type_ssh_telnet_open"));
}

/// Height of the connection line above a remote terminal.
const LINE_HEIGHT: f32 = 22.0;

/// What the connection line's buttons ask for.
enum LineAction {
    EditSite(String),
    Reconnect,
}

/// `a` moved towards `b` by `t` (0 to 1), channel by channel.
fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}

/// The connection line's background: the panel tinted with the site's color, light on a light
/// look and dark on a dark one, so its text stays readable on both (#158).
pub(crate) fn line_fill(visuals: &egui::Visuals, color: Option<Color32>) -> Color32 {
    match color {
        Some(c) if visuals.dark_mode => mix(visuals.panel_fill, c, 0.30),
        Some(c) => mix(visuals.panel_fill, c, 0.16),
        None => visuals.panel_fill,
    }
}

/// The connection line: label, protocol, address and state, in the site's color, ending in "…"
/// when the pane is narrow (#149). Buttons at its right end reconnect a closed tab (#120) and
/// open a saved site's settings (#137); the rest of the line does nothing on a click, and its
/// context menu copies the address.
fn connection_line(ui: &mut egui::Ui, session: &Session, strip: Rect, text: &str) -> Option<LineAction> {
    let visuals = ui.visuals().clone();
    let color = session.tab_color.map(crate::menu::color32);
    let painter = ui.painter_at(strip);
    painter.rect_filled(strip, 0.0, line_fill(&visuals, color));
    if let Some(c) = color {
        painter.rect_filled(Rect::from_min_size(strip.min, Vec2::new(3.0, strip.height())), 0.0, c);
    }
    painter.hline(strip.x_range(), strip.bottom() - 0.5, egui::Stroke::new(1.0, visuals.widgets.noninteractive.bg_stroke.color));

    let id = egui::Id::unique(("connection-line", session.id));
    let response = ui.interact(strip, id, Sense::click());
    let site = session.site().map(str::to_owned);
    let mut action = None;
    // The buttons, from the right end.
    let mut right = strip.right() - 4.0;
    if let Some(id) = &site {
        let button = egui::Button::new(crate::icon::MANAGE.rich_text()).frame(false);
        if line_button(ui, &mut right, strip, button, t!("view.site_settings")) {
            action = Some(LineAction::EditSite(id.clone()));
        }
    }
    if session.state == SessionState::Closed && session.has_target() {
        let button = crate::icon::button(crate::icon::RECONNECT, t!("common.reconnect"));
        if line_button(ui, &mut right, strip, button, t!("view.connect_to_the_same_place_again")) {
            action = Some(LineAction::Reconnect);
        }
    }

    let font = egui::TextStyle::Small.resolve(ui.style());
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, visuals.strong_text_color());
    job.wrap = egui::text::TextWrapping::truncate_at_width((right - strip.left() - 14.0).max(0.0));
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    let truncated = galley.elided;
    painter.galley(egui::pos2(strip.left() + 10.0, strip.center().y - galley.size().y / 2.0), galley, visuals.strong_text_color());

    let response = if truncated { response.on_hover_text(text) } else { response };
    response.context_menu(|ui| {
        if let Some(address) = session.address()
            && ui.button(tr!("view.copy_the_address", arg0 = address)).clicked()
        {
            ui.ctx().copy_text(address);
            ui.close();
        }
    });
    action
}

/// A small button at the right end of the connection line, left of `right`, which moves past
/// it. Returns whether it was clicked.
fn line_button(ui: &mut egui::Ui, right: &mut f32, strip: Rect, button: egui::Button<'_>, tip: &str) -> bool {
    let slot = Rect::from_min_max(egui::pos2(strip.left(), strip.top() + 1.0), egui::pos2(*right, strip.bottom() - 1.0));
    let response = ui.scope_builder(egui::UiBuilder::new().max_rect(slot).layout(egui::Layout::right_to_left(egui::Align::Center)), |ui| {
        ui.add(button.small())
    });
    let response = response.inner;
    *right = response.rect.left() - 4.0;
    response.on_hover_text(tip).clicked()
}

/// Space between the edge of the terminal area and its text.
const PADDING: f32 = 6.0;

/// Where the text grid of a terminal area goes: inside it by [`PADDING`] (nothing left out
/// when the area is too small for that).
fn text_rect(area: Rect) -> Rect {
    let inner = area.shrink(PADDING);
    if inner.is_positive() { inner } else { area }
}

/// Draws the terminal: `area` in the background color, the text grid in `rect` within it.
#[allow(clippy::too_many_arguments)]
fn paint(
    ui: &egui::Ui,
    session: &Session,
    area: Rect,
    rect: Rect,
    cell: CellSize,
    focused: bool,
    cursor_lit: bool,
    style: &ViewStyle,
    matches: &[SearchMatch],
    link: Option<&Link>,
) {
    let painter = ui.painter_at(area);
    let pixels_per_point = ui.ctx().pixels_per_point();
    let term = session.terminal.term();
    let palette = session.terminal.palette();
    let content = term.renderable_content();
    let colors = content.colors;
    let default_bg = palette.background(colors);
    let cursor_color = c32(palette.cursor(colors));
    painter.rect_filled(area, 0.0, c32(default_bg));

    let offset = content.display_offset as i32;
    let selection = content.selection;
    let cursor = content.cursor;
    let cursor_row = cursor.point.line.0 + offset;
    let cursor_col = cursor.point.column.0;
    let cursor_visible = cursor_lit && cursor.shape != CursorShape::Hidden && content.mode.contains(TermMode::SHOW_CURSOR);
    let look = match session.terminal.requested_cursor() {
        Some(CursorShape::Underline) => CursorLook::Underline,
        Some(CursorShape::Beam) => CursorLook::Bar,
        Some(_) => CursorLook::Block,
        None => style.cursor_look,
    };
    let block_cursor = focused && cursor_visible && look == CursorLook::Block && session.preedit.is_empty();
    // A block at the end of the selection is left out of it.
    let selection_cursor = if look == CursorLook::Block { CursorShape::Block } else { CursorShape::Beam };

    let mut frame = Frame {
        painter: &painter,
        origin: rect.min,
        cell,
        regular: FontId::monospace(style.font_size),
        bold: FontId::new(style.font_size, bold_family()),
        backgrounds: Vec::new(),
        foregrounds: Vec::new(),
        run: None,
        bg_run: None,
    };

    for indexed in content.display_iter {
        let row = indexed.point.line.0 + offset;
        let col = indexed.point.column.0;
        let cell = indexed.cell;
        let cell_rect = Rect::from_min_size(frame.pos(row, col), Vec2::new(frame.cell.w, frame.cell.h));
        if cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
            continue;
        }
        let width = if cell.flags.contains(Flags::WIDE_CHAR) { 2 } else { 1 };

        let (fg, bg) = palette.cell_colors(cell, colors);
        let selected = selection.is_some_and(|s| s.contains_cell(&indexed, cursor.point, selection_cursor));
        let (fg, bg) = if block_cursor && row == cursor_row && col == cursor_col {
            (cursor::text_color(cursor_color, c32(bg)), Some(cursor_color))
        } else if selected {
            (c32(fg), Some(style.selection))
        } else if matches.iter().any(|m| m.contains(&indexed.point)) {
            (search_bar::MATCH_FG, Some(search_bar::MATCH_BG))
        } else {
            (c32(fg), (bg != default_bg).then(|| c32(bg)))
        };
        frame.background(row, col, width, bg);

        let bold = cell.flags.contains(Flags::BOLD);
        let ch = cell.c;
        if cell.flags.contains(Flags::HIDDEN) || ch == '\0' || cell.flags.contains(Flags::LEADING_WIDE_CHAR_SPACER) {
            frame.text(row, col, ' ', fg, bold);
        } else if ch.is_ascii() && width == 1 && cell.zerowidth().is_none() {
            frame.text(row, col, ch, fg, bold);
        } else if !boxdraw::draw(ch, cell_rect, fg, pixels_per_point, &mut frame.foregrounds) {
            frame.glyph(row, col, width, cell_text(cell), fg, bold);
        }

        // The link under the pointer is underlined, as in a browser.
        let flags = if link.is_some_and(|l| l.contains(indexed.point)) { cell.flags | Flags::UNDERLINE } else { cell.flags };
        if flags.intersects(Flags::ALL_UNDERLINES | Flags::STRIKEOUT) {
            frame.decorations(row, col, width, flags, fg);
        }
    }
    frame.flush_text();
    frame.flush_background();

    painter.extend(frame.backgrounds);
    painter.extend(frame.foregrounds);

    // Both cells of a wide character.
    let wide = term.grid()[cursor.point].flags.contains(Flags::WIDE_CHAR);
    let cursor_cell = Rect::from_min_size(
        Pos2::new(rect.min.x + cursor_col as f32 * cell.w, rect.min.y + cursor_row as f32 * cell.h),
        Vec2::new(if wide { 2.0 * cell.w } else { cell.w }, cell.h),
    );

    if focused && !session.preedit.is_empty() {
        // Show the IME composition (e.g. a Hangul syllable being assembled) at the cursor.
        let text = cursor::text_color(cursor_color, c32(default_bg));
        let galley = painter.layout_no_wrap(session.preedit.clone(), FontId::monospace(style.font_size), text);
        let preedit_rect = Rect::from_min_size(cursor_cell.min, Vec2::new(galley.size().x.max(cell.w), cell.h));
        painter.rect_filled(preedit_rect, 0.0, cursor_color);
        painter.galley(cursor_cell.min, galley, text);
    } else if cursor_visible && !block_cursor {
        // A block is hollow in a view without the focus.
        let look = if look == CursorLook::Block { CursorLook::Box } else { look };
        cursor::draw(&painter, look, cursor_cell, cursor_color);
    }
}

#[cfg(test)]
mod padding_tests {
    use super::*;

    #[test]
    fn text_sits_inside_a_margin() {
        let area = Rect::from_min_size(Pos2::new(220.0, 110.0), Vec2::new(600.0, 400.0));
        let text = text_rect(area);
        assert_eq!(text.min, area.min + Vec2::splat(PADDING));
        assert_eq!(text.max, area.max - Vec2::splat(PADDING));
        // Too small for a margin: the area itself.
        let tiny = Rect::from_min_size(Pos2::ZERO, Vec2::new(8.0, 8.0));
        assert_eq!(text_rect(tiny), tiny);
    }
}

#[cfg(test)]
mod start_screen_tests {
    use super::*;

    /// A narrow pane and a long site name: the card and everything in it stays inside the pane,
    /// the name ending in "…".
    #[test]
    fn a_long_name_stays_inside_the_card() {
        let ctx = egui::Context::default();
        let long = "db-primary-very-long-hostname-for-testing.internal.example.com";
        let style = ViewStyle {
            font_size: 14.0,
            selection: Color32::BLUE,
            clipboard: ClipboardKeys::default(),
            recent: vec![RecentSite { id: "a".into(), name: long.into(), protocol: playterm_net::Protocol::Ssh }],
            alt_is_meta: false,
            clickable_links: true,
            cursor_blink: true,
            cursor_look: CursorLook::Block,
        };
        let pane = Rect::from_min_size(Pos2::new(100.0, 50.0), Vec2::new(300.0, 400.0));
        let mut texts = Vec::new();
        for _ in 0..2 {
            let mut out = ctx.run_ui(Default::default(), |ui| {
                start_screen(ui, pane, &style);
            });
            out.textures_delta.clear();
            texts = out
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    Shape::Text(t) => Some((t.galley.text().to_owned(), t.galley.elided, Rect::from_min_size(t.pos, t.galley.size()))),
                    _ => None,
                })
                .collect();
        }
        let (_, elided, rect) = texts.iter().find(|(t, ..)| t == long).expect("the site is listed");
        assert!(*elided, "the name is shortened");
        assert!(pane.contains_rect(*rect), "{rect:?} outside {pane:?}");
    }

    /// A low pane: the card ends inside it, its content scrolling, so nothing is cut off at
    /// the bottom.
    #[test]
    fn a_low_pane_keeps_the_whole_card() {
        let ctx = egui::Context::default();
        let recent =
            (0..4).map(|k| RecentSite { id: k.to_string(), name: format!("site-{k}"), protocol: playterm_net::Protocol::Ssh }).collect();
        let style = ViewStyle {
            font_size: 14.0,
            selection: Color32::BLUE,
            clipboard: ClipboardKeys::default(),
            recent,
            alt_is_meta: false,
            clickable_links: true,
            cursor_blink: true,
            cursor_look: CursorLook::Block,
        };
        let pane = Rect::from_min_size(Pos2::new(100.0, 50.0), Vec2::new(300.0, 220.0));
        for _ in 0..3 {
            let mut out = ctx.run_ui(Default::default(), |ui| {
                start_screen(ui, pane, &style);
            });
            out.textures_delta.clear();
        }
        let height: f32 = ctx.data(|d| d.get_temp(egui::Id::unique("start-card-height"))).expect("the card is shown");
        assert!(height <= pane.height() - 24.0 + 0.5, "card {height} in a pane {}", pane.height());
    }

    /// The narrow, tall, visible rectangles (scroll bars) the card draws in a pane `height` points high,
    /// the pointer elsewhere.
    fn scroll_bars(height: f32) -> usize {
        let ctx = egui::Context::default();
        let recent =
            (0..4).map(|k| RecentSite { id: k.to_string(), name: format!("site-{k}"), protocol: playterm_net::Protocol::Ssh }).collect();
        let style = ViewStyle {
            font_size: 14.0,
            selection: Color32::BLUE,
            clipboard: ClipboardKeys::default(),
            recent,
            alt_is_meta: false,
            clickable_links: true,
            cursor_blink: true,
            cursor_look: CursorLook::Block,
        };
        let pane = Rect::from_min_size(Pos2::new(100.0, 50.0), Vec2::new(300.0, height));
        let mut n = 0;
        for _ in 0..3 {
            let mut out = ctx.run_ui(Default::default(), |ui| {
                start_screen(ui, pane, &style);
            });
            out.textures_delta.clear();
            n = out
                .shapes
                .iter()
                .filter(|s| matches!(&s.shape, Shape::Rect(r) if r.rect.width() < 12.0 && r.rect.height() > 20.0 && r.fill.a() > 0))
                .count();
        }
        n
    }

    /// There is more below: a low card shows its scroll bar without the pointer on it.
    #[test]
    fn a_low_card_shows_its_scroll_bar() {
        assert_eq!(scroll_bars(600.0), 0, "everything fits a tall card");
        assert!(scroll_bars(220.0) > 0, "a scroll bar in the low card");
    }
}

#[cfg(test)]
mod link_tests {
    use super::*;

    struct Clicked {
        opened: Vec<String>,
        selected: bool,
        cursor: egui::CursorIcon,
    }

    /// Points at the URL on the first row with `modifiers` held, then presses the primary button.
    fn click_url(links: bool, modifiers: egui::Modifiers) -> Clicked {
        let ctx = egui::Context::default();
        let setup = crate::session::TermSetup { palette: playterm_term::Palette::default(), scrollback: 100 };
        let mut session = Session::local(1, 80, 24, &setup);
        session.start_screen = false;
        let style = ViewStyle {
            font_size: 14.0,
            selection: Color32::BLUE,
            clipboard: ClipboardKeys::default(),
            recent: Vec::new(),
            alt_is_meta: false,
            clickable_links: links,
            cursor_blink: true,
            cursor_look: CursorLook::Block,
        };
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 400.0));
        let frame = |events: Vec<Event>, session: &mut Session| {
            let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| {
                show(ui, session, true, &style);
            });
            out.textures_delta.clear();
            out.platform_output
        };
        frame(vec![Event::ModifiersChanged(modifiers)], &mut session);
        session.terminal.feed(b"\x1b[2J\x1b[Hsee https://example.com/x now");
        let cell = cell_size(&ctx, style.font_size);
        // Column 6 of the first row, in the grid that sits inside the padding.
        let pos = Pos2::new(PADDING + 6.5 * cell.w, PADDING + 0.5 * cell.h);
        frame(vec![Event::PointerMoved(pos)], &mut session);
        let hover = frame(Vec::new(), &mut session);
        let press = frame(vec![Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: true, modifiers }], &mut session);
        frame(vec![Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: false, modifiers }], &mut session);
        let opened = press
            .commands
            .iter()
            .filter_map(|c| match c {
                egui::OutputCommand::OpenUrl(open) => Some(open.url.clone()),
                _ => None,
            })
            .collect();
        Clicked { opened, selected: session.click.last.is_some(), cursor: hover.cursor_icon }
    }

    #[test]
    fn command_click_opens_the_link() {
        let c = click_url(true, egui::Modifiers::COMMAND);
        assert_eq!(c.opened, ["https://example.com/x"]);
        assert_eq!(c.cursor, egui::CursorIcon::PointingHand);
        assert!(!c.selected, "the click went to the link, not to a selection");
    }

    #[test]
    fn a_plain_click_still_selects() {
        let c = click_url(true, egui::Modifiers::NONE);
        assert!(c.opened.is_empty());
        assert_eq!(c.cursor, egui::CursorIcon::Text);
        assert!(c.selected);
    }

    #[test]
    fn links_can_be_turned_off() {
        let c = click_url(false, egui::Modifiers::COMMAND);
        assert!(c.opened.is_empty());
        assert_ne!(c.cursor, egui::CursorIcon::PointingHand);
        assert!(c.selected);
    }
}

#[cfg(test)]
mod blink_tests {
    use super::*;

    /// When the view gets the focus, in egui time.
    const START: f64 = 10.0;

    struct Tab {
        ctx: egui::Context,
        session: Session,
        style: ViewStyle,
        window_focused: bool,
        /// The shapes of the last frame.
        drawn: Vec<Shape>,
    }

    #[derive(Debug, PartialEq)]
    struct Drawn {
        /// The cursor is on screen.
        lit: bool,
        /// Milliseconds until the view wants to be drawn again (`None`: not by itself).
        next: Option<u128>,
    }

    impl Tab {
        /// A focused tab at `START`, its screen cleared and `output` shown.
        fn new(blink: bool, output: &[u8]) -> Self {
            let setup = crate::session::TermSetup { palette: playterm_term::Palette::default(), scrollback: 100 };
            let mut session = Session::local(1, 80, 24, &setup);
            session.start_screen = false;
            let style = ViewStyle {
                font_size: 14.0,
                selection: Color32::BLUE,
                clipboard: ClipboardKeys::default(),
                recent: Vec::new(),
                alt_is_meta: false,
                clickable_links: true,
                cursor_blink: blink,
                cursor_look: CursorLook::Block,
            };
            let mut tab = Self { ctx: egui::Context::default(), session, style, window_focused: true, drawn: Vec::new() };
            tab.frame(0.0, Vec::new());
            tab.session.terminal.feed(b"\x1b[2J\x1b[H");
            tab.session.terminal.feed(output);
            for _ in 0..3 {
                tab.frame(0.0, Vec::new());
            }
            tab
        }

        fn shapes(&mut self, after: f64) -> Vec<Shape> {
            self.frame(after, Vec::new());
            std::mem::take(&mut self.drawn)
        }

        /// Draws the tab `after` seconds from `START`.
        fn frame(&mut self, after: f64, events: Vec<Event>) -> Drawn {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 400.0))),
                time: Some(START + after),
                focused: self.window_focused,
                events,
                ..Default::default()
            };
            let mut out = self.ctx.run_ui(input, |ui| {
                show(ui, &mut self.session, true, &self.style);
            });
            out.textures_delta.clear();
            self.drawn = out.shapes.iter().map(|s| s.shape.clone()).collect();
            let color = c32(self.session.terminal.palette().cursor(self.session.terminal.term().colors()));
            // Filled, or the outline of a view without the focus.
            let lit = out.shapes.iter().any(|s| matches!(&s.shape, Shape::Rect(r) if r.fill == color || r.stroke.color == color));
            let delay = out.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
            Drawn { lit, next: (delay != Duration::MAX).then(|| (delay.as_secs_f64() * 1000.0).round() as u128) }
        }
    }

    /// What is drawn in the cursor's color with `look` set and `output` shown: its kind, and where
    /// in the cursor's cell (left, top, right, bottom; 1.0 is one cell).
    fn cursor(look: CursorLook, output: &str, focused: bool) -> Vec<(&'static str, [f32; 4])> {
        let mut tab = Tab::new(false, output.as_bytes());
        tab.style.cursor_look = look;
        tab.window_focused = focused;
        tab.frame(0.1, Vec::new());
        let shapes = tab.shapes(0.2);
        let cell = cell_size(&tab.ctx, tab.style.font_size);
        let at = tab.session.terminal.term().renderable_content().cursor.point;
        let origin = Vec2::new(PADDING + at.column.0 as f32 * cell.w, PADDING + at.line.0 as f32 * cell.h);
        let part = |r: Rect| {
            let r = r.translate(-origin);
            [r.left() / cell.w, r.top() / cell.h, r.right() / cell.w, r.bottom() / cell.h].map(|v| (v * 10.0).round() / 10.0)
        };
        let color = c32(tab.session.terminal.palette().cursor(tab.session.terminal.term().colors()));
        shapes
            .iter()
            .filter_map(|s| match s {
                Shape::Rect(r) if r.fill == color => Some(("fill", part(r.rect))),
                Shape::Rect(r) if r.stroke.color == color => Some(("outline", part(r.rect))),
                Shape::LineSegment { points, stroke } if stroke.color == color => {
                    Some(("line", part(Rect::from_two_pos(points[0], points[1]))))
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_cursor_has_the_shape_of_the_setting() {
        let kinds = |look| cursor(look, "ab\x1b[D", true);
        assert_eq!(kinds(CursorLook::Block), [("fill", [0.0, 0.0, 1.0, 1.0])]);
        assert!(matches!(kinds(CursorLook::Box)[..], [("outline", [l, t, r, b])] if l < 0.2 && t < 0.2 && r > 0.8 && b > 0.8));
        assert!(matches!(kinds(CursorLook::Underline)[..], [("fill", [0.0, t, 1.0, 1.0])] if t > 0.8));
        assert!(matches!(kinds(CursorLook::Dash)[..], [("fill", [0.0, t, 1.0, b])] if t >= 0.4 && b <= 0.6));
        assert!(matches!(kinds(CursorLook::Bar)[..], [("fill", [0.0, 0.0, r, 1.0])] if r < 0.4));
        assert!(matches!(kinds(CursorLook::Cross)[..], [("line", _), ("line", _)]));
    }

    #[test]
    fn a_program_that_asks_for_a_shape_gets_it() {
        for (request, look) in [(2, CursorLook::Block), (4, CursorLook::Underline), (6, CursorLook::Bar)] {
            let asked = cursor(CursorLook::Cross, &format!("\x1b[{request} q"), true);
            assert_eq!(asked, cursor(look, "", true), "CSI {request} SP q");
        }
        assert_eq!(cursor(CursorLook::Cross, "\x1b[6 q\x1b[0 q", true), cursor(CursorLook::Cross, "", true));
    }

    #[test]
    fn only_a_block_changes_without_the_focus() {
        assert_eq!(cursor(CursorLook::Block, "", false), cursor(CursorLook::Box, "", true));
        for look in [CursorLook::Box, CursorLook::Underline, CursorLook::Dash, CursorLook::Bar, CursorLook::Cross] {
            assert_eq!(cursor(look, "", false), cursor(look, "", true), "{look:?}");
        }
    }

    #[test]
    fn the_cursor_is_as_wide_as_a_hangul_syllable() {
        for look in [CursorLook::Block, CursorLook::Box, CursorLook::Underline, CursorLook::Dash, CursorLook::Cross] {
            let drawn = cursor(look, "한\x1b[2D", true);
            assert!(!drawn.is_empty() && drawn.iter().all(|(_, [_, _, right, _])| *right > 1.7), "{look:?}: {drawn:?}");
        }
    }

    const STEADY: Drawn = Drawn { lit: true, next: None };

    #[test]
    fn the_cursor_goes_dark_and_comes_back() {
        for shape in ["", "\x1b[3 q", "\x1b[5 q"] {
            let mut tab = Tab::new(true, shape.as_bytes());
            assert_eq!(tab.frame(0.1, Vec::new()), Drawn { lit: true, next: Some(430) }, "{shape:?}");
            assert_eq!(tab.frame(0.6, Vec::new()), Drawn { lit: false, next: Some(460) }, "{shape:?}");
            assert_eq!(tab.frame(1.1, Vec::new()), Drawn { lit: true, next: Some(490) }, "{shape:?}");
        }
    }

    #[test]
    fn typing_keeps_the_cursor_lit() {
        let mut tab = Tab::new(true, b"");
        assert!(tab.frame(0.6, vec![Event::Text("a".into())]).lit);
        assert!(tab.frame(1.1, Vec::new()).lit, "a full half-period from the key press");
        assert!(!tab.frame(1.2, Vec::new()).lit);
    }

    #[test]
    fn the_setting_turns_blinking_off() {
        // Also when the program asks for a blinking cursor.
        for output in ["", "\x1b[1 q"] {
            assert_eq!(Tab::new(false, output.as_bytes()).frame(0.6, Vec::new()), STEADY, "{output:?}");
        }
    }

    #[test]
    fn a_program_can_ask_for_a_steady_cursor() {
        assert_eq!(Tab::new(true, b"\x1b[2 q").frame(0.6, Vec::new()), STEADY);
    }

    #[test]
    fn a_hidden_cursor_does_not_wake_the_view() {
        assert_eq!(Tab::new(true, b"\x1b[?25l").frame(0.6, Vec::new()), Drawn { lit: false, next: None });
    }

    #[test]
    fn the_history_is_read_without_blinking() {
        let mut tab = Tab::new(true, "line\r\n".repeat(60).as_bytes());
        tab.session.terminal.scroll_lines(5);
        assert_eq!(tab.frame(0.6, Vec::new()).next, None);
    }

    #[test]
    fn the_cursor_is_steady_while_another_window_has_the_focus() {
        let mut tab = Tab::new(true, b"");
        tab.window_focused = false;
        tab.frame(0.6, Vec::new());
        assert_eq!(tab.frame(0.7, Vec::new()), STEADY);
        // Back again: lit first.
        tab.window_focused = true;
        assert_eq!(tab.frame(5.9, Vec::new()), Drawn { lit: true, next: Some(530) });
    }

    #[test]
    fn composing_does_not_blink_and_ends_lit() {
        let preedit = |text: &str| vec![Event::Ime(ImeEvent::Preedit { text: text.into(), active_range_chars: None })];
        let mut tab = Tab::new(true, b"");
        tab.frame(0.1, preedit("하"));
        tab.frame(0.2, Vec::new()); // egui draws once more after an event
        assert_eq!(tab.frame(0.6, Vec::new()).next, None);
        // The composition is cancelled: nothing was typed.
        assert!(tab.frame(5.9, preedit("")).lit);
        assert!(tab.frame(6.4, Vec::new()).lit);
        assert!(!tab.frame(6.5, Vec::new()).lit);
    }
}
