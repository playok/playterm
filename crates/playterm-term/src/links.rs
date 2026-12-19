//! The link under a cell (#251): an OSC 8 hyperlink, or an http(s) URL in the text, followed
//! across soft-wrapped rows. Only http and https links are offered: `file:`, `javascript:` and
//! other schemes a remote host could print are never opened.

use std::ops::Range;

use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line, Point};
use alacritty_terminal::term::Term;
use alacritty_terminal::term::cell::Flags;

/// Rows looked at above and below the pointer for a wrapped line (a long wrapped line of
/// output does not make every hover read the whole history).
const MAX_WRAPPED_ROWS: i32 = 32;

/// A link on screen: the address it opens and the grid cells it covers (`start` to `end`,
/// both included, in reading order).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub uri: String,
    pub start: Point,
    pub end: Point,
}

impl Link {
    pub fn contains(&self, point: Point) -> bool {
        self.start <= point && point <= self.end
    }
}

/// Whether `uri` may be opened: an http or https address with a host.
pub fn is_openable(uri: &str) -> bool {
    let chars: Vec<char> = uri.chars().collect();
    scheme_len(&chars, 0).is_some_and(|n| chars.len() > n && chars.iter().all(|c| url_char(*c)))
}

/// Length of `http://` or `https://` (any case) at `text[at..]`.
fn scheme_len(text: &[char], at: usize) -> Option<usize> {
    ["https://", "http://"].into_iter().find_map(|scheme| {
        let n = scheme.len();
        let found = text.get(at..at + n)?.iter().zip(scheme.chars()).all(|(a, b)| a.eq_ignore_ascii_case(&b));
        found.then_some(n)
    })
}

/// Characters a URL in terminal text is made of: printable ASCII but for the ones that usually
/// surround it. Anything else (spaces, box drawing, Hangul) ends it.
fn url_char(c: char) -> bool {
    c.is_ascii_graphic() && !matches!(c, '<' | '>' | '"' | '`' | '{' | '}' | '|' | '\\' | '^')
}

/// `end` with the sentence around the URL left out: trailing punctuation, and closing brackets
/// that have no opening one inside the URL (`(see https://a.com/x)`).
/// Linear in the URL's length: the brackets are counted once, then updated as the end moves.
fn trim_end(text: &[char], start: usize, mut end: usize) -> usize {
    let count = |c: char| text[start..end].iter().filter(|x| **x == c).count();
    let (mut round, mut square) = (count('(') as isize - count(')') as isize, count('[') as isize - count(']') as isize);
    while end > start {
        match text[end - 1] {
            '.' | ',' | ':' | ';' | '!' | '?' | '\'' => {}
            ')' if round < 0 => round += 1,
            ']' if square < 0 => square += 1,
            _ => break,
        }
        end -= 1;
    }
    end
}

/// The http(s) URL in `text` that covers index `at`, as a range of `text`.
pub fn url_at(text: &[char], at: usize) -> Option<Range<usize>> {
    let mut i = 0;
    while i < text.len() {
        // A scheme glued to a word (`xhttp://`) is not the start of one.
        let Some(n) = scheme_len(text, i).filter(|_| i == 0 || !text[i - 1].is_alphanumeric()) else {
            i += 1;
            continue;
        };
        let mut end = i + n;
        while end < text.len() && url_char(text[end]) {
            end += 1;
        }
        let end = trim_end(text, i + n, end);
        if end == i + n {
            i += n; // no host
            continue;
        }
        if (i..end).contains(&at) {
            return Some(i..end);
        }
        i = end;
    }
    None
}

