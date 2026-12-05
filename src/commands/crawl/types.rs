//! Data structures for the crawl module.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Metadata about a room discovered during room list sync.
///
/// Contains the latest event information needed for crawl decision-making
/// and freshness checks.
#[derive(Clone, Debug)]
pub struct RoomInfo {
    pub room_id: String,
    pub last_event_id: Option<String>,
    pub last_event_ts: Option<i64>,
}

/// Statistics collected while crawling a single room's events.
///
/// Aggregates information from backward pagination to track event distribution,
/// timestamp bounds, and user message count. Used to update the crawl metadata
/// database after pagination completes.
#[derive(Debug)]
pub struct RoomCrawlStats {
    pub room_id: String,
    pub oldest_event_id: Option<String>,
    pub oldest_ts: Option<i64>,
    pub newest_event_id: Option<String>,
    pub newest_ts: Option<i64>,
    pub fully_crawled: bool,
    pub room_name: String,
    pub total_events: usize,
    pub user_events: usize,
    /// The user skipped the room before the crawl covered the window.
    pub skipped: bool,
}

/// Detailed statistics collected during pagination for stats generation.
///
/// Extends basic pagination aggregates with temporal bucketing, reaction tracking,
/// and room creation detection. All data is aggregated in-memory during event iteration.
/// Kept between crawls in the room cache (`room_cache`).
#[derive(Default, Serialize, Deserialize)]
pub struct DetailedPaginationStats {
    // Basic metadata (same as PaginationAggregates)
    pub fully_crawled: bool,
    pub oldest_event_id: Option<String>,
    pub oldest_ts: Option<i64>,
    pub newest_event_id: Option<String>,
    pub newest_ts: Option<i64>,
    pub total_events: usize,
    pub user_events: usize,

    // Temporal buckets (local timezone)
    pub by_year: HashMap<String, i32>,
    pub by_month: HashMap<String, i32>,
    pub by_week: HashMap<String, i32>,
    pub by_weekday: HashMap<String, i32>,
    pub by_day: HashMap<String, i32>,
    pub by_hour: HashMap<String, i32>,

    // User's message IDs (for filtering reactions)
    pub user_message_ids: HashMap<String, String>, // event_id -> room_id

    // Reactions tracking
    pub reactions_by_emoji: HashMap<String, i32>,
    pub reactions_by_message: HashMap<String, i32>, // event_id -> count

    // Room creation tracking
    pub room_created_by_user: bool,

    // Track unique dates for days_active calculation
    pub active_dates: HashMap<String, bool>, // YYYY-MM-DD -> true

    /// Messages from other users in the window (detects lurking rooms).
    pub other_messages: usize,

    /// In-window thread replies, by thread root event ID.
    pub threads: HashMap<String, ThreadReplies>,

    pub fun: FunCounters,

    /// In-window events still encrypted after the decryption attempt. Their
    /// keys may arrive later, so such rooms are not served from the room cache.
    pub undecrypted: usize,
}

/// In-window replies to one thread, as seen in the room timeline.
#[derive(Default, Debug, PartialEq, Serialize, Deserialize)]
pub struct ThreadReplies {
    /// Replies from everyone, the user included.
    pub total: usize,
    pub by_user: usize,
}

/// Counters behind the `fun` stats section, summed across rooms.
#[derive(Default, Debug, PartialEq, Serialize, Deserialize)]
pub struct FunCounters {
    /// User messages sent encrypted (decrypted or not).
    pub encrypted_messages: usize,
    /// Decrypted text, notice and emote messages, and their total length in chars.
    pub text_messages: usize,
    pub text_chars: usize,
    pub longest_message_chars: usize,
    pub replies: usize,
    pub edits: usize,
    pub images: usize,
    pub videos: usize,
    pub audio: usize,
    pub files: usize,
    /// Reactions the user sent, by emoji.
    pub reactions_given: HashMap<String, i32>,
}

impl FunCounters {
    pub fn add(&mut self, other: &FunCounters) {
        self.encrypted_messages += other.encrypted_messages;
        self.text_messages += other.text_messages;
        self.text_chars += other.text_chars;
        self.longest_message_chars = self.longest_message_chars.max(other.longest_message_chars);
        self.replies += other.replies;
        self.edits += other.edits;
        self.images += other.images;
        self.videos += other.videos;
        self.audio += other.audio;
        self.files += other.files;
        for (emoji, count) in &other.reactions_given {
            *self.reactions_given.entry(emoji.clone()).or_insert(0) += count;
        }
    }
}
