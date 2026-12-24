//! Application preferences (`settings.toml`): terminal font, size, colors and scrollback.

use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::fsutil::write_atomic;

pub use playterm_i18n::Language;

/// Light or dark windows, menus and dialogs (the terminal has its own color theme).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UiTheme {
    Dark,
    Light,
    /// Follow the light/dark mode of the system (Windows app mode, macOS appearance), also
    /// when it changes while playterm runs. The default.
    #[default]
    System,
}

impl UiTheme {
    pub const ALL: [UiTheme; 3] = [UiTheme::System, UiTheme::Dark, UiTheme::Light];
}

/// What the terminal cursor looks like while the program has not asked for a shape.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CursorLook {
    #[default]
    Block,
    /// The outline of a block.
    Box,
    Underline,
    /// A line through the middle of the cell, like `-`.
    Dash,
    /// A vertical line at the left of the cell.
    Bar,
    /// An X over the cell.
    Cross,
}

impl CursorLook {
    pub const ALL: [CursorLook; 6] =
        [CursorLook::Block, CursorLook::Box, CursorLook::Underline, CursorLook::Dash, CursorLook::Bar, CursorLook::Cross];
}

/// The color of the terminal cursor: `"theme"` or `"#rrggbb"` in the file. Anything else is read
/// as the theme's, so a slip in this one value does not put all settings back to their defaults.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum CursorColor {
    /// The cursor color of the terminal's color theme.
    #[default]
    Theme,
    Custom([u8; 3]),
}

impl From<String> for CursorColor {
    fn from(text: String) -> Self {
        let hex = text.strip_prefix('#').filter(|h| h.len() == 6 && h.bytes().all(|b| b.is_ascii_hexdigit()));
        match hex.and_then(|h| u32::from_str_radix(h, 16).ok()) {
            Some(rgb) => {
                let [_, r, g, b] = rgb.to_be_bytes();
                CursorColor::Custom([r, g, b])
            }
            None => CursorColor::Theme,
        }
    }
}

impl From<CursorColor> for String {
    fn from(color: CursorColor) -> Self {
        match color {
            CursorColor::Theme => "theme".into(),
            CursorColor::Custom([r, g, b]) => format!("#{r:02x}{g:02x}{b:02x}"),
        }
    }
}

/// How the site manager lists the sites.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SiteView {
    /// Folders and the sites in them.
    #[default]
    Tree,
    /// One row per site with its connection details.
    Grid,
}

/// Keeping Windows awake while sessions are connected.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PreventSleep {
    Off,
    /// The PC does not go to sleep on its own while a session is connected.
    #[default]
    System,
    /// ...and the screen stays on too.
    Display,
}

impl PreventSleep {
    pub const ALL: [PreventSleep; 3] = [PreventSleep::Off, PreventSleep::System, PreventSleep::Display];
}

/// App shortcuts that take keys programs in the terminal also use; off, those keys go to the
/// terminal.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShortcutKeys {
    /// Alt+← / Alt+→ switch tabs (shells and editors move by words with them otherwise).
    pub alt_arrows_switch_tabs: bool,
    /// Ctrl+= / Ctrl+- / Ctrl+0 change the font size.
    pub ctrl_zoom: bool,
}

impl Default for ShortcutKeys {
    fn default() -> Self {
        Self { alt_arrows_switch_tabs: false, ctrl_zoom: true }
    }
}

/// Which keys and mouse buttons copy and paste in the terminal. A key that is off goes to the
/// remote side as a key (Ctrl+V as ^V, Shift+Insert as Insert, ...).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClipboardKeys {
    /// Selecting text with the mouse copies it right away (PuTTY style).
    pub copy_on_select: bool,
    /// Ctrl+C copies when there is a selection (^C otherwise).
    pub ctrl_c: bool,
    pub ctrl_shift_c: bool,
    pub ctrl_insert: bool,
    pub ctrl_v: bool,
    pub ctrl_shift_v: bool,
    pub shift_insert: bool,
    /// The right button pastes (Ctrl+right click opens the menu).
    pub right_click_paste: bool,
    pub middle_click_paste: bool,
    /// Programs on the remote side may put text on the clipboard (OSC 52, e.g. tmux or vim
    /// yanks). Only the current tab, with a notice each time; never read.
    pub remote_copy: bool,
    /// Ask before pasting several lines where each line would run as a command (no bracketed
    /// paste).
    pub confirm_multiline_paste: bool,
}