/// The link at grid `point`, if any.
pub fn link_at<T>(term: &Term<T>, point: Point) -> Option<Link> {
    let grid = term.grid();
    let cols = grid.columns();
    let (top, bottom) = (grid.topmost_line(), grid.bottommost_line());
    if cols == 0 || point.line < top || point.line > bottom || point.column.0 >= cols {
        return None;
    }
    // The whole line as written: rows joined where the terminal wrapped them.
    let wraps = |line: i32| grid[Line(line)][Column(cols - 1)].flags.contains(Flags::WRAPLINE);
    let mut first = point.line.0;
    while first > top.0 && first > point.line.0 - MAX_WRAPPED_ROWS && wraps(first - 1) {
        first -= 1;
    }
    let mut last = point.line.0;
    while last < bottom.0 && last < point.line.0 + MAX_WRAPPED_ROWS && wraps(last) {
        last += 1;
    }
    let mut chars = Vec::new();
    let mut points = Vec::new();
    for line in first..=last {
        for col in 0..cols {
            let at = Point::new(Line(line), Column(col));
            let cell = &grid[at];
            if cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
                continue;
            }
            chars.push(cell.c);
            points.push(at);
        }
    }
    // The second half of a wide character belongs to the character.
    let at = points.iter().rposition(|p| *p <= point)?;

    let range = match grid[points[at]].hyperlink() {
        Some(link) => {
            if !is_openable(link.uri()) {
                return None;
            }
            let same = |i: &usize| grid[points[*i]].hyperlink().as_ref() == Some(&link);
            let start = (0..at).rev().take_while(same).last().unwrap_or(at);
            let end = (at..points.len()).take_while(same).last().unwrap_or(at);
            return Some(Link { uri: link.uri().to_owned(), start: points[start], end: points[end] });
        }
        None => url_at(&chars, at)?,
    };
    let uri = chars[range.clone()].iter().collect();
    Some(Link { uri, start: points[range.start], end: points[range.end - 1] })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Charset, Terminal};

    fn url(text: &str, at: usize) -> Option<String> {
        let chars: Vec<char> = text.chars().collect();
        url_at(&chars, at).map(|r| chars[r].iter().collect())
    }

    fn link(t: &Terminal, line: i32, col: usize) -> Option<Link> {
        t.link_at(Point::new(Line(line), Column(col)))
    }

    fn p(line: i32, col: usize) -> Point {
        Point::new(Line(line), Column(col))
    }

    #[test]
    fn finds_the_url_under_a_character() {
        let text = "see https://example.com/a?b=1#c now";
        assert_eq!(url(text, 4).as_deref(), Some("https://example.com/a?b=1#c"));
        assert_eq!(url(text, 30).as_deref(), Some("https://example.com/a?b=1#c"));
        assert_eq!(url(text, 3), None, "the space before it");
        assert_eq!(url(text, 31), None, "the space after it");
        assert_eq!(url("HTTP://EXAMPLE.COM", 0).as_deref(), Some("HTTP://EXAMPLE.COM"));
        let two = "http://a.com http://b.com";
        assert_eq!(url(two, 20).as_deref(), Some("http://b.com"));
    }

    #[test]
    fn leaves_out_the_sentence_around_it() {
        assert_eq!(url("Go to https://a.com/x.", 8).as_deref(), Some("https://a.com/x"));
        assert_eq!(url("https://a.com/x, then", 0).as_deref(), Some("https://a.com/x"));
        assert_eq!(url("(see https://a.com/x)", 6).as_deref(), Some("https://a.com/x"));
        assert_eq!(url("[https://a.com/x]", 1).as_deref(), Some("https://a.com/x"));
        assert_eq!(url("'https://a.com/x'", 1).as_deref(), Some("https://a.com/x"));
        assert_eq!(url("<https://a.com/x>", 1).as_deref(), Some("https://a.com/x"));
        assert_eq!(url("\"https://a.com/x\"", 1).as_deref(), Some("https://a.com/x"));
        // Brackets that are part of the address stay.
        let wiki = "https://en.wikipedia.org/wiki/Rust_(language)";
        assert_eq!(url(&format!("({wiki})."), 1).as_deref(), Some(wiki));
        assert_eq!(url("https://a.com/x?a[0]=1", 0).as_deref(), Some("https://a.com/x?a[0]=1"));
        // Hangul after the address is not part of it.
        assert_eq!(url("https://a.com/x에서 받기", 0).as_deref(), Some("https://a.com/x"));
    }

    #[test]
    fn only_http_and_https() {
        for text in ["file:///etc/passwd", "javascript:alert(1)", "ftp://a.com/x", "ssh://host", "mailto:a@b.c"] {
            assert_eq!(url(text, 2), None, "{text}");
        }
        assert_eq!(url("xhttps://a.com", 3), None, "glued to a word");
        assert_eq!(url("https:// a.com", 0), None, "no host");
        assert_eq!(url("https://.", 0), None, "only punctuation");
        assert!(is_openable("https://a.com") && is_openable("HTTP://a.com/x"));
        for uri in ["file:///etc/passwd", "javascript:alert(1)", "https://", "https://a.com/ x", "https://a.com\n"] {
            assert!(!is_openable(uri), "{uri}");
        }
    }

    #[test]
    fn follows_a_url_wrapped_onto_the_next_row() {
        let mut t = Terminal::new(20, 5, Charset::Utf8, 100);
        t.feed(b"$ https://example.com/very/long/path ok");
        let expected = Link { uri: "https://example.com/very/long/path".into(), start: p(0, 2), end: p(1, 15) };
        assert_eq!(link(&t, 0, 5), Some(expected.clone()));
        assert_eq!(link(&t, 1, 3), Some(expected.clone()), "from its second row");
        assert!(expected.contains(p(0, 19)) && expected.contains(p(1, 0)) && !expected.contains(p(1, 16)));
        assert_eq!(link(&t, 1, 17), None);
        assert_eq!(link(&t, 0, 0), None);
    }

    #[test]
    fn a_line_break_ends_the_url() {
        let mut t = Terminal::new(40, 5, Charset::Utf8, 100);
        t.feed(b"https://a.com/ab\r\ncd");
        assert_eq!(link(&t, 0, 3).unwrap().uri, "https://a.com/ab");
        assert_eq!(link(&t, 1, 0), None);
    }

    #[test]
    fn wide_characters_before_the_url() {
        let mut t = Terminal::new(40, 5, Charset::Utf8, 100);
        t.feed("주소 https://a.com 끝".as_bytes());
        // 주소 takes four cells, then a space: the URL starts at column 5.
        let l = link(&t, 0, 5).unwrap();
        assert_eq!((l.uri.as_str(), l.start, l.end), ("https://a.com", p(0, 5), p(0, 17)));
        assert_eq!(link(&t, 0, 1), None, "second half of 주");
    }

    #[test]
    fn osc_8_hyperlinks() {
        let mut t = Terminal::new(40, 5, Charset::Utf8, 100);
        t.feed(b"> \x1b]8;;https://example.com/doc\x07read me\x1b]8;;\x07 rest");
        let expected = Link { uri: "https://example.com/doc".into(), start: p(0, 2), end: p(0, 8) };
        assert_eq!(link(&t, 0, 2), Some(expected.clone()));
        assert_eq!(link(&t, 0, 8), Some(expected));
        assert_eq!(link(&t, 0, 10), None);

        // A link to anything but http(s) is not offered, whatever its text says.
        t.feed(b"\r\n\x1b]8;;file:///etc/passwd\x07https://safe.example\x1b]8;;\x07");
        assert_eq!(link(&t, 1, 3), None);
    }

    #[test]
    fn outside_the_grid() {
        let t = Terminal::new(20, 5, Charset::Utf8, 100);
        assert_eq!(link(&t, 7, 0), None);
        assert_eq!(link(&t, 0, 25), None);
        assert_eq!(link(&t, -3, 0), None);
    }
}
