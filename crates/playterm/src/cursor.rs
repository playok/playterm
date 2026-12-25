//! Drawing the terminal cursor, in a terminal and in the settings' sample.

use eframe::egui::{Color32, Painter, Pos2, Rect, Rgba, Stroke, StrokeKind, Vec2};
use playterm_config::CursorLook;

/// Thickness of the cursors that are a line, in points.
const LINE: f32 = 2.0;
/// The least contrast (as WCAG measures it) of a character in a block cursor.
const MIN_CONTRAST: f32 = 3.0;

/// Draws the cursor in `cell` (the cells of one character). A block hides what is there: its
/// character is drawn after it, in [`text_color`].
pub fn draw(painter: &Painter, look: CursorLook, cell: Rect, color: Color32) {
    let line = |min: Pos2, size: Vec2| painter.rect_filled(Rect::from_min_size(min, size), 0.0, color);
    match look {
        CursorLook::Block => {
            painter.rect_filled(cell, 0.0, color);
        }
        CursorLook::Box => {
            painter.rect_stroke(cell.shrink(0.5), 0.0, Stroke::new(1.0, color), StrokeKind::Inside);
        }
        CursorLook::Underline => {
            line(Pos2::new(cell.left(), cell.bottom() - LINE), Vec2::new(cell.width(), LINE));
        }
        CursorLook::Dash => {
            line(Pos2::new(cell.left(), cell.center().y - LINE / 2.0), Vec2::new(cell.width(), LINE));
        }
        CursorLook::Bar => {
            line(cell.min, Vec2::new(LINE, cell.height()));
        }
        CursorLook::Cross => {
            let (cell, stroke) = (cell.shrink(1.0), Stroke::new(1.5, color));
            painter.line_segment([cell.left_top(), cell.right_bottom()], stroke);
            painter.line_segment([cell.right_top(), cell.left_bottom()], stroke);
        }
    }
}

/// The color of the character in a block cursor: the `background` of its cell, as if inverted,
/// or black or white where that cannot be read on `cursor`.
pub fn text_color(cursor: Color32, background: Color32) -> Color32 {
    if contrast(cursor, background) >= MIN_CONTRAST {
        background
    } else if contrast(cursor, Color32::BLACK) >= contrast(cursor, Color32::WHITE) {
        Color32::BLACK
    } else {
        Color32::WHITE
    }
}

fn contrast(a: Color32, b: Color32) -> f32 {
    let luminance = |c: Color32| {
        let c = Rgba::from(c);
        0.2126 * c.r() + 0.7152 * c.g() + 0.0722 * c.b() + 0.05
    };
    let (a, b) = (luminance(a), luminance(b));
    a.max(b) / a.min(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_character_in_a_block_can_be_read() {
        let hex = |h: u32| Color32::from_rgb((h >> 16) as u8, (h >> 8) as u8, h as u8);
        // Every theme's own cursor inverts the cell, as ever.
        for theme in playterm_term::THEMES {
            assert_eq!(text_color(hex(theme.cursor), hex(theme.background)), hex(theme.background), "{}", theme.name);
        }
        let (dark, light) = (hex(0x0C0C0C), hex(0xFAFAFA));
        assert_eq!(text_color(hex(0x202060), dark), Color32::WHITE);
        assert_eq!(text_color(hex(0xFFE000), light), Color32::BLACK);
        assert_eq!(text_color(hex(0xFFE000), dark), dark);
    }
}