impl Default for ClipboardKeys {
    fn default() -> Self {
        Self {
            copy_on_select: false,
            ctrl_c: true,
            ctrl_shift_c: true,
            ctrl_insert: true,
            // Off: vim's block selection and the shell's ^V need it (#152); Ctrl+Shift+V and
            // Shift+Insert paste.
            ctrl_v: false,
            ctrl_shift_v: true,
            shift_insert: true,
            right_click_paste: false,
            middle_click_paste: false,
            remote_copy: true,
            confirm_multiline_paste: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    /// A font name from the built-in list (e.g. `Consolas`, `D2Coding`) or a font file path.
    pub font: String,
    /// Terminal font size in points.
    pub font_size: f32,
    /// Color scheme name (see `playterm_term::THEMES`).
    pub theme: String,
    /// Lines of history kept per tab.
    pub scrollback: usize,
    /// Show the toolbar under the menu bar.
    pub toolbar: bool,
    /// Show the status bar under the terminal.
    pub status_bar: bool,
    /// Show the command input bar under the terminal.
    pub compose_bar: bool,
    pub language: Language,
    pub ui_theme: UiTheme,
    pub prevent_sleep: PreventSleep,
    /// Keep the screen saver from starting while playterm runs (Tools menu).
    pub prevent_screensaver: bool,
    /// Seconds to wait for a server while connecting before giving up (prompts not counted).
    pub connect_timeout: u32,
    /// Ask before closing tabs (or quitting) while their connections are up.
    pub confirm_close: bool,
    /// Connect again by itself when a connection that was up ends with an error (#251).
    pub auto_reconnect: bool,
    /// Tries of [`Self::auto_reconnect`] before giving up, each after a longer wait.
    pub reconnect_attempts: u32,
    /// Copy / paste keys of the terminal.
    pub clipboard: ClipboardKeys,
    /// App shortcuts that can be given back to the terminal.
    pub shortcuts: ShortcutKeys,
    /// Tree or grid in the site manager.
    pub site_view: SiteView,
    /// Folder ZMODEM downloads (`sz` on the server) are saved in; empty = the Downloads folder.
    pub zmodem_dir: String,
    /// Ask for the folder each time a ZMODEM download starts (`zmodem_dir` is where the
    /// question starts).
    pub zmodem_ask: bool,
    /// Look for a new release on GitHub at start-up.
    pub check_updates: bool,
    /// A release version the user chose to skip ("Skip this version"); not offered again.
    pub skipped_update: String,
    /// Saved sites connected to lately, newest first (their ids), for the start screen.
    pub recent_sites: Vec<String>,
    /// macOS: Option+key is sent as Meta (ESC and the key), like Alt elsewhere. Off: Option
    /// types the character macOS gives it (é, ©, …).
    pub option_as_meta: bool,
    /// Ctrl+click (Cmd+click on macOS) opens http(s) links in the terminal in the browser.
    pub clickable_links: bool,
    /// The terminal cursor blinks, unless the program asks for a steady one.
    pub cursor_blink: bool,
    pub cursor_look: CursorLook,
    pub cursor_color: CursorColor,
    /// Named command sequences run in a tab (Tools → Macros), in menu order.
    pub macros: Vec<Macro>,
}

/// A macro: lines to type, with `@wait`, `@sleep`, … steps between them (see the app's
/// `macros` module). Holds no passwords.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Macro {
    pub name: String,
    pub script: String,
}

impl AppSettings {
    /// Recent sites kept.
    pub const MAX_RECENT: usize = 8;

