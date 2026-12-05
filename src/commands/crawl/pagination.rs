/// Event pagination and aggregation logic.
///
/// Handles backward pagination through a room's timeline, aggregating event
/// statistics and respecting window boundaries.
use anyhow::{Context, Result};
use chrono::{Datelike, Local, TimeZone, Timelike};
use matrix_sdk::ruma::events::{AnySyncMessageLikeEvent, AnySyncTimelineEvent};
use matrix_sdk::serde_helpers::extract_thread_root;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use super::types::{DetailedPaginationStats, FunCounters, RoomCrawlStats};
use crate::sdk::SdkResultExt;

/// Batch size for event pagination (events per fetch).
/// Determined by Matrix SDK and server limits.
const PAGINATION_BATCH_SIZE: usize = 100;

/// Sets up the event cache for a room without fetching events.
///
/// Prepares the event cache and returns it so callers can query in-memory
/// events (e.g., via `get_latest_event`) without performing pagination.
///
/// **Important**: Returns drop handles that must be kept alive for the event
/// cache to remain subscribed to live updates. Drop handles are automatically
/// held by the pagination functions.
pub async fn setup_event_cache(
    room: &matrix_sdk::Room,
) -> Result<(
    matrix_sdk::event_cache::RoomEventCache,
    Arc<matrix_sdk::event_cache::EventCacheDropHandles>,
)> {
    let (room_event_cache, drop_handles) = room
        .client()
        .event_cache()
        .context("Event cache is disabled")?
        .room(room.room_id())
        .await
        .anyhow()
        .context("Failed to get event cache")?;

    Ok((room_event_cache, drop_handles))
}

/// Paginates events backward and collects detailed statistics for stats generation.
///
/// Similar to `paginate_and_aggregate_stats` but collects comprehensive analytics:
/// - Temporal buckets (year, month, week, weekday, day, hour) using local timezone
/// - User message IDs for reaction filtering
/// - Reaction tracking (emojis and per-message counts)
/// - Room creation detection
/// - Active dates for days_active calculation
///
/// Stops when:
/// - The room's creation is reached (`reached_start`), OR
/// - No more events are returned, OR
/// - The window start is reached (if specified), OR
/// - `skip_requested()` returns true, checked between batches: the user
///   skipped the room (`RoomCrawlStats::skipped`). The events read so far
///   stay in the event cache, so a later crawl resumes from there.
///
/// # Returns
///
/// Returns a tuple of (RoomCrawlStats, DetailedPaginationStats):
/// - RoomCrawlStats: Basic stats for DB updates (oldest/newest timestamps, event counts)
/// - DetailedPaginationStats: Detailed temporal buckets, reactions, etc. for stats building
///
/// # Callback
///
/// Invoked after each batch with (`room_name`, `oldest_ts`, `newest_ts`, `processed_events`)
/// for progress reporting. `processed_events` counts all events seen (including those
/// outside the window), so the number monotonically increases as pagination proceeds.
#[allow(clippy::too_many_arguments)]
pub async fn paginate_and_collect_detailed_stats<F>(
    room: &matrix_sdk::Room,
    room_event_cache: &matrix_sdk::event_cache::RoomEventCache,
    window_start_ts: Option<i64>,
    window_end_ts: i64,
    user_id: &str,
    room_name: &str,
    newest_event_id_initial: Option<String>,
    newest_ts_initial: Option<i64>,
    progress_callback: F,
    skip_requested: impl Fn() -> bool,
) -> Result<(RoomCrawlStats, DetailedPaginationStats)>
where
    F: Fn(&str, Option<i64>, Option<i64>, usize),
{
    let pagination = room_event_cache.pagination();

    let room_id = room.room_id().to_string();

    let mut stats = DetailedPaginationStats {
        fully_crawled: false,
        oldest_event_id: None,
        oldest_ts: None,
        newest_event_id: newest_event_id_initial,
        newest_ts: newest_ts_initial,
        total_events: 0,
        user_events: 0,
        by_year: HashMap::new(),
        by_month: HashMap::new(),
        by_week: HashMap::new(),
        by_weekday: HashMap::new(),
        by_day: HashMap::new(),
        by_hour: HashMap::new(),
        user_message_ids: HashMap::new(),
        reactions_by_emoji: HashMap::new(),
        reactions_by_message: HashMap::new(),
        room_created_by_user: false,
        active_dates: HashMap::new(),
        other_messages: 0,
        threads: HashMap::new(),
        fun: FunCounters::default(),
        undecrypted: 0,
    };

    let mut processor = EventProcessor {
        room_id: &room_id,
        user_id,
        window_start_ts,
        window_end_ts,
        processed_event_ids: HashSet::new(),
        progress_events: 0,
        pending_reactions: Vec::new(),
    };

    // Events already in the cache first. Unlike paginated batches, they don't
    // stop the crawl at the window start.
    for event in room_event_cache.events().await.anyhow()?.iter() {
        processor.process(&mut stats, event);
    }

    let mut skipped = false;
    loop {
        if skip_requested() {
            skipped = true;
            break;
        }
        let outcome = pagination
            .run_backwards_once(PAGINATION_BATCH_SIZE as u16)
            .await
            .anyhow()
            .context("Pagination failed")?;

        // Mark as fully crawled but still process these final events
        if outcome.reached_start {
            stats.fully_crawled = true;
        }
        if outcome.events.is_empty() {
            break;
        }

        let mut stop_at_window = false;
        for event in outcome.events.iter() {
            stop_at_window |= processor.process(&mut stats, event);
        }

        progress_callback(
            room_name,
            stats.oldest_ts,
            stats.newest_ts,
            processor.progress_events,
        );

        if stop_at_window || stats.fully_crawled {
            break;
        }
    }

    processor.resolve_reactions(&mut stats);

    // Build RoomCrawlStats for DB updates
    let crawl_stats = RoomCrawlStats {
        room_id: room.room_id().to_string(),
        oldest_event_id: stats.oldest_event_id.clone(),
        oldest_ts: stats.oldest_ts,
        newest_event_id: stats.newest_event_id.clone(),
        newest_ts: stats.newest_ts,
        fully_crawled: stats.fully_crawled,
        room_name: room_name.to_string(),
        total_events: stats.total_events,
        user_events: stats.user_events,
        skipped,
    };

    Ok((crawl_stats, stats))
}

