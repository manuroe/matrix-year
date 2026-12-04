/// Progress reporting UI for crawl operations.
///
/// Handles progress bar creation, updates, and result display.
/// Can operate in TTY mode (with animated spinners) or non-TTY mode (text logging).
use indicatif::{MultiProgress, ProgressBar, ProgressStyle};
use std::io::IsTerminal;

use crate::commands::status::truncate_middle;

/// Maximum width for room names in progress display.
const ROOM_NAME_WIDTH: usize = 38;

/// Type alias for progress callback function.
/// Called with (room_name, oldest_ts, newest_ts, total_events).
pub type ProgressCallback = Box<dyn Fn(&str, Option<i64>, Option<i64>, usize)>;

/// Formats a completed room result on a single line.
///
/// Example output: `Element iOS (OLD)                         12 events · 5 from you`
/// `total_events` counts the events inside the crawl window.
pub fn format_completed_room(room_name: &str, total_events: usize, user_events: usize) -> String {
    let unit = if total_events == 1 { "event" } else { "events" };
    let from_you = if user_events > 0 {
        format!(" · {} from you", user_events)
    } else {
        String::new()
    };
    format!(
        "{} {:>5} {}{}",
        truncate_middle(room_name, ROOM_NAME_WIDTH),
        total_events,
        unit,
        from_you
    )
}

/// Progress tracking for the entire crawl operation.
///
/// Manages the overall progress bar and creates room-level progress bars.
/// Handles both TTY (animated) and non-TTY (text) modes transparently.
#[derive(Clone)]
pub struct CrawlProgress {
    multi: Option<MultiProgress>,
    overall: Option<ProgressBar>,
    is_tty: bool,
}

impl CrawlProgress {
    /// Creates progress bars for a crawl operation.
    ///
    /// If the output is a TTY, creates animated progress bars.
    /// Otherwise, progress is reported via text output only.
    pub fn new(total_rooms: usize) -> Self {
        let is_tty = std::io::stderr().is_terminal();

        if is_tty {
            let mp = MultiProgress::new();
            let overall_style = ProgressStyle::default_bar()
                .template("[{bar:40.cyan/blue}] {pos}/{len} rooms ({percent}%)")
                .unwrap()
                .progress_chars("█▓░");
            let overall = mp.add(ProgressBar::new(total_rooms as u64));
            overall.set_style(overall_style);
            CrawlProgress {
                multi: Some(mp),
                overall: Some(overall),
                is_tty: true,
            }
        } else {
            CrawlProgress {
                multi: None,
                overall: None,
                is_tty: false,
            }
        }
    }

    /// Creates a progress callback for a single room's pagination.
    ///
    /// Returns a tuple of (callback, optional_spinner).
    /// The callback updates progress as events are paginated.
    /// The spinner (if present) should be finished when the room completes.
    pub fn make_callback(&self, room_name: String) -> (ProgressCallback, Option<ProgressBar>) {
        let multi = self.multi.clone();

        if self.is_tty {
            let Some(ref mp) = multi else {
                // Unexpected: TTY mode but no MultiProgress. Fallback to non-TTY behavior.
                let callback = Box::new(
                    |_name: &str, _oldest: Option<i64>, _newest: Option<i64>, _events: usize| {},
                );
                return (callback, None);
            };
            let style = ProgressStyle::default_spinner()
                .template("  {spinner:.green} {msg}")
                .unwrap()
                .tick_chars("⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏");
            // Below the overall bar: the bar stays right under the finished
            // rooms instead of jumping as rooms start and finish.
            let pb = mp.add(ProgressBar::new_spinner());
            pb.set_style(style);
            pb.set_message(room_name.clone());
            pb.enable_steady_tick(std::time::Duration::from_millis(100));

            let pb_for_cb = pb.clone();
            let room_name_for_cb = room_name.clone();
            let callback = Box::new(
                move |_name: &str, oldest: Option<i64>, _newest: Option<i64>, events: usize| {
                    // How far back pagination got: shows progress in big rooms.
                    let reached = oldest
                        .map(|ts| {
                            let full = crate::timefmt::format_timestamp_opt(Some(ts));
                            format!(" · back to {}", full.chars().take(16).collect::<String>())
                        })
                        .unwrap_or_default();
                    let msg = format!(
                        "{} {:>5} events{}",
                        truncate_middle(&room_name_for_cb, ROOM_NAME_WIDTH),
                        events,
                        reached
                    );
                    pb_for_cb.set_message(msg);
                },
            );
            (callback, Some(pb))
        } else {
            // Non-TTY mode: no-op callback
            let callback = Box::new(
                |_name: &str, _oldest: Option<i64>, _newest: Option<i64>, _events: usize| {},
            );
            (callback, None)
        }
    }

    /// Increments the overall progress bar.
    pub fn inc(&self) {
        if let Some(ref overall) = self.overall {
            overall.inc(1);
        }
    }

    /// Finishes and hides the overall progress bar.
    pub fn finish(&self) {
        if let Some(ref overall) = self.overall {
            overall.finish_and_clear();
        }
    }

    /// Print a line without breaking/redrawing the progress bars.
    /// Uses `MultiProgress::println` when available, otherwise falls back to `eprintln!`.
    pub fn println(&self, msg: &str) {
        if self.is_tty {
            if let Some(ref mp) = self.multi {
                // suspend() clears the bars, prints, then redraws them: unlike
                // MultiProgress::println, it does not pad the line with spaces.
                mp.suspend(|| eprintln!("{}", msg));
            } else {
                eprintln!("{}", msg);
            }
        } else {
            eprintln!("{}", msg);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_progress_creation() {
        let progress = CrawlProgress::new(5);
        assert_eq!(progress.is_tty, std::io::stderr().is_terminal());
    }

    #[test]
    fn test_callback_creation() {
        let progress = CrawlProgress::new(5);
        let _callback = progress.make_callback("Test Room".to_string());
        // Callback should be callable without panicking
    }

    #[test]
    fn test_format_completed_room_basic() {
        let out = super::format_completed_room("Room", 123, 0);
        assert!(out.starts_with("Room"));
        assert!(out.ends_with("123 events"));
    }

    #[test]
    fn test_format_completed_room_singular_with_user_events() {
        let out = super::format_completed_room("Room", 1, 1);
        assert!(out.ends_with("1 event · 1 from you"));
    }

    #[test]
    fn test_format_completed_room_aligns_wide_names() {
        // Emoji take 2 columns: names are padded by display width, not chars.
        let plain = super::format_completed_room("ab", 1, 0);
        let emoji = super::format_completed_room("🚀", 1, 0);
        assert_eq!(
            unicode_width::UnicodeWidthStr::width(plain.as_str()),
            unicode_width::UnicodeWidthStr::width(emoji.as_str())
        );
    }
}