    /// Puts site `id` first among the recent ones.
    pub fn remember_site(&mut self, id: &str) {
        self.recent_sites.retain(|r| r != id);
        self.recent_sites.insert(0, id.to_owned());
        self.recent_sites.truncate(Self::MAX_RECENT);
    }
}

impl AppSettings {
    pub const MIN_FONT_SIZE: f32 = 8.0;
    pub const MAX_FONT_SIZE: f32 = 40.0;
    pub const DEFAULT_FONT_SIZE: f32 = 15.0;
    /// The terminal font every installation of the platform has (on Linux, the one most
    /// distributions install).
    pub const DEFAULT_FONT: &str = if cfg!(windows) {
        "Consolas"
    } else if cfg!(target_os = "macos") {
        "Menlo"
    } else {
        "DejaVu Sans Mono"
    };
    pub const MIN_SCROLLBACK: usize = 100;
    pub const MAX_SCROLLBACK: usize = 200_000;
    pub const MIN_CONNECT_TIMEOUT: u32 = 3;
    pub const MAX_CONNECT_TIMEOUT: u32 = 300;
    pub const DEFAULT_CONNECT_TIMEOUT: u32 = 15;
    pub const MIN_RECONNECT_ATTEMPTS: u32 = 1;
    pub const MAX_RECONNECT_ATTEMPTS: u32 = 100;
    pub const DEFAULT_RECONNECT_ATTEMPTS: u32 = 5;

    /// Loads `path`; a missing file gives the defaults.
    pub fn load(path: &Path) -> io::Result<Self> {
        match std::fs::read_to_string(path) {
            Ok(text) => toml::from_str::<Self>(&text)
                .map(Self::clamped)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("{}: {e}", path.display()))),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e),
        }
    }

    /// Writes all settings over the file; see [`Self::save_changes`] for a file other windows use.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        let text = toml::to_string_pretty(self).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        write_atomic(path, text.as_bytes())
    }

    /// Saves what this window changed since `base` (its settings when last loaded or saved) into
    /// the file as it is now, so the changes other windows saved meanwhile stay (#332). Of a
    /// setting changed in both, the last save wins. On an error the file is left as it was.
    pub fn save_changes(&self, base: &Self, path: &Path) -> io::Result<()> {
        let _lock = crate::fsutil::lock_config(path)?;
        if !path.try_exists()? {
            return self.save(path);
        }
        match Self::load(path) {
            Ok(latest) => latest.with_changes(base, self)?.save(path),
            Err(e) if e.kind() == io::ErrorKind::InvalidData => {
                Self::back_up(path)?;
                self.save(path)
            }
            Err(e) => Err(e),
        }
    }

    /// These settings with the changes made from `base` to `mine`.
    fn with_changes(self, base: &Self, mine: &Self) -> io::Result<Self> {
        let table = |s: &Self| toml::Table::try_from(s).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e));
        let mut merged = table(&self)?;
        apply_changes(&mut merged, &table(base)?, &table(mine)?);
        let mut merged: Self = merged.try_into().map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        // The lists are merged entry by entry instead of replaced.
        merged.macros = merge_macros(self.macros, &base.macros, &mine.macros);
        merged.recent_sites = self.recent_sites;
        if mine.recent_sites != base.recent_sites {
            for id in mine.recent_sites.iter().rev() {
                merged.remember_site(id);
            }
        }
        Ok(merged)
    }

    /// Uses defaults for malformed settings only after preserving the original bytes.
    /// Read/backup errors are returned so the caller cannot overwrite an unpreserved file.
    pub fn load_preserving(path: &Path) -> io::Result<(Self, Option<std::path::PathBuf>)> {
        match Self::load(path) {
            Ok(settings) => return Ok((settings, None)),
            Err(e) if e.kind() == io::ErrorKind::InvalidData => {}
            Err(e) => return Err(e),
        }
        // The writer may have repaired the file while we waited for the lock.
        let _lock = crate::fsutil::lock_config(path)?;
        match Self::load(path) {
            Ok(settings) => Ok((settings, None)),
            Err(e) if e.kind() == io::ErrorKind::InvalidData => {
                let backup = Self::back_up(path)?;
                Ok((Self::default(), Some(backup)))
            }
            Err(e) => Err(e),
        }
    }

    /// Copies a malformed settings file aside, under a name of its own.
    fn back_up(path: &Path) -> io::Result<std::path::PathBuf> {
        let mut name = path.as_os_str().to_owned();
        name.push(format!(".{}.broken", crate::fsutil::random_id()?));
        let backup = std::path::PathBuf::from(name);
        let mut source = std::fs::File::open(path)?;
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            options.mode(0o600);
        }
        let mut dest = options.open(&backup)?;
        std::io::copy(&mut source, &mut dest)?;
        dest.sync_all()?;
        Ok(backup)
    }

    /// Values brought into their valid ranges (hand-edited files).
    pub fn clamped(mut self) -> Self {
        self.font_size = if self.font_size.is_finite() {
            self.font_size.clamp(Self::MIN_FONT_SIZE, Self::MAX_FONT_SIZE)
        } else {
            Self::DEFAULT_FONT_SIZE
        };
        self.scrollback = self.scrollback.clamp(Self::MIN_SCROLLBACK, Self::MAX_SCROLLBACK);
        self.connect_timeout = self.connect_timeout.clamp(Self::MIN_CONNECT_TIMEOUT, Self::MAX_CONNECT_TIMEOUT);
        self.reconnect_attempts = self.reconnect_attempts.clamp(Self::MIN_RECONNECT_ATTEMPTS, Self::MAX_RECONNECT_ATTEMPTS);
        self
    }
}

