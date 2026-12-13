//! Per-room aggregates of a window, kept between crawls in the SDK's state
//! store (custom values: SQLite on the CLI, IndexedDB on the web).
//!
//! A later crawl of the same window takes a room's aggregates from here,
//! without reading the room, when the room's latest event (from discovery) is
//! the one recorded with them. Only complete aggregates are kept: the crawl
//! reached the window start or the room creation, and every in-window event
//! decrypted. Entries are derived data, encrypted with the store passphrase
//! (the SQLite store does not encrypt custom values), and dropped when
//! `VERSION`, the stats schema or the local UTC offset changes. `my reset` and
//! the web logout delete the state store, hence the cache.
//!
//! It also keeps each room's member snapshot (`crawl::members`), keyed by
//! room only, in the same encrypted custom values.
use anyhow::Result;
use matrix_sdk::Client;
use matrix_sdk_store_encryption::StoreCipher;
use serde::{Deserialize, Serialize};

use super::members::Snapshot;
use super::types::DetailedPaginationStats;
use crate::sdk::SdkResultExt;

/// Bump when the aggregation changes without a stats schema change.
const VERSION: u32 = 6;

/// Bump when `members::Snapshot` changes.
const SNAPSHOT_VERSION: u32 = 1;

/// Custom value holding this cache's cipher, encrypted with the passphrase.
const CIPHER_KEY: &[u8] = b"my.room_cache.cipher";

#[derive(Serialize, Deserialize)]
struct Entry<S> {
    version: u32,
    schema_version: i32,
    /// Buckets (day, hour, …) are in local time.
    // ponytail: the current offset stands for the time zone; a DST change only costs a re-read.
    utc_offset: i32,
    latest_event_id: String,
    stats: S,
}

#[derive(Serialize, Deserialize)]
struct SnapshotEntry<S> {
    version: u32,
    snapshot: S,
}

pub struct RoomCache {
    client: Client,
    cipher: StoreCipher,
    window: String,
    utc_offset: i32,
}

impl RoomCache {
    /// The cache of `window_key` (`WindowScope::key`) in `client`'s state store.
    pub async fn open(client: &Client, passphrase: &str, window_key: &str) -> Result<Self> {
        let store = client.state_store();
        let saved = store.get_custom_value(CIPHER_KEY).await.anyhow()?;
        // An unreadable cipher only loses the entries: they no longer decrypt.
        let cipher = match saved
            .and_then(|s| StoreCipher::import_with_key(passphrase.as_bytes(), &s).ok())
        {
            Some(cipher) => cipher,
            None => {
                let cipher = StoreCipher::new().anyhow()?;
                let export = cipher.export_with_key(passphrase.as_bytes()).anyhow()?;
                store.set_custom_value(CIPHER_KEY, export).await.anyhow()?;
                cipher
            }
        };
        Ok(Self {
            client: client.clone(),
            cipher,
            window: window_key.to_owned(),
            utc_offset: utc_offset(),
        })
    }

    fn key(&self, room_id: &str) -> Vec<u8> {
        format!("my.room_cache.{}.{}", self.window, room_id).into_bytes()
    }

    /// The room's aggregates, if they were stored with `latest_event_id`.
    pub async fn get(
        &self,
        room_id: &str,
        latest_event_id: &str,
    ) -> Option<DetailedPaginationStats> {
        let store = self.client.state_store();
        let key = self.key(room_id);
        let bytes = store.get_custom_value(&key).await.ok()??;
        match self
            .cipher
            .decrypt_value::<Entry<DetailedPaginationStats>>(&bytes)
        {
            Ok(entry) if self.is_current(&entry) => {
                (entry.latest_event_id == latest_event_id).then_some(entry.stats)
            }
            // Stale format or undecryptable: drop it.
            _ => {
                let _ = store.remove_custom_value(&key).await;
                None
            }
        }
    }

    /// Stores the room's aggregates, recorded with its latest event.
    pub async fn put(
        &self,
        room_id: &str,
        latest_event_id: &str,
        stats: &DetailedPaginationStats,
    ) -> Result<()> {
        let entry = Entry {
            version: VERSION,
            schema_version: crate::stats::SCHEMA_VERSION,
            utc_offset: self.utc_offset,
            latest_event_id: latest_event_id.to_owned(),
            stats,
        };
        let bytes = self.cipher.encrypt_value(&entry).anyhow()?;
        self.client
            .state_store()
            .set_custom_value_no_read(&self.key(room_id), bytes)
            .await
            .anyhow()
    }

    /// Member snapshots are kept per room, across windows.
    fn snapshot_key(room_id: &str) -> Vec<u8> {
        format!("my.members.{room_id}").into_bytes()
    }

