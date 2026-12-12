//! Joined members and room versions of the account's rooms, for the
//! federation stats. Spaces are read by `crawl::spaces`.
//!
//! Each room's joined user IDs are kept as a snapshot in the room cache's
//! encrypted custom values (`RoomCache::get_snapshot`), valid at the room's
//! latest event. Missing snapshots are read before the message crawl
//! (`fetch_missing`). A later crawl reuses it when the room has no new event,
//! updates it from the membership events its pagination read, or, when those
//! do not reach back to the snapshot, reads the list again with one
//! `GET /rooms/{id}/joined_members` (read-only; servers answer it from the
//! room's current state, far faster than `/members` on big rooms).
//! `Room::members()` is not used: it makes the SDK track every member's devices.
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::{Mutex, PoisonError};

use anyhow::Result;
use futures_util::StreamExt;
use matrix_sdk::ruma::api::client::membership::joined_members;
use matrix_sdk::ruma::events::space::child::SpaceChildEventContent;
use matrix_sdk::Client;
use serde::{Deserialize, Serialize};

use super::room_cache::RoomCache;
use super::types::{DetailedPaginationStats, MemberChange};
use super::MAX_CONCURRENCY;
use crate::sdk::SdkResultExt;

/// One joined room's members today and the membership changes read by the crawl.
#[derive(Debug, Default, Clone)]
pub struct RoomMembers {
    pub room_id: String,
    /// Joined user IDs today, the account included.
    pub joined: BTreeSet<String>,
    /// The crawl's `member_changes`, newest first; empty when not crawled.
    pub changes: Vec<MemberChange>,
    /// `changes` cover every membership event from the window start on, so
    /// `joined` can be rewound to any time in the window.
    pub rewindable: bool,
    /// `room_version` of the create event, `"1"` when absent.
    pub version: String,
}

#[derive(Debug, Default, Clone)]
pub struct SpaceInfo {
    pub room_id: String,
    pub name: String,
    /// Room IDs of its `m.space.child` events.
    pub children: Vec<String>,
    /// When the account last joined the space within the window; `None` when
    /// it joined before, or the space's crawl did not cover the window.
    pub joined_ts: Option<i64>,
}

#[derive(Debug, Default)]
pub struct Network {
    /// Sorted by room ID. Rooms whose member list could not be read are left out.
    pub rooms: Vec<RoomMembers>,
    /// Every joined non-space room passed to `load_network`, sorted.
    pub room_ids: Vec<String>,
    /// Joined spaces (`spaces::load_spaces`), sorted by room ID.
    pub spaces: Vec<SpaceInfo>,
    /// When the member lists were read.
    pub now_ms: i64,
}

/// A room's joined user IDs, as of its latest event.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Snapshot {
    pub valid_at_ts: i64,
    pub latest_event_id: String,
    pub joined: BTreeSet<String>,
}

#[derive(Debug, PartialEq)]
pub enum SnapshotPlan {
    /// The room has no new event since the snapshot.
    Reuse,
    /// The snapshot with the crawl's membership changes applied.
    Update(BTreeSet<String>),
    /// Read the member list from the homeserver.
    Fetch,
}

/// How to get a room's joined members: `latest` is the room's latest event
/// `(id, ts)` from discovery, `crawled` its aggregates from this crawl
/// (paginated or from the room cache).
pub fn plan_snapshot(
    snapshot: Option<&Snapshot>,
    latest: Option<&(String, i64)>,
    crawled: Option<&DetailedPaginationStats>,
    window_start_ts: Option<i64>,
) -> SnapshotPlan {
    let Some(snapshot) = snapshot else {
        return SnapshotPlan::Fetch;
    };
    if latest.is_some_and(|(id, _)| *id == snapshot.latest_event_id) {
        return SnapshotPlan::Reuse;
    }
    let Some(crawled) = crawled else {
        return SnapshotPlan::Fetch;
    };
    let valid_at = snapshot.valid_at_ts;
    // Changes are recorded from the window start only, and down to oldest_ts.
    let covered = window_start_ts.is_none_or(|s| valid_at >= s)
        && (crawled.fully_crawled || crawled.oldest_ts.is_some_and(|o| o <= valid_at));
    if !covered {
        return SnapshotPlan::Fetch;
    }
    let mut joined = snapshot.joined.clone();
    for change in crawled.member_changes.iter().rev() {
        if change.ts <= valid_at {
            continue;
        }
        if change.after {
            joined.insert(change.user_id.clone());
        } else {
            joined.remove(&change.user_id);
        }
    }
    SnapshotPlan::Update(joined)
}

