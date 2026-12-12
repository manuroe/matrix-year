//! Data structures for the crawl module.

use serde::{Deserialize, Serialize};

use super::calls::CallCounters;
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
    /// Timestamp of the oldest of them: where "opened since" is measured from.
    pub first_other_message_ts: Option<i64>,

    /// In-window thread replies, by thread root event ID.
    pub threads: HashMap<String, ThreadReplies>,

    pub fun: FunCounters,

    /// In-window events still encrypted after the decryption attempt. Their
    /// keys may arrive later, so such rooms are not served from the room cache.
    pub undecrypted: usize,

    pub calls: CallCounters,

    /// Membership changes from `ts >= window start` (all for life), newest
    /// first, including those after the window end. Only events where
    /// `before != after`: profile changes are dropped.
    pub member_changes: Vec<MemberChange>,
    /// Others who wrote in the window: sender -> first local month `YYYY-MM`.
    pub writers: HashMap<String, String>,
    /// In-window messages from others, by the sender's server.
    pub received_by_server: HashMap<String, i32>,
}

/// One `m.room.member` event: whether `user_id` was joined before and after it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MemberChange {
    pub ts: i64,
    pub user_id: String,
    pub before: bool,
    pub after: bool,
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
    /// The same, by local month `YYYY-MM`.
    pub encrypted_by_month: HashMap<String, i32>,
    /// Decrypted text, notice and emote messages, and their total length in chars.
    pub text_messages: usize,
    pub text_chars: usize,
    pub longest_message_chars: usize,
    pub replies: usize,
    pub edits: usize,
    pub images: usize,
    pub videos: usize,
    pub audio: usize,
    pub voice: usize,
    pub stickers: usize,
    pub polls: usize,
    pub locations: usize,
    pub files: usize,
    /// Reactions the user sent, by emoji.
    pub reactions_given: HashMap<String, i32>,
    /// The same, by local month `YYYY-MM`, then emoji.
    pub reactions_given_by_month: HashMap<String, HashMap<String, i32>>,
    /// In-window messages the user removed: their own, and others' (as moderator).
    pub removed_own: i32,
    pub removed_others: i32,
}

impl FunCounters {
    pub fn add(&mut self, other: &FunCounters) {
        self.encrypted_messages += other.encrypted_messages;
        for (month, n) in &other.encrypted_by_month {
            *self.encrypted_by_month.entry(month.clone()).or_insert(0) += n;
        }
        self.text_messages += other.text_messages;
        self.text_chars += other.text_chars;
        self.longest_message_chars = self.longest_message_chars.max(other.longest_message_chars);
        self.replies += other.replies;
        self.edits += other.edits;
        self.images += other.images;
        self.videos += other.videos;
        self.audio += other.audio;
        self.voice += other.voice;
        self.stickers += other.stickers;
        self.polls += other.polls;
        self.locations += other.locations;
        self.files += other.files;
        for (emoji, count) in &other.reactions_given {
            *self.reactions_given.entry(emoji.clone()).or_insert(0) += count;
        }
        for (month, emojis) in &other.reactions_given_by_month {
            let mine = self
                .reactions_given_by_month
                .entry(month.clone())
                .or_default();
            for (emoji, count) in emojis {
                *mine.entry(emoji.clone()).or_insert(0) += count;
            }
        }
        self.removed_own += other.removed_own;
        self.removed_others += other.removed_others;
    }
}