/// Aggregates events into `DetailedPaginationStats`, for cached and paginated
/// events alike.
struct EventProcessor<'a> {
    room_id: &'a str,
    user_id: &'a str,
    window_start_ts: Option<i64>,
    window_end_ts: i64,
    /// Deduplication by stable event ID. Events without IDs are rare and may be
    /// double-counted; timestamps are not unique enough to deduplicate on.
    processed_event_ids: HashSet<String>,
    /// All events seen, including those outside the window, so the progress
    /// count grows monotonically.
    progress_events: usize,
    /// In-window reactions as (target event ID, emoji). Back-pagination meets a
    /// reaction before the message it targets, so they are matched after the crawl.
    pending_reactions: Vec<(String, String)>,
}

impl EventProcessor<'_> {
    /// Adds one event to `stats`. Returns true if it is older than the window start.
    fn process(
        &mut self,
        stats: &mut DetailedPaginationStats,
        event: &matrix_sdk::deserialized_responses::TimelineEvent,
    ) -> bool {
        use matrix_sdk::ruma::events::room::{encrypted, message};

        let event_id_str = event.event_id().map(|id| id.to_string());
        if let Some(ref event_id) = event_id_str {
            if !self.processed_event_ids.insert(event_id.clone()) {
                return false;
            }
        }

        // Without a timestamp we cannot bucket or filter
        let Some(ts_millis) = event.timestamp().map(|ts| i64::from(ts.get())) else {
            return false;
        };

        // Track oldest/newest events for metadata (regardless of window)
        if stats.oldest_ts.is_none_or(|old_ts| ts_millis < old_ts) {
            stats.oldest_ts = Some(ts_millis);
            stats.oldest_event_id = event_id_str.clone();
        }
        if stats.newest_ts.is_none_or(|new_ts| ts_millis > new_ts) {
            stats.newest_ts = Some(ts_millis);
            stats.newest_event_id = event_id_str.clone();
        }

        self.progress_events += 1;

        // Skip events outside the window for statistics aggregation
        if self.window_start_ts.is_some_and(|start| ts_millis < start) {
            return true;
        }
        if ts_millis > self.window_end_ts {
            return false;
        }

        stats.total_events += 1;

        let Some(dt) = Local.timestamp_millis_opt(ts_millis).single() else {
            return false;
        };
        let Ok(deserialized) = event.raw().deserialize() else {
            return false;
        };
        let is_user_event = deserialized.sender() == self.user_id;

        match deserialized {
            AnySyncTimelineEvent::MessageLike(msg_event) => {
                // A message is an original `m.room.message`, or an undecryptable
                // event that is neither an edit nor a reaction (their relation
                // stays in clear text).
                let (is_message, is_edit) = match &msg_event {
                    AnySyncMessageLikeEvent::RoomMessage(m) => {
                        let edit = m.as_original().is_some_and(|o| {
                            matches!(
                                o.content.relates_to,
                                Some(message::Relation::Replacement(_))
                            )
                        });
                        (!edit, edit)
                    }
                    AnySyncMessageLikeEvent::RoomEncrypted(e) => {
                        stats.undecrypted += 1;
                        match e.as_original().map(|o| &o.content.relates_to) {
                            Some(Some(encrypted::Relation::Replacement(_))) => (false, true),
                            Some(Some(encrypted::Relation::Annotation(_))) => (false, false),
                            _ => (true, false),
                        }
                    }
                    _ => (false, false),
                };

                if is_message {
                    // The relation stays in clear text, so undecryptable replies count too.
                    if let Some(root) = extract_thread_root(event.raw()) {
                        let thread = stats.threads.entry(root.to_string()).or_default();
                        thread.total += 1;
                        thread.by_user += usize::from(is_user_event);
                    }
                }

                if is_message && is_user_event {
                    stats.user_events += 1;

                    // Temporal bucketing (only for user's messages)
                    let iso_week = dt.iso_week();
                    let day = dt.format("%Y-%m-%d").to_string();
                    *stats.by_year.entry(dt.year().to_string()).or_insert(0) += 1;
                    *stats
                        .by_month
                        .entry(format!("{:02}", dt.month()))
                        .or_insert(0) += 1;
                    *stats
                        .by_week
                        .entry(format!("{}-W{:02}", iso_week.year(), iso_week.week()))
                        .or_insert(0) += 1;
                    *stats
                        .by_weekday
                        .entry(dt.weekday().to_string()) // "Mon" … "Sun"
                        .or_insert(0) += 1;
                    *stats.by_day.entry(day.clone()).or_insert(0) += 1;
                    *stats
                        .by_hour
                        .entry(format!("{:02}", dt.hour()))
                        .or_insert(0) += 1;
                    stats.active_dates.insert(day, true);

                    if event.encryption_info().is_some()
                        || matches!(msg_event, AnySyncMessageLikeEvent::RoomEncrypted(_))
                    {
                        stats.fun.encrypted_messages += 1;
                    }
                    if let AnySyncMessageLikeEvent::RoomMessage(m) = &msg_event {
                        if let Some(original) = m.as_original() {
                            count_message_content(&mut stats.fun, &original.content);
                        }
                    }

                    // Store user's message ID for reaction matching
                    if let Some(event_id) = event_id_str {
                        stats
                            .user_message_ids
                            .insert(event_id, self.room_id.to_owned());
                    }
                } else if is_message {
                    stats.other_messages += 1;
                } else if is_edit && is_user_event {
                    stats.fun.edits += 1;
                } else if let AnySyncMessageLikeEvent::Reaction(r) = msg_event {
                    if let Some(original) = r.as_original() {
                        let relates_to = &original.content.relates_to;
                        if is_user_event {
                            *stats
                                .fun
                                .reactions_given
                                .entry(relates_to.key.clone())
                                .or_insert(0) += 1;
                        }
                        self.pending_reactions
                            .push((relates_to.event_id.to_string(), relates_to.key.clone()));
                    }
                }
            }
            AnySyncTimelineEvent::State(state_event) => {
                if is_user_event
                    && matches!(
                        state_event,
                        matrix_sdk::ruma::events::AnySyncStateEvent::RoomCreate(_)
                    )
                {
                    stats.room_created_by_user = true;
                }
            }
        }

        false
    }

    /// Counts the pending reactions that target the user's messages.
    fn resolve_reactions(self, stats: &mut DetailedPaginationStats) {
        for (target_id, emoji) in self.pending_reactions {
            if stats.user_message_ids.contains_key(&target_id) {
                *stats.reactions_by_emoji.entry(emoji).or_insert(0) += 1;
                *stats.reactions_by_message.entry(target_id).or_insert(0) += 1;
            }
        }
    }
}