/// Whether today's members can be rewound to the window start: the crawl read
/// every membership event from then on, or the room has none since.
pub fn rewindable(
    crawled: Option<&DetailedPaginationStats>,
    latest_ts: Option<i64>,
    window_start_ts: Option<i64>,
) -> bool {
    match (crawled, window_start_ts) {
        (None, Some(start)) => latest_ts.is_some_and(|ts| ts < start),
        (None, None) => false,
        (Some(crawled), start) => {
            crawled.fully_crawled
                || matches!((crawled.oldest_ts, start), (Some(o), Some(s)) if o < s)
        }
    }
}

/// Room IDs with no stored member list (`false`), in order.
/// Progress of a member-list step for `on_progress(done, total, reading)`:
/// `reading` holds the room IDs whose list is being fetched now.
struct Tracker<F> {
    total: usize,
    state: Mutex<(usize, Vec<String>)>,
    on_progress: F,
}

impl<F: Fn(usize, usize, &[String])> Tracker<F> {
    fn new(total: usize, on_progress: F) -> Self {
        on_progress(0, total, &[]);
        Tracker {
            total,
            state: Mutex::new((0, Vec::new())),
            on_progress,
        }
    }

    fn update(&self, change: impl FnOnce(&mut (usize, Vec<String>))) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        change(&mut state);
        (self.on_progress)(state.0, self.total, &state.1);
    }

    /// Runs `fetch_joined` for the room, listed in `reading` meanwhile.
    async fn fetch(&self, client: &Client, room: &matrix_sdk::Room) -> Result<BTreeSet<String>> {
        self.reading(room.room_id().as_str(), fetch_joined(client, room))
            .await
    }

    async fn reading<T>(&self, room_id: &str, work: impl std::future::Future<Output = T>) -> T {
        self.update(|(_, reading)| reading.push(room_id.to_owned()));
        let out = work.await;
        self.update(|(_, reading)| reading.retain(|id| id != room_id));
        out
    }

    fn done(&self) {
        self.update(|(done, _)| *done += 1);
    }
}

fn missing(snapshots: &[(String, bool)]) -> Vec<String> {
    snapshots
        .iter()
        .filter(|(_, stored)| !stored)
        .map(|(room_id, _)| room_id.clone())
        .collect()
}

/// Reads and stores the member list of the `rooms` that have none yet,
/// anchored at their latest event, so `load_network` reuses it. Runs before
/// the message crawl. A room with no known latest event is left to
/// `load_network`, which anchors it at its own time. A failed read is logged
/// and skipped. `on_progress(done, total, reading)` gets `(0, total, [])`
/// first, then each start and end of a read; never called when no list is
/// missing.
pub async fn fetch_missing(
    client: &Client,
    cache: &RoomCache,
    rooms: &[matrix_sdk::Room],
    latest: &HashMap<String, (String, i64)>,
    on_progress: impl Fn(usize, usize, &[String]),
) {
    let mut snapshots = Vec::new();
    for room in rooms {
        let room_id = room.room_id().as_str();
        if latest.contains_key(room_id) {
            let stored = cache.get_snapshot(room_id).await.is_some();
            snapshots.push((room_id.to_owned(), stored));
        }
    }
    let missing: HashSet<String> = missing(&snapshots).into_iter().collect();
    let total = missing.len();
    if total == 0 {
        return;
    }
    let tracker = Tracker::new(total, on_progress);
    let tracker = &tracker;
    let now_ms = chrono::Utc::now().timestamp_millis();
    futures_util::stream::iter(rooms)
        .filter(|room| std::future::ready(missing.contains(room.room_id().as_str())))
        .map(|room| async move {
            let room_id = room.room_id().to_string();
            match tracker.fetch(client, room).await {
                Ok(joined) => {
                    store_snapshot(cache, &room_id, latest.get(&room_id), now_ms, joined).await
                }
                Err(e) => tracing::warn!("Failed to read the member list of {room_id}: {e:#}"),
            }
            tracker.done();
        })
        .buffer_unordered(MAX_CONCURRENCY)
        .for_each(|()| std::future::ready(()))
        .await;
}

/// Members and version of `rooms` (joined, no spaces); `spaces` is left
/// empty for the caller to fill. Reads the
/// member list of a room only when its snapshot cannot be reused or updated.
/// `on_progress(done, total, reading)` as for `fetch_missing`.
pub async fn load_network(
    client: &Client,
    cache: &RoomCache,
    rooms: &[matrix_sdk::Room],
    latest: &HashMap<String, (String, i64)>,
    crawled: &HashMap<String, &DetailedPaginationStats>,
    window_start_ts: Option<i64>,
    on_progress: impl Fn(usize, usize, &[String]),
) -> Network {
    let now_ms = chrono::Utc::now().timestamp_millis();
    let tracker = Tracker::new(rooms.len(), on_progress);
    let tracker = &tracker;
    let mut members: Vec<RoomMembers> = futures_util::stream::iter(rooms)
        .map(|room| async move {
            let room_id = room.room_id().as_str();
            let members = room_members(
                client,
                tracker,
                cache,
                room,
                latest.get(room_id),
                crawled.get(room_id).copied(),
                window_start_ts,
                now_ms,
            )
            .await;
            tracker.done();
            members
        })
        .buffer_unordered(MAX_CONCURRENCY)
        .filter_map(std::future::ready)
        .collect()
        .await;
    members.sort_by(|a, b| a.room_id.cmp(&b.room_id));

    let mut room_ids: Vec<String> = rooms.iter().map(|r| r.room_id().to_string()).collect();
    room_ids.sort();

    Network {
        rooms: members,
        room_ids,
        spaces: Vec::new(),
        now_ms,
    }
}

