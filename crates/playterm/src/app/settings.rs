//! Applying and saving the settings, and the font size.

use playterm_config::CursorColor;
use playterm_term::Rgb;

use super::*;

impl PlaytermApp {
    pub(super) fn term_setup(&self) -> TermSetup {
        TermSetup { palette: self.terminal_palette(), scrollback: self.settings.scrollback }
    }

    pub(super) fn view_style(&self) -> view::ViewStyle {
        let selection = Theme::rgb(self.terminal_theme().selection);
        let recent = self
            .settings
            .recent_sites
            .iter()
            .filter_map(|id| self.store.get(id))
            .take(5)
            .map(|p| view::RecentSite { id: p.id.clone(), name: p.display_name(), protocol: p.protocol })
            .collect();
        view::ViewStyle {
            font_size: self.settings.font_size,
            selection: Color32::from_rgb(selection.r, selection.g, selection.b),
            clipboard: self.settings.clipboard,
            recent,
            // Only macOS offers the choice (Option also types accented letters there).
            alt_is_meta: !cfg!(target_os = "macos") || self.settings.option_as_meta,
            clickable_links: self.settings.clickable_links,
            cursor_blink: self.settings.cursor_blink,
            cursor_look: self.settings.cursor_look,
        }
    }

    /// Makes `new` the current settings, updating fonts and open tabs where they changed.
    pub(super) fn apply_settings(&mut self, ctx: &egui::Context, new: AppSettings) {
        let new = new.clamped();
        apply_ui(ctx, &new);
        if new.font != self.settings.font
            && let Err(e) = fonts::install(ctx, &new.font)
        {
            self.status = Some(e);
        }
        if new.scrollback != self.settings.scrollback {
            for s in &mut self.sessions {
                s.terminal.set_scrollback(new.scrollback);
            }
        }
        if new.zmodem_dir != self.settings.zmodem_dir {
            self.zmodem_dir = local_fs::zmodem_folder(&new.zmodem_dir);
            self.zmodem_last = None;
        }
        self.settings = new;
    }

    pub(super) fn save_settings(&mut self) {
        self.settings_unsaved = None;
        let r = self.settings.save_changes(&self.settings_saved, &self.settings_path);
        // After a failure the changes stay pending for the next save.
        if r.is_ok() {
            self.settings_saved = self.settings.clone();
        }
        self.report(t!("app.settings.could_not_save_the_settings"), r);
    }

    /// Changes the font size (zoom), saving it once the zooming stops.
    pub(super) fn set_font_size(&mut self, size: f32) {
        let size = size.clamp(AppSettings::MIN_FONT_SIZE, AppSettings::MAX_FONT_SIZE);
        if size != self.settings.font_size {
            self.settings.font_size = size;
            self.settings_unsaved = Some(Instant::now());
        }
    }

    /// Ctrl+wheel / pinch: one point per whole step, so the size stays tidy.
    pub(super) fn zoom(&mut self, steps: f32) {
        self.zoom_accum += steps;
        while self.zoom_accum >= 1.0 {
            self.zoom_accum -= 1.0;
            self.set_font_size(self.settings.font_size.floor() + 1.0);
        }
        while self.zoom_accum <= -1.0 {
            self.zoom_accum += 1.0;
            self.set_font_size(self.settings.font_size.ceil() - 1.0);
        }
    }
}

impl PlaytermApp {
    /// The terminal color scheme in use: the setting's, or with "auto" the one that goes with
    /// the windows' light or dark look (#162).
    pub(super) fn terminal_theme(&self) -> &'static Theme {
        Theme::effective(&self.settings.theme, self.dark)
    }

    /// The colors of that scheme, with the cursor's from the settings.
    fn terminal_palette(&self) -> Palette {
        let palette = Palette::from_theme(self.terminal_theme());
        match self.settings.cursor_color {
            CursorColor::Theme => palette,
            CursorColor::Custom([r, g, b]) => palette.with_cursor(Rgb { r, g, b }),
        }
    }

    /// Follows the windows' look (also when the system switches it) and gives the open tabs
    /// the scheme that goes with it, and the cursor color of the settings.
    pub(super) fn sync_palettes(&mut self, ctx: &egui::Context) {
        self.dark = ctx.theme() == egui::Theme::Dark;
        let shown = Some((self.terminal_theme().name, self.settings.cursor_color));
        if self.palette_shown != shown {
            self.palette_shown = shown;
            let palette = self.terminal_palette();
            for s in &mut self.sessions {
                s.terminal.set_palette(palette.clone());
            }
        }
    }
}