    /// The room's member snapshot (`crawl::members`).
    pub async fn get_snapshot(&self, room_id: &str) -> Option<Snapshot> {
        let store = self.client.state_store();
        let key = Self::snapshot_key(room_id);
        let bytes = store.get_custom_value(&key).await.ok()??;
        match self.cipher.decrypt_value::<SnapshotEntry<Snapshot>>(&bytes) {
            Ok(entry) if entry.version == SNAPSHOT_VERSION => Some(entry.snapshot),
            // Stale format or undecryptable: drop it.
            _ => {
                let _ = store.remove_custom_value(&key).await;
                None
            }
        }
    }

    pub async fn put_snapshot(&self, room_id: &str, snapshot: &Snapshot) -> Result<()> {
        let entry = SnapshotEntry {
            version: SNAPSHOT_VERSION,
            snapshot,
        };
        let bytes = self.cipher.encrypt_value(&entry).anyhow()?;
        self.client
            .state_store()
            .set_custom_value_no_read(&Self::snapshot_key(room_id), bytes)
            .await
            .anyhow()
    }

    fn is_current<S>(&self, entry: &Entry<S>) -> bool {
        entry.version == VERSION
            && entry.schema_version == crate::stats::SCHEMA_VERSION
            && entry.utc_offset == self.utc_offset
    }
}

/// Whether a room crawl's aggregates cover the whole window: it reached the
/// window start or the room creation, and every in-window event decrypted.
pub fn is_complete(stats: &DetailedPaginationStats, window_start_ts: Option<i64>) -> bool {
    let reached_start = match (window_start_ts, stats.oldest_ts) {
        (Some(start), Some(oldest)) => oldest < start,
        _ => false,
    };
    (stats.fully_crawled || reached_start) && stats.undecrypted == 0
}