#[allow(clippy::too_many_arguments)]
async fn room_members<F: Fn(usize, usize, &[String])>(
    client: &Client,
    tracker: &Tracker<F>,
    cache: &RoomCache,
    room: &matrix_sdk::Room,
    latest: Option<&(String, i64)>,
    crawled: Option<&DetailedPaginationStats>,
    window_start_ts: Option<i64>,
    now_ms: i64,
) -> Option<RoomMembers> {
    let room_id = room.room_id().to_string();
    let snapshot = cache.get_snapshot(&room_id).await;
    let joined = match plan_snapshot(snapshot.as_ref(), latest, crawled, window_start_ts) {
        SnapshotPlan::Reuse => Ok(snapshot.map(|s| s.joined).unwrap_or_default()),
        plan => {
            let joined = match plan {
                SnapshotPlan::Update(joined) => Ok(joined),
                _ => tracker.fetch(client, room).await,
            };
            if let Ok(joined) = &joined {
                store_snapshot(cache, &room_id, latest, now_ms, joined.clone()).await;
            }
            joined
        }
    };
    let version = room
        .version()
        .map_or_else(|| "1".to_owned(), |v| v.to_string());
    room_entry(
        room_id,
        joined,
        crawled,
        latest.map(|(_, ts)| *ts),
        window_start_ts,
        version,
    )
}

/// Stores `joined` as the room's snapshot, valid at its `latest` event.
async fn store_snapshot(
    cache: &RoomCache,
    room_id: &str,
    latest: Option<&(String, i64)>,
    now_ms: i64,
    joined: BTreeSet<String>,
) {
    // ponytail: a room with no known latest event is anchored at now.
    let (latest_event_id, valid_at_ts) =
        latest.map_or((String::new(), now_ms), |(id, ts)| (id.clone(), *ts));
    let snapshot = Snapshot {
        valid_at_ts,
        latest_event_id,
        joined,
    };
    if let Err(e) = cache.put_snapshot(room_id, &snapshot).await {
        tracing::warn!("Failed to store the member list of {room_id}: {e:#}");
    }
}

/// The room's entry in `Network`; a room whose member list could not be read
/// is left out.
fn room_entry(
    room_id: String,
    joined: Result<BTreeSet<String>>,
    crawled: Option<&DetailedPaginationStats>,
    latest_ts: Option<i64>,
    window_start_ts: Option<i64>,
    version: String,
) -> Option<RoomMembers> {
    let joined = match joined {
        Ok(joined) => joined,
        Err(e) => {
            tracing::warn!("Failed to read the member list of {room_id}: {e:#}");
            return None;
        }
    };
    Some(RoomMembers {
        rewindable: rewindable(crawled, latest_ts, window_start_ts),
        changes: crawled
            .map(|c| c.member_changes.clone())
            .unwrap_or_default(),
        room_id,
        joined,
        version,
    })
}

/// Joined user IDs from `GET /rooms/{id}/joined_members`.
async fn fetch_joined(client: &Client, room: &matrix_sdk::Room) -> Result<BTreeSet<String>> {
    let request = joined_members::v3::Request::new(room.room_id().to_owned());
    let response = client.send(request).await.anyhow()?;
    Ok(response.joined.into_keys().map(String::from).collect())
}

