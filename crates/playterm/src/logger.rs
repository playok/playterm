//! The logger: `RUST_LOG` filtering and lines shaped like env_logger's default ones.
//!
//! playterm is a windowed program, so its logs are for the console that started it (`cargo run`,
//! a terminal). Only the useful part of `RUST_LOG` is read: a level, and `target=level`
//! directives, where the longest matching target wins.

use std::io::{self, IsTerminal as _, Write};
use std::str::FromStr as _;

use log::{Level, LevelFilter, Log, Metadata, Record};

/// Installs the logger. A second call (from a test, say) does nothing.
pub fn init() {
    let filter = Filter::from_env();
    let max = filter.max_level();
    if log::set_boxed_logger(Box::new(Logger { filter })).is_ok() {
        log::set_max_level(max);
    }
}

struct Logger {
    filter: Filter,
}

impl Log for Logger {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        self.filter.enabled(metadata.target(), metadata.level().to_level_filter())
    }

    fn log(&self, record: &Record<'_>) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let style = std::env::var("RUST_LOG_STYLE").unwrap_or_default();
        let color = use_color(&style, io::stderr().is_terminal());
        let timestamp = chrono::Local::now().format("%Y-%m-%dT%H:%M:%S%.3f%:z").to_string();
        let _ = write_record(io::stderr().lock(), record, color, &timestamp);
    }

    fn flush(&self) {}
}

/// Whether to write ANSI colors: `RUST_LOG_STYLE` (`always`, `never`, `auto`) or the terminal.
fn use_color(style: &str, terminal: bool) -> bool {
    if style.eq_ignore_ascii_case("always") {
        true
    } else if style.eq_ignore_ascii_case("never") {
        false
    } else {
        terminal
    }
}

/// Writes one record in env_logger's default shape: `[time LEVEL target] message`.
fn write_record(mut out: impl Write, record: &Record<'_>, color: bool, timestamp: &str) -> io::Result<()> {
    let level = record.level();
    if color {
        let color = match level {
            Level::Error => "\x1b[31m",
            Level::Warn => "\x1b[33m",
            Level::Info => "\x1b[32m",
            Level::Debug => "\x1b[34m",
            Level::Trace => "\x1b[36m",
        };
        writeln!(out, "[{timestamp} {color}{level:<5}\x1b[0m {}] {}", record.target(), record.args())
    } else {
        writeln!(out, "[{timestamp} {level:<5} {}] {}", record.target(), record.args())
    }
}

#[derive(Debug)]
struct Filter {
    default: LevelFilter,
    directives: Vec<Directive>,
}

#[derive(Debug)]
struct Directive {
    target: String,
    level: LevelFilter,
}

impl Filter {
    fn from_env() -> Self {
        let text = std::env::var("RUST_LOG").unwrap_or_default();
        Self::parse(&text)
    }

    /// Reads `RUST_LOG`: `level`, `target=level`, and bare `target` (which shows everything from
    /// it, like env_logger). An unset or empty variable keeps the default, `Error`.
    fn parse(text: &str) -> Self {
        let mut filter = Self { default: LevelFilter::Error, directives: Vec::new() };
        for part in text.split(',').map(str::trim).filter(|part| !part.is_empty()) {
            match part.split_once('=') {
                Some((target, level)) => {
                    let target = target.trim();
                    let Some(level) = parse_level(level) else { continue };
                    if target.is_empty() {
                        filter.default = level;
                    } else {
                        filter.directives.push(Directive { target: target.to_owned(), level });
                    }
                }
                None => match parse_level(part) {
                    Some(level) => filter.default = level,
                    None => filter.directives.push(Directive { target: part.to_owned(), level: LevelFilter::Trace }),
                },
            }
        }
        filter
    }

    /// The highest level any directive allows, for `log::set_max_level`.
    fn max_level(&self) -> LevelFilter {
        self.directives.iter().map(|directive| directive.level).chain(std::iter::once(self.default)).max().unwrap_or(LevelFilter::Error)
    }

    /// Whether a record at `level` from `target` is shown: the longest matching directive wins.
    fn enabled(&self, target: &str, level: LevelFilter) -> bool {
        let allowed = self
            .directives
            .iter()
            .filter(|directive| matches_target(&directive.target, target))
            .max_by_key(|directive| directive.target.len())
            .map_or(self.default, |directive| directive.level);
        level <= allowed
    }
}