/// Counts the kind, length and relation of one of the user's decrypted messages.
fn count_message_content(
    fun: &mut FunCounters,
    content: &matrix_sdk::ruma::events::room::message::RoomMessageEventContent,
) {
    use matrix_sdk::ruma::events::room::message::{
        sanitize::remove_plain_reply_fallback, MessageType, Relation,
    };

    match &content.msgtype {
        MessageType::Text(_) | MessageType::Notice(_) | MessageType::Emote(_) => {
            let chars = remove_plain_reply_fallback(content.body()).chars().count();
            fun.text_messages += 1;
            fun.text_chars += chars;
            fun.longest_message_chars = fun.longest_message_chars.max(chars);
        }
        MessageType::Image(_) => fun.images += 1,
        MessageType::Video(_) => fun.videos += 1,
        MessageType::Audio(_) => fun.audio += 1,
        MessageType::File(_) => fun.files += 1,
        _ => {}
    }
    if let Some(Relation::Reply { .. }) = content.relates_to {
        fun.replies += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::super::types::ThreadReplies;
    use super::*;
    use matrix_sdk::deserialized_responses::TimelineEvent;
    use matrix_sdk::ruma::serde::Raw;
    use serde_json::json;

    const ME: &str = "@me:example.org";

    fn event(
        id: &str,
        sender: &str,
        ts: i64,
        kind: &str,
        content: serde_json::Value,
    ) -> TimelineEvent {
        TimelineEvent::from_plaintext(
            serde_json::from_value::<Raw<_>>(json!({
                "event_id": id,
                "sender": sender,
                "origin_server_ts": ts,
                "type": kind,
                "content": content,
            }))
            .unwrap(),
        )
    }

    fn megolm(relates_to: serde_json::Value) -> serde_json::Value {
        json!({
            "algorithm": "m.megolm.v1.aes-sha2",
            "ciphertext": "AwgA",
            "sender_key": "key",
            "device_id": "DEVICE",
            "session_id": "session",
            "m.relates_to": relates_to,
        })
    }

    #[test]
    fn counts_original_messages_and_reactions_seen_before_their_target() {
        let text = json!({ "msgtype": "m.text", "body": "hi" });
        // Newest first, as back-pagination delivers them.
        let events = [
            event(
                "$react",
                "@bob:example.org",
                3000,
                "m.reaction",
                json!({ "m.relates_to": { "rel_type": "m.annotation", "event_id": "$m1", "key": "👍" } }),
            ),
            event(
                "$edit",
                ME,
                2500,
                "m.room.message",
                json!({
                    "msgtype": "m.text", "body": "* hello",
                    "m.new_content": { "msgtype": "m.text", "body": "hello" },
                    "m.relates_to": { "rel_type": "m.replace", "event_id": "$m1" },
                }),
            ),
            event("$m1", ME, 2000, "m.room.message", text.clone()),
            event(
                "$utd_edit",
                ME,
                1600,
                "m.room.encrypted",
                megolm(json!({ "rel_type": "m.replace", "event_id": "$m1" })),
            ),
            event(
                "$utd_react",
                ME,
                1500,
                "m.room.encrypted",
                megolm(json!({ "rel_type": "m.annotation", "event_id": "$x", "key": "🎉" })),
            ),
            event("$bob", "@bob:example.org", 1200, "m.room.message", text),
            event(
                "$utd",
                ME,
                1000,
                "m.room.encrypted",
                megolm(serde_json::Value::Null),
            ),
        ];

        let mut stats = DetailedPaginationStats::default();
        let mut processor = EventProcessor {
            room_id: "!room:example.org",
            user_id: ME,
            window_start_ts: None,
            window_end_ts: i64::MAX,
            processed_event_ids: HashSet::new(),
            progress_events: 0,
            pending_reactions: Vec::new(),
        };
        for e in &events {
            processor.process(&mut stats, e);
        }
        processor.resolve_reactions(&mut stats);

        assert_eq!(stats.total_events, 7);
        assert_eq!(stats.user_events, 2, "only $m1 and $utd are messages");
        assert_eq!(stats.reactions_by_emoji.get("👍"), Some(&1));
        assert_eq!(stats.reactions_by_message.get("$m1"), Some(&1));
        assert_eq!(stats.other_messages, 1);
        assert_eq!(stats.fun.edits, 2, "clear and encrypted edits");
        assert_eq!(stats.fun.encrypted_messages, 1);
        assert!(stats.fun.reactions_given.is_empty(), "👍 is Bob's");
    }

    #[test]
    fn counts_fun_details_of_the_users_messages() {
        let events = [
            event(
                "$reply",
                ME,
                5000,
                "m.room.message",
                json!({
                    "msgtype": "m.text",
                    "body": "> <@bob:example.org> hi\n\nhello 👋",
                    "m.relates_to": { "m.in_reply_to": { "event_id": "$bob" } },
                }),
            ),
            event(
                "$thread",
                ME,
                4000,
                "m.room.message",
                json!({
                    "msgtype": "m.emote",
                    "body": "waves",
                    "m.relates_to": { "rel_type": "m.thread", "event_id": "$bob", "is_falling_back": true },
                }),
            ),
            event(
                "$img",
                ME,
                3000,
                "m.room.message",
                json!({ "msgtype": "m.image", "body": "cat.png", "url": "mxc://example.org/cat" }),
            ),
            event(
                "$react",
                ME,
                2000,
                "m.reaction",
                json!({ "m.relates_to": { "rel_type": "m.annotation", "event_id": "$bob", "key": "🎉" } }),
            ),
            event(
                "$bob",
                "@bob:example.org",
                1000,
                "m.room.message",
                json!({ "msgtype": "m.text", "body": "hi" }),
            ),
        ];

        let mut stats = DetailedPaginationStats::default();
        let mut processor = EventProcessor {
            room_id: "!room:example.org",
            user_id: ME,
            window_start_ts: None,
            window_end_ts: i64::MAX,
            processed_event_ids: HashSet::new(),
            progress_events: 0,
            pending_reactions: Vec::new(),
        };
        for e in &events {
            processor.process(&mut stats, e);
        }

        let fun = &stats.fun;
        assert_eq!(stats.user_events, 3);
        assert_eq!(fun.text_messages, 2);
        assert_eq!(fun.longest_message_chars, 7, "reply fallback stripped");
        assert_eq!(fun.text_chars, 12);
        assert_eq!(fun.replies, 1);
        assert_eq!(fun.images, 1);
        assert_eq!(fun.encrypted_messages, 0);
        assert_eq!(fun.reactions_given.get("🎉"), Some(&1));
        assert_eq!(stats.other_messages, 1);
    }

    #[test]
    fn counts_thread_replies_by_root() {
        let thread = |root: &str| json!({ "rel_type": "m.thread", "event_id": root });
        let events = [
            event(
                "$edit",
                ME,
                6000,
                "m.room.message",
                json!({
                    "msgtype": "m.text", "body": "* fixed",
                    "m.new_content": { "msgtype": "m.text", "body": "fixed" },
                    "m.relates_to": { "rel_type": "m.replace", "event_id": "$r1" },
                }),
            ),
            event(
                "$react",
                "@bob:example.org",
                5500,
                "m.reaction",
                json!({ "m.relates_to": { "rel_type": "m.annotation", "event_id": "$r1", "key": "👍" } }),
            ),
            event("$r3", ME, 5000, "m.room.encrypted", megolm(thread("$old"))),
            event(
                "$r2",
                "@bob:example.org",
                4000,
                "m.room.message",
                json!({ "msgtype": "m.text", "body": "yes", "m.relates_to": thread("$root") }),
            ),
            event(
                "$r1",
                ME,
                3000,
                "m.room.message",
                json!({ "msgtype": "m.text", "body": "so?", "m.relates_to": thread("$root") }),
            ),
            event(
                "$root",
                ME,
                2000,
                "m.room.message",
                json!({ "msgtype": "m.text", "body": "question" }),
            ),
        ];

        let mut stats = DetailedPaginationStats::default();
        let mut processor = EventProcessor {
            room_id: "!room:example.org",
            user_id: ME,
            window_start_ts: None,
            window_end_ts: i64::MAX,
            processed_event_ids: HashSet::new(),
            progress_events: 0,
            pending_reactions: Vec::new(),
        };
        for e in &events {
            processor.process(&mut stats, e);
        }

        let replies = |total, by_user| ThreadReplies { total, by_user };
        assert_eq!(
            stats.threads.len(),
            2,
            "edits and reactions are not replies"
        );
        assert_eq!(stats.threads.get("$root"), Some(&replies(2, 1)));
        assert_eq!(
            stats.threads.get("$old"),
            Some(&replies(1, 1)),
            "undecryptable reply"
        );
        assert_eq!(stats.user_events, 3);
    }
}