fn utc_offset() -> i32 {
    chrono::Local::now().offset().local_minus_utc()
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use super::*;
    use crate::commands::crawl::members::Network;
    use crate::commands::crawl::stats_builder::{build_stats, RoomStatsInput};
    use crate::commands::crawl::types::{MemberChange, ThreadReplies};
    use crate::commands::crawl::RoomType;
    use crate::window::WindowScope;
    use std::collections::HashMap;

    /// A room with every kind of aggregate set.
    fn room(seed: i32) -> DetailedPaginationStats {
        let s = |k: &str| k.to_string();
        let mut stats = DetailedPaginationStats {
            fully_crawled: true,
            oldest_event_id: Some(format!("$old{seed}")),
            oldest_ts: Some(1_735_000_000_000 + i64::from(seed)),
            newest_event_id: Some(format!("$new{seed}")),
            newest_ts: Some(1_740_000_000_000 + i64::from(seed)),
            total_events: 40 + seed as usize,
            user_events: 10 + seed as usize,
            by_year: HashMap::from([(s("2025"), 10 + seed)]),
            by_month: HashMap::from([(s("01"), 4), (s("02"), 6 + seed)]),
            by_week: HashMap::from([(s("2025-W03"), 10 + seed)]),
            by_weekday: HashMap::from([(s("3"), 10 + seed)]),
            by_day: HashMap::from([(format!("2025-01-{:02}", 10 + seed), 10 + seed)]),
            by_hour: HashMap::from([(s("09"), 3), (s("21"), 7 + seed)]),
            user_message_ids: HashMap::from([(format!("$m{seed}"), format!("!r{seed}"))]),
            reactions_by_emoji: HashMap::from([(s("👍"), 2 + seed)]),
            reactions_by_message: HashMap::from([(format!("$m{seed}"), 2 + seed)]),
            room_created_by_user: seed % 2 == 0,
            active_dates: HashMap::from([(format!("2025-01-{:02}", 10 + seed), true)]),
            other_messages: 7,
            threads: HashMap::from([(
                format!("$m{seed}"),
                ThreadReplies {
                    total: 3,
                    by_user: 1,
                },
            )]),
            member_changes: vec![MemberChange {
                ts: 1_738_000_000_000 + i64::from(seed),
                user_id: format!("@u{seed}:example.org"),
                before: false,
                after: true,
            }],
            writers: HashMap::from([(format!("@u{seed}:example.org"), s("2025-01"))]),
            received_by_server: HashMap::from([(s("example.org"), 5 + seed)]),
            ..Default::default()
        };
        stats.fun.text_messages = 9;
        stats.fun.text_chars = 120 + seed as usize;
        stats.fun.longest_message_chars = 40;
        stats.fun.replies = 2;
        stats.fun.reactions_given = HashMap::from([(s("🎉"), 1)]);
        stats.fun.removed_own = 1 + seed;
        stats.fun.removed_others = 1;
        stats
    }

    fn inputs(rooms: Vec<DetailedPaginationStats>) -> Vec<RoomStatsInput> {
        rooms
            .into_iter()
            .enumerate()
            .map(|(i, stats)| RoomStatsInput {
                room_id: format!("!r{i}:example.org"),
                room_name: Some(format!("Room {i}")),
                room_type: [RoomType::Dm, RoomType::Public, RoomType::Private][i % 3],
                opened: None,
                stats,
            })
            .collect()
    }

    fn stats_json(rooms: Vec<DetailedPaginationStats>) -> serde_json::Value {
        let scope = WindowScope::parse("2025").unwrap();
        let stats = build_stats(
            inputs(rooms),
            "@me:example.org",
            None,
            None,
            &scope,
            5,
            &Network::default(),
        )
        .unwrap();
        serde_json::to_value(stats).unwrap()
    }

    async fn client() -> Client {
        Client::builder()
            .homeserver_url("http://localhost:1")
            .build()
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn cached_and_fresh_rooms_give_the_stats_of_a_full_recompute() {
        let client = client().await;
        let cache = RoomCache::open(&client, "passphrase", "2025")
            .await
            .unwrap();
        for seed in 0..2 {
            cache
                .put(&format!("!r{seed}"), "$latest", &room(seed))
                .await
                .unwrap();
        }
        // A later crawl: rooms 0 and 1 from the cache, room 2 read again.
        let reopened = RoomCache::open(&client, "passphrase", "2025")
            .await
            .unwrap();
        let mut merged = Vec::new();
        for seed in 0..2 {
            merged.push(reopened.get(&format!("!r{seed}"), "$latest").await.unwrap());
        }
        // The stats below do not cover every field: check those round trips directly.
        let fresh = room(0);
        assert_eq!(merged[0].member_changes, fresh.member_changes);
        assert_eq!(merged[0].writers, fresh.writers);
        assert_eq!(merged[0].received_by_server, fresh.received_by_server);
        assert_eq!(merged[0].fun, fresh.fun);
        merged.push(room(2));

        assert_eq!(stats_json(merged), stats_json((0..3).map(room).collect()));
    }

    #[tokio::test]
    async fn misses_on_new_events_other_windows_and_stale_entries() {
        let client = client().await;
        let cache = RoomCache::open(&client, "passphrase", "2025")
            .await
            .unwrap();
        cache.put("!r", "$latest", &room(0)).await.unwrap();

        assert!(cache.get("!r", "$newer").await.is_none(), "new event");
        let other = RoomCache::open(&client, "passphrase", "2024")
            .await
            .unwrap();
        assert!(other.get("!r", "$latest").await.is_none(), "other window");

        let mut moved = RoomCache::open(&client, "passphrase", "2025")
            .await
            .unwrap();
        moved.utc_offset += 3600;
        assert!(moved.get("!r", "$latest").await.is_none(), "time zone");
        assert!(
            cache.get("!r", "$latest").await.is_none(),
            "a stale entry is dropped"
        );
    }

    #[tokio::test]
    async fn entries_are_encrypted() {
        let client = client().await;
        let cache = RoomCache::open(&client, "passphrase", "2025")
            .await
            .unwrap();
        cache.put("!r", "$latest", &room(0)).await.unwrap();
        let raw = client
            .state_store()
            .get_custom_value(&cache.key("!r"))
            .await
            .unwrap()
            .unwrap();
        assert!(!String::from_utf8_lossy(&raw).contains("$latest"));
    }

    #[tokio::test]
    async fn member_snapshots_round_trip_across_windows_encrypted() {
        let client = client().await;
        let cache = RoomCache::open(&client, "passphrase", "2025")
            .await
            .unwrap();
        let snapshot = Snapshot {
            valid_at_ts: 500,
            latest_event_id: "$latest".to_owned(),
            joined: ["@a:example.org".to_owned()].into(),
        };
        cache.put_snapshot("!r", &snapshot).await.unwrap();

        let other = RoomCache::open(&client, "passphrase", "2024")
            .await
            .unwrap();
        assert_eq!(other.get_snapshot("!r").await, Some(snapshot));
        assert_eq!(other.get_snapshot("!other").await, None);
        let raw = client
            .state_store()
            .get_custom_value(&RoomCache::snapshot_key("!r"))
            .await
            .unwrap()
            .unwrap();
        assert!(!String::from_utf8_lossy(&raw).contains("@a:example.org"));
    }

    #[test]
    fn complete_needs_the_window_start_and_no_undecrypted_event() {
        let mut stats = DetailedPaginationStats {
            oldest_ts: Some(1_000),
            ..Default::default()
        };
        assert!(is_complete(&stats, Some(2_000)), "reached window start");
        assert!(!is_complete(&stats, Some(500)), "stopped inside the window");
        assert!(!is_complete(&stats, None), "life needs the room creation");
        stats.fully_crawled = true;
        assert!(is_complete(&stats, None));
        stats.undecrypted = 1;
        assert!(!is_complete(&stats, Some(2_000)));
    }
}