fn parse_level(text: &str) -> Option<LevelFilter> {
    LevelFilter::from_str(text.trim()).ok()
}

/// `foo` matches `foo` and `foo::bar`, but not `foobar`.
fn matches_target(directive: &str, target: &str) -> bool {
    target == directive || target.strip_prefix(directive).is_some_and(|rest| rest.starts_with("::"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unset_or_empty_is_error() {
        for text in ["", "   ", ","] {
            let filter = Filter::parse(text);
            assert_eq!(filter.default, LevelFilter::Error);
            assert!(filter.directives.is_empty());
            assert_eq!(filter.max_level(), LevelFilter::Error);
        }
    }

    #[test]
    fn reads_levels_and_directives() {
        let filter = Filter::parse("debug,playterm::net=warn, other = info ");
        assert_eq!(filter.default, LevelFilter::Debug);
        assert_eq!(filter.directives.len(), 2);
        assert_eq!(filter.directives[0].target, "playterm::net");
        assert_eq!(filter.directives[0].level, LevelFilter::Warn);
        assert_eq!(filter.directives[1].target, "other");
        assert_eq!(filter.directives[1].level, LevelFilter::Info);
    }

    #[test]
    fn bare_target_shows_everything_from_it() {
        let filter = Filter::parse("my_crate");
        assert!(filter.enabled("my_crate", LevelFilter::Trace));
        assert!(filter.enabled("my_crate::module", LevelFilter::Trace));
        assert!(!filter.enabled("other", LevelFilter::Trace));
    }

    #[test]
    fn invalid_directive_is_ignored() {
        let filter = Filter::parse("bogus=notalevel");
        assert_eq!(filter.default, LevelFilter::Error);
        assert!(filter.directives.is_empty());
    }

    #[test]
    fn targets_match_only_at_module_boundaries() {
        let filter = Filter::parse("foo=debug");
        assert!(filter.enabled("foo", LevelFilter::Debug));
        assert!(filter.enabled("foo::bar", LevelFilter::Debug));
        assert!(!filter.enabled("foobar", LevelFilter::Debug));
        assert!(!filter.enabled("other", LevelFilter::Debug));
    }

    #[test]
    fn the_longest_matching_target_wins() {
        let filter = Filter::parse("playterm=warn,playterm::net=debug");
        assert!(filter.enabled("playterm::net::ssh", LevelFilter::Debug));
        assert!(!filter.enabled("playterm::net::ssh", LevelFilter::Trace));
        assert!(!filter.enabled("playterm::app", LevelFilter::Info));
        assert!(filter.enabled("playterm::app", LevelFilter::Warn));
    }

    #[test]
    fn off_turns_everything_off() {
        let filter = Filter::parse("off");
        assert_eq!(filter.max_level(), LevelFilter::Off);
        assert!(!filter.enabled("anything", LevelFilter::Error));
    }

    #[test]
    fn max_level_covers_the_directives() {
        let filter = Filter::parse("off,playterm=debug");
        assert_eq!(filter.max_level(), LevelFilter::Debug);
    }

    #[test]
    fn color_follows_the_style_and_the_terminal() {
        assert!(use_color("always", false));
        assert!(!use_color("never", true));
        assert!(use_color("auto", true));
        assert!(!use_color("auto", false));
        assert!(!use_color("", false));
        assert!(use_color("ALWAYS", false));
    }

    #[test]
    fn writes_the_default_shape() {
        let mut out = Vec::new();
        {
            let args = format_args!("hello {}", "world");
            let record = Record::builder().args(args).level(Level::Info).target("playterm::test").build();
            write_record(&mut out, &record, false, "2026-12-04T12:34:56.789+09:00").unwrap();
        }
        assert_eq!(String::from_utf8(out).unwrap(), "[2026-12-04T12:34:56.789+09:00 INFO  playterm::test] hello world\n");
    }

    #[test]
    fn colors_the_level_only() {
        let mut out = Vec::new();
        {
            let args = format_args!("failed");
            let record = Record::builder().args(args).level(Level::Error).target("playterm::test").build();
            write_record(&mut out, &record, true, "2026-12-04T12:34:56.789+09:00").unwrap();
        }
        assert_eq!(String::from_utf8(out).unwrap(), "[2026-12-04T12:34:56.789+09:00 \x1b[31mERROR\x1b[0m playterm::test] failed\n");
    }
}