/// Copies the values that differ between `base` and `mine` into `latest`, key by key.
fn apply_changes(latest: &mut toml::Table, base: &toml::Table, mine: &toml::Table) {
    for (key, value) in mine {
        let before = base.get(key);
        if before == Some(value) {
            continue;
        }
        match (latest.get_mut(key), before, value) {
            (Some(toml::Value::Table(latest)), Some(toml::Value::Table(base)), toml::Value::Table(mine)) => {
                apply_changes(latest, base, mine);
            }
            _ => {
                latest.insert(key.clone(), value.clone());
            }
        }
    }
}

/// `latest` with the macros added, edited and deleted between `base` and `mine`. Macros are told
/// apart by their names, which the macro dialog keeps unique.
fn merge_macros(mut latest: Vec<Macro>, base: &[Macro], mine: &[Macro]) -> Vec<Macro> {
    if latest == base {
        return mine.to_vec();
    }
    latest.retain(|m| mine.iter().any(|o| o.name == m.name) || !base.iter().any(|o| o.name == m.name));
    for m in mine.iter().filter(|m| !base.contains(m)) {
        match latest.iter_mut().find(|o| o.name == m.name) {
            Some(old) => old.clone_from(m),
            None => latest.push(m.clone()),
        }
    }
    latest
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            font: Self::DEFAULT_FONT.into(),
            font_size: Self::DEFAULT_FONT_SIZE,
            theme: "auto".into(),
            scrollback: 10_000,
            toolbar: true,
            status_bar: true,
            compose_bar: false,
            language: Language::SYSTEM,
            ui_theme: UiTheme::System,
            prevent_sleep: PreventSleep::System,
            prevent_screensaver: false,
            connect_timeout: Self::DEFAULT_CONNECT_TIMEOUT,
            confirm_close: true,
            auto_reconnect: false,
            reconnect_attempts: Self::DEFAULT_RECONNECT_ATTEMPTS,
            clipboard: ClipboardKeys::default(),
            shortcuts: ShortcutKeys::default(),
            site_view: SiteView::Tree,
            zmodem_dir: String::new(),
            zmodem_ask: true,
            check_updates: true,
            skipped_update: String::new(),
            recent_sites: Vec::new(),
            option_as_meta: true,
            clickable_links: true,
            cursor_blink: true,
            cursor_look: CursorLook::default(),
            cursor_color: CursorColor::default(),
            macros: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn language_preferences_survive_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        for language in Language::ALL {
            let settings = AppSettings { language, ..Default::default() };
            settings.save(&path).unwrap();
            assert_eq!(AppSettings::load(&path).unwrap().language, language);
        }
        for (value, expected) in [("ko", Language::KOREAN), ("en", Language::ENGLISH)] {
            std::fs::write(&path, format!("language = \"{value}\"\n")).unwrap();
            assert_eq!(AppSettings::load(&path).unwrap().language, expected);
        }
        std::fs::write(&path, "").unwrap();
        assert_eq!(AppSettings::load(&path).unwrap().language, Language::SYSTEM);
    }

    #[test]
    fn malformed_settings_are_preserved_before_defaults_can_be_saved() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        let original = b"font_size = [invalid";
        std::fs::write(&path, original).unwrap();
        let (settings, backup) = super::AppSettings::load_preserving(&path).unwrap();
        let backup = backup.unwrap();
        assert_eq!(std::fs::read(&backup).unwrap(), original);
        let (_, second) = super::AppSettings::load_preserving(&path).unwrap();
        assert_ne!(second.as_ref(), Some(&backup));
        settings.save(&path).unwrap();
        assert_eq!(std::fs::read(backup).unwrap(), original);
        assert!(super::AppSettings::load_preserving(&path).unwrap().1.is_none());
    }

    #[test]
    fn recovery_failure_does_not_authorize_default_settings() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        std::fs::write(&path, "invalid = [").unwrap();
        crate::fsutil::with_id_entropy_failure(|| {
            assert!(super::AppSettings::load_preserving(&path).is_err());
        });
        assert_eq!(std::fs::read_to_string(path).unwrap(), "invalid = [");
    }

    fn macro_named(name: &str, script: &str) -> Macro {
        Macro { name: name.into(), script: script.into() }
    }

    #[test]
    fn stale_windows_keep_each_others_changes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        let base = AppSettings::default();
        base.save(&path).unwrap();
        let mut a = AppSettings { font_size: 20.0, ..base.clone() };
        a.clipboard.ctrl_v = true;
        let mut b = AppSettings { toolbar: false, ..base.clone() };
        b.clipboard.copy_on_select = true;
        a.save_changes(&base, &path).unwrap();
        b.save_changes(&base, &path).unwrap();
        let saved = AppSettings::load(&path).unwrap();
        assert_eq!((saved.font_size, saved.toolbar), (20.0, false));
        assert!(saved.clipboard.ctrl_v && saved.clipboard.copy_on_select, "nested keys are merged one by one");
        // The same setting changed in both: the last save wins, also back to a default.
        AppSettings { font_size: 15.0, ..b.clone() }.save_changes(&AppSettings { font_size: 18.0, ..b.clone() }, &path).unwrap();
        assert_eq!(AppSettings::load(&path).unwrap().font_size, 15.0);
    }

    #[test]
    fn macros_of_stale_windows_are_merged_by_name() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        let with = |macros: &[Macro]| AppSettings { macros: macros.to_vec(), ..Default::default() };
        let (keep, gone) = (macro_named("keep", "1"), macro_named("gone", "1"));
        let base = with(&[keep.clone(), gone.clone()]);
        base.save(&path).unwrap();
        with(&[keep.clone(), gone.clone(), macro_named("a", "1")]).save_changes(&base, &path).unwrap();
        // Edits one, deletes one and adds one without knowing of "a".
        let b = with(&[macro_named("keep", "2"), macro_named("b", "1")]);
        b.save_changes(&base, &path).unwrap();
        let merged = [macro_named("keep", "2"), macro_named("a", "1"), macro_named("b", "1")];
        assert_eq!(AppSettings::load(&path).unwrap().macros, merged);
        // A save of something else leaves the macros alone.
        AppSettings { toolbar: false, ..b.clone() }.save_changes(&b, &path).unwrap();
        assert_eq!(AppSettings::load(&path).unwrap().macros, merged);
        // With no other window involved, the order is the user's.
        let base = AppSettings::load(&path).unwrap();
        let mut reordered = base.clone();
        reordered.macros.reverse();
        reordered.save_changes(&base, &path).unwrap();
        assert_eq!(AppSettings::load(&path).unwrap().macros, reordered.macros);
    }

    #[test]
    fn recent_sites_of_stale_windows_are_merged() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        let base = AppSettings { recent_sites: vec!["old".into()], ..Default::default() };
        base.save(&path).unwrap();
        for id in ["a", "b"] {
            let mut window = base.clone();
            window.remember_site(id);
            window.save_changes(&base, &path).unwrap();
        }
        assert_eq!(AppSettings::load(&path).unwrap().recent_sites, ["b", "old", "a"]);
        let mut many = base.clone();
        for i in 0..AppSettings::MAX_RECENT {
            many.remember_site(&i.to_string());
        }
        many.save_changes(&base, &path).unwrap();
        assert_eq!(AppSettings::load(&path).unwrap().recent_sites, many.recent_sites);
    }

    #[test]
    fn saving_waits_for_the_lock_and_leaves_the_file_on_failure() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        let base = AppSettings::default();
        base.save(&path).unwrap();
        let changed = AppSettings { toolbar: false, ..base.clone() };
        let guard = crate::fsutil::lock_config(&path).unwrap();
        assert_eq!(changed.save_changes(&base, &path).unwrap_err().kind(), io::ErrorKind::TimedOut);
        assert_eq!(AppSettings::load(&path).unwrap(), base);
        drop(guard);
        changed.save_changes(&base, &path).unwrap();
        assert_eq!(AppSettings::load(&path).unwrap(), changed);
    }

    #[test]
    fn a_missing_or_malformed_file_gets_all_settings_of_the_window() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        let base = AppSettings { font_size: 20.0, ..Default::default() };
        let changed = AppSettings { toolbar: false, ..base.clone() };
        changed.save_changes(&base, &path).unwrap();
        assert_eq!(AppSettings::load(&path).unwrap(), changed);
        std::fs::write(&path, "invalid = [").unwrap();
        changed.save_changes(&base, &path).unwrap();
        assert_eq!(AppSettings::load(&path).unwrap(), changed);
        let backups: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.extension().is_some_and(|e| e == "broken"))
            .collect();
        assert_eq!(backups.len(), 1);
        assert_eq!(std::fs::read_to_string(&backups[0]).unwrap(), "invalid = [");
    }

    #[test]
    fn recent_sites_newest_first_without_repeats() {
        let mut s = AppSettings::default();
        for id in ["a", "b", "a", "c"] {
            s.remember_site(id);
        }
        assert_eq!(s.recent_sites, ["c", "a", "b"]);
        for i in 0..20 {
            s.remember_site(&i.to_string());
        }
        assert_eq!(s.recent_sites.len(), AppSettings::MAX_RECENT);
    }
    use super::*;

    #[test]
    fn round_trip_and_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        assert_eq!(AppSettings::load(&path).unwrap(), AppSettings::default());

        let s = AppSettings {
            font: "D2Coding".into(),
            font_size: 18.5,
            theme: "Dracula".into(),
            scrollback: 5000,
            toolbar: false,
            status_bar: false,
            compose_bar: true,
            language: Language::ENGLISH,
            ui_theme: UiTheme::Light,
            prevent_sleep: PreventSleep::Display,
            prevent_screensaver: true,
            connect_timeout: 60,
            confirm_close: false,
            auto_reconnect: true,
            reconnect_attempts: 20,
            clipboard: ClipboardKeys { copy_on_select: true, ctrl_v: true, right_click_paste: true, ..Default::default() },
            shortcuts: ShortcutKeys { alt_arrows_switch_tabs: true, ctrl_zoom: false },
            site_view: SiteView::Grid,
            zmodem_dir: "D:\\받은 파일".into(),
            zmodem_ask: false,
            check_updates: false,
            skipped_update: "0.3.0".into(),
            recent_sites: vec!["w1".into()],
            option_as_meta: false,
            clickable_links: false,
            cursor_blink: false,
            cursor_look: CursorLook::Cross,
            cursor_color: CursorColor::Custom([0xff, 0x8c, 0x00]),
            macros: vec![Macro { name: "점검".into(), script: "show version\n@wait #\nshow ip int brief".into() }],
        };
        s.save(&path).unwrap();
        assert_eq!(AppSettings::load(&path).unwrap(), s);

        // Missing keys take defaults; out-of-range values are clamped.
        std::fs::write(&path, "font_size = 99\nscrollback = 1\nconnect_timeout = 0\nreconnect_attempts = 0\n").unwrap();
        let s = AppSettings::load(&path).unwrap();
        assert_eq!((s.font.as_str(), s.font_size, s.scrollback), (AppSettings::DEFAULT_FONT, 40.0, 100));
        assert_eq!(s.connect_timeout, AppSettings::MIN_CONNECT_TIMEOUT, "no endless wait");
        assert_eq!(s.reconnect_attempts, AppSettings::MIN_RECONNECT_ATTEMPTS);
        std::fs::write(&path, "theme = \"Dracula\"\n").unwrap();
        assert_eq!(AppSettings::load(&path).unwrap().connect_timeout, 15, "older files get the default");
        let older = AppSettings::load(&path).unwrap();
        assert!(!older.auto_reconnect, "older files do not reconnect by themselves");
        assert_eq!(older.reconnect_attempts, AppSettings::DEFAULT_RECONNECT_ATTEMPTS);
        assert_eq!(AppSettings::load(&path).unwrap().clipboard, ClipboardKeys::default());
        assert!(AppSettings::load(&path).unwrap().clickable_links, "older files: links open with Ctrl+click");
        assert!(AppSettings::load(&path).unwrap().cursor_blink, "older files: the cursor blinks");
        assert_eq!(AppSettings::load(&path).unwrap().ui_theme, UiTheme::System, "the system's light or dark by default");
        std::fs::write(&path, "ui_theme = \"dark\"\n").unwrap();
        assert_eq!(AppSettings::load(&path).unwrap().ui_theme, UiTheme::Dark, "a choice made is kept");
        std::fs::write(&path, "[clipboard]\ncopy_on_select = true\n").unwrap();
        let keys = AppSettings::load(&path).unwrap().clipboard;
        assert!(keys.copy_on_select && keys.ctrl_shift_c, "keys left out keep their defaults");

        std::fs::write(&path, "cursor_look = \"bar\"\ncursor_color = \"#FF8C00\"\n").unwrap();
        let s = AppSettings::load(&path).unwrap();
        assert_eq!((s.cursor_look, s.cursor_color), (CursorLook::Bar, CursorColor::Custom([0xff, 0x8c, 0x00])));
        for slip in ["", "orange", "#ff8c0", "#ff8c0g", "#ff8c000", "#+f8c00", "#한글"] {
            std::fs::write(&path, format!("scrollback = 1234\ncursor_color = \"{slip}\"\n")).unwrap();
            let s = AppSettings::load(&path).unwrap();
            assert_eq!((s.cursor_color, s.scrollback), (CursorColor::Theme, 1234), "{slip:?}");
        }

        std::fs::write(&path, "font_size = \"big\"").unwrap();
        assert!(AppSettings::load(&path).is_err());
    }
}