/// Room IDs of the space's `m.space.child` events with a non-empty `via`
/// (an empty one removes the child).
pub(super) async fn space_children(space: &matrix_sdk::Room) -> Vec<String> {
    let Ok(events) = space
        .get_state_events_static::<SpaceChildEventContent>()
        .await
    else {
        return Vec::new();
    };
    let mut children: Vec<String> = events
        .into_iter()
        .filter_map(|raw| raw.deserialize().ok())
        .filter_map(|event| {
            let via = match &event {
                matrix_sdk::deserialized_responses::SyncOrStrippedState::Sync(e) => {
                    e.as_original().map(|o| !o.content.via.is_empty())
                }
                matrix_sdk::deserialized_responses::SyncOrStrippedState::Stripped(e) => {
                    e.content.via.as_ref().map(|v| !v.is_empty())
                }
            };
            via.unwrap_or(false).then(|| event.state_key().to_string())
        })
        .collect();
    children.sort();
    children
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn tracker_lists_rooms_while_read() {
        let calls = std::sync::Mutex::new(Vec::new());
        let tracker = super::Tracker::new(2, |done, total, reading: &[String]| {
            calls.lock().unwrap().push((done, total, reading.to_vec()));
        });
        let out = tracker.reading("!a", async { 7 }).await;
        tracker.done();
        assert_eq!(out, 7);
        let calls = calls.into_inner().unwrap();
        assert_eq!(
            calls,
            vec![
                (0, 2, vec![]),
                (0, 2, vec!["!a".to_owned()]),
                (0, 2, vec![]),
                (1, 2, vec![]),
            ]
        );
    }

    use super::*;

    fn set(ids: &[&str]) -> BTreeSet<String> {
        ids.iter().map(|s| s.to_string()).collect()
    }

    fn change(ts: i64, user_id: &str, before: bool, after: bool) -> MemberChange {
        MemberChange {
            ts,
            user_id: user_id.to_owned(),
            before,
            after,
        }
    }

    fn snapshot() -> Snapshot {
        Snapshot {
            valid_at_ts: 500,
            latest_event_id: "$e5".to_owned(),
            joined: set(&["@a", "@b"]),
        }
    }

    fn crawled(oldest_ts: i64) -> DetailedPaginationStats {
        DetailedPaginationStats {
            fully_crawled: false,
            oldest_ts: Some(oldest_ts),
            member_changes: vec![
                change(800, "@c", false, true),
                change(600, "@b", true, false),
                change(300, "@d", false, true),
            ],
            ..Default::default()
        }
    }

    #[test]
    fn snapshot_reused_when_latest_unchanged() {
        let snap = Snapshot {
            latest_event_id: "$e9".to_owned(),
            ..snapshot()
        };
        let latest = ("$e9".to_owned(), 900);
        assert_eq!(
            plan_snapshot(Some(&snap), Some(&latest), None, Some(100)),
            SnapshotPlan::Reuse
        );
    }

    #[test]
    fn snapshot_updated_from_changes() {
        let latest = ("$e9".to_owned(), 900);
        assert_eq!(
            plan_snapshot(
                Some(&snapshot()),
                Some(&latest),
                Some(&crawled(400)),
                Some(100)
            ),
            SnapshotPlan::Update(set(&["@a", "@c"]))
        );
    }

    #[test]
    fn snapshot_fetched_when_not_covered() {
        let latest = ("$e9".to_owned(), 900);
        let snap = snapshot();
        assert_eq!(
            plan_snapshot(Some(&snap), Some(&latest), Some(&crawled(700)), Some(100)),
            SnapshotPlan::Fetch,
            "pagination stopped after the snapshot"
        );
        assert_eq!(
            plan_snapshot(Some(&snap), Some(&latest), Some(&crawled(400)), Some(600)),
            SnapshotPlan::Fetch,
            "window starts after the snapshot"
        );
        assert_eq!(
            plan_snapshot(None, Some(&latest), Some(&crawled(400)), Some(100)),
            SnapshotPlan::Fetch,
            "no snapshot"
        );
        assert_eq!(
            plan_snapshot(Some(&snap), Some(&latest), None, Some(100)),
            SnapshotPlan::Fetch,
            "not crawled, latest changed"
        );
    }

    #[test]
    fn rewindable_rules() {
        assert!(rewindable(None, Some(50), Some(100)), "quiet since start");
        let mut fully = crawled(400);
        fully.fully_crawled = true;
        assert!(
            rewindable(Some(&fully), Some(900), Some(100)),
            "fully crawled"
        );
        assert!(
            !rewindable(Some(&crawled(150)), Some(900), Some(100)),
            "stopped inside the window"
        );
        assert!(
            !rewindable(Some(&crawled(50)), Some(900), None),
            "life needs the room creation"
        );
    }

    #[test]
    fn missing_rooms_listed() {
        let snapshots = [
            ("!a".to_owned(), true),
            ("!b".to_owned(), false),
            ("!c".to_owned(), true),
            ("!d".to_owned(), false),
        ];
        assert_eq!(missing(&snapshots), vec!["!b", "!d"]);
        assert!(missing(&[]).is_empty());
    }

    #[test]
    fn fetch_failure_leaves_room_out() {
        let entry = |joined| {
            room_entry(
                "!r".to_owned(),
                joined,
                None,
                Some(50),
                Some(100),
                "10".to_owned(),
            )
        };
        assert!(entry(Err(anyhow::anyhow!("403 Forbidden"))).is_none());
        let ok = entry(Ok(set(&["@a"]))).unwrap();
        assert_eq!(ok.joined, set(&["@a"]));
        assert!(ok.rewindable);
        assert_eq!(ok.version, "10");
    }
}
