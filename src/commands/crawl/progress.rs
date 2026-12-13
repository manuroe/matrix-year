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

/// A bar for a step over rooms outside the room crawl, like
/// `Reading room members 120/450`: drawn from the first `set` on; on a
/// non-TTY, one line instead.
pub struct StepBar {
    msg: &'static str,
    bar: std::sync::OnceLock<ProgressBar>,
}

impl StepBar {
    pub fn new(msg: &'static str) -> Self {
        StepBar {
            msg,
            bar: std::sync::OnceLock::new(),
        }
    }

    /// Shows `done` of `total` rooms.
    pub fn set(&self, done: usize, total: usize) {
        let bar = self.bar.get_or_init(|| {
            if !std::io::stderr().is_terminal() {
                eprintln!("{} ({total} rooms)…", self.msg);
                return ProgressBar::hidden();
            }
            let bar = ProgressBar::new(total as u64);
            if let Ok(style) =
                ProgressStyle::with_template("[{bar:40.cyan/blue}] {msg} {pos}/{len}")
            {
                bar.set_style(style.progress_chars("█▓░"));
            }
            bar.set_message(self.msg);
            bar
        });
        bar.set_length(total as u64);
        bar.set_position(done as u64);
    }

    /// Hides the bar.
    pub fn finish(&self) {
        if let Some(bar) = self.bar.get() {
            bar.finish_and_clear();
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
}
