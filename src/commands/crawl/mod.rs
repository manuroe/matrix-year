/// Matrix event crawling module.
///
/// Crawls user-sent messages from Matrix homeserver and stores them in the SDK database.
///
/// # Architecture
///
/// The module is organized into focused submodules:
/// - **types**: Data structures for room metadata and statistics
/// - **decision**: Core logic for determining which rooms to crawl
/// - **discovery**: Room list sync via sliding sync
/// - **pagination**: Event backward pagination and aggregation
/// - **progress**: Progress reporting and UI
/// - **room_cache**: Per-room aggregates of a window, kept between crawls
/// - **members**: Member snapshots and room versions
/// - **spaces**: Joined spaces and when the account joined them
///
/// The web app (web/) shares the room-level crawl (`discovery`, `crawl_room`,
/// `room_cache`, `members`, `spaces`, `stats_builder`); the account loop, `db`, `decision` and
/// `progress` are CLI only.
#[cfg(not(target_family = "wasm"))]
use anyhow::Context;
use anyhow::Result;
#[cfg(not(target_family = "wasm"))]
use futures_util::StreamExt;
#[cfg(not(target_family = "wasm"))]
use std::collections::HashMap;
#[cfg(not(target_family = "wasm"))]
use std::path::Path;

#[cfg(not(target_family = "wasm"))]
use crate::account_selector::AccountSelector;
use crate::sdk::SdkResultExt;
#[cfg(not(target_family = "wasm"))]
use crate::stats;
#[cfg(not(target_family = "wasm"))]
use crate::window::WindowScope;

#[cfg(not(target_family = "wasm"))]
pub mod db;
pub mod types;
pub use types::RoomCrawlStats;

#[cfg(not(target_family = "wasm"))]
mod decision;
#[cfg(not(target_family = "wasm"))]
use decision::{record_skipped_virgin_rooms, select_rooms_to_crawl};

pub mod discovery;
#[cfg(not(target_family = "wasm"))]
use discovery::{fetch_room_list_via_sliding_sync, setup_account};

mod calls;
mod federation;
pub mod members;
mod pagination;
pub mod spaces;

#[cfg(not(target_family = "wasm"))]
pub mod progress;

pub mod room_cache;
use room_cache::RoomCache;

pub mod stats_builder;
#[cfg(not(target_family = "wasm"))]
use progress::{CrawlProgress, StepBar};

/// Maximum number of rooms to crawl concurrently.
/// Balances throughput against server load.
pub const MAX_CONCURRENCY: usize = 8;

/// Main entry point for the crawl command.
///
/// Discovers all logged-in accounts and crawls them for the requested time window.
/// Optionally filters to a specific account if `user_id_flag` is provided.
///
/// Returns a vector of (account_id, Stats) tuples for each crawled account.
///
/// # Arguments
///
/// * `window` - Time window specification (e.g., "2025", "2025-03", "life")
/// * `user_id_flag` - Optional Matrix user ID to restrict crawling to one account
#[cfg(not(target_family = "wasm"))]
pub async fn run(
    window: String,
    user_id_flag: Option<String>,
) -> Result<Vec<(String, stats::Stats)>> {
    // Parse the window
    let window_scope = WindowScope::parse(&window).context("Failed to parse window")?;

    // Select accounts (with multi-select enabled)
    let mut selector = AccountSelector::new()?;
    let accounts = selector.select_accounts(user_id_flag, true)?;

    // Crawl each account and collect stats
    let mut account_stats = Vec::new();
    for (account_id, account_dir) in &accounts {
        match crawl_account(account_id, account_dir, &window_scope).await {
            Ok(stats) => {
                account_stats.push((account_id.clone(), stats));
            }
            Err(e) => {
                eprintln!("✗ Crawl failed for {}: {:#}", account_id, e);
                // Continue with other accounts on error
            }
        }
    }

    Ok(account_stats)
}

/// Crawls a single account for the given time window.
///
/// Coordinates the full crawl workflow:
/// 1. Sets up the account (client + database)
/// 2. Discovers joined rooms via sliding sync
/// 3. Decides which rooms need pagination
/// 4. Records virgin rooms that were skipped
/// 5. Crawls rooms in parallel with progress reporting
/// 6. Aggregates room statistics into account-level Stats
///
/// Returns the computed Stats for the account.
#[cfg(not(target_family = "wasm"))]
async fn crawl_account(
    account_id: &str,
    account_dir: &Path,
    window_scope: &WindowScope,
) -> Result<stats::Stats> {
    eprintln!("📱 {} · {}", account_id, window_scope.key);

    // 1) Account setup
    let (_account_dir_path, client, db) = setup_account(account_id, account_dir)
        .await
        .context("Account setup failed")?;
    let passphrase = crate::secrets::AccountSecretsStore::new(account_id)?
        .get_db_passphrase()
        .context("No database passphrase stored")?;
    let cache = RoomCache::open(&client, &passphrase, &window_scope.key)
        .await
        .context("Failed to open the room cache")?;

    // 2) Discover rooms via sliding sync
    let room_list = fetch_room_list_via_sliding_sync(&client).await?;

    // 3) Check which rooms need crawl
    let (window_start_ts, window_end_ts) = window_scope.to_timestamp_range();

    // Latest known events from room list for freshness checks
    let latest_events: HashMap<_, _> = room_list
        .iter()
        .filter_map(|r| {
            Some((
                r.room_id.clone(),
                (r.last_event_id.as_ref()?.clone(), r.last_event_ts?),
            ))
        })
        .collect();

    // Spaces hold no conversation: never crawled as rooms (`spaces` reads them).
    let joined_rooms: Vec<_> = client
        .joined_rooms()
        .into_iter()
        .filter(|room| !room.is_space())
        .collect();

    let rooms_to_crawl = select_rooms_to_crawl(&joined_rooms, &db, window_start_ts, &latest_events);

    // Record virgin rooms that are outside the window so we don't re-check them
    record_skipped_virgin_rooms(&db, &joined_rooms, &rooms_to_crawl, &latest_events)
        .context("Failed to record skipped virgin rooms")?;

    eprintln!(
        "📚 {} rooms, {} to crawl",
        joined_rooms.len(),
        rooms_to_crawl.len()
    );

    // Member lists not stored yet, before messages: every room on a first crawl.
    let members_bar = StepBar::new("Reading room members");
    members::fetch_missing(
        &client,
        &cache,
        &joined_rooms,
        &latest_events,
        |done, total, _| members_bar.set(done, total),
    )
    .await;
    members_bar.finish();

    // 4) Crawl rooms (parallel pagination, sequential DB updates)
    let total_rooms = rooms_to_crawl.len();
    let (success_count, error_count, room_stats_inputs) = crawl_rooms_parallel(
        rooms_to_crawl,
        window_scope,
        &db,
        &cache,
        &latest_events,
        account_id,
        total_rooms,
    )
    .await;

    let with_yours = room_stats_inputs
        .iter()
        .filter(|r| r.stats.user_events > 0)
        .count();
    let errors = if error_count > 0 {
        format!(", {} failed", error_count)
    } else {
        String::new()
    };
    eprintln!(
        "✓ Crawled {} rooms, {} with your messages{}",
        success_count, with_yours, errors
    );

    eprintln!("Reading spaces…");
    let spaces = spaces::load_spaces(
        &client,
        &cache,
        &latest_events,
        window_start_ts,
        window_end_ts,
        account_id,
    )
    .await;

    // The rest of the member lists, on a bar of its own: lists this crawl's
    // events could not update are read again.
    let members_bar = StepBar::new("Reading room members");
    let crawled: HashMap<_, _> = room_stats_inputs
        .iter()
        .map(|input| (input.room_id.clone(), &input.stats))
        .collect();
    let mut network = members::load_network(
        &client,
        &cache,
        &joined_rooms,
        &latest_events,
        &crawled,
        window_start_ts,
        |done, total, _| members_bar.set(done, total),
    )
    .await;
    members_bar.finish();
    network.spaces = spaces;

    // 5) Build account-level stats from room statistics
    // Note: Account profile fetch is not available in current SDK; passing None for now
    let stats = stats_builder::build_stats(
        room_stats_inputs,
        account_id,
        None,
        None,
        window_scope,
        joined_rooms.len(),
        &network,
    )
    .context("Failed to build account stats")?;

    Ok(stats)
}

/// Crawls a set of rooms in parallel, respecting concurrency limits.
///
/// Uses async streams to manage concurrent pagination operations.
/// Updates the database after each room completes.
///
/// Returns tuple of (success_count, error_count, room_stats_inputs).
#[cfg(not(target_family = "wasm"))]
async fn crawl_rooms_parallel(
    rooms: Vec<matrix_sdk::Room>,
    window_scope: &WindowScope,
    db: &db::CrawlDb,
    cache: &RoomCache,
    latest_events: &HashMap<String, (String, i64)>,
    account_id: &str,
    total_rooms: usize,
) -> (usize, usize, Vec<stats_builder::RoomStatsInput>) {
    let mut success_count = 0usize;
    let mut error_count = 0usize;
    let mut room_stats_inputs = Vec::new();

    let (window_start_ts, window_end_ts) = window_scope.to_timestamp_range();
    let user_id = account_id.to_string();

    let progress = CrawlProgress::new(total_rooms);
    let progress_for_stream = progress.clone();

    let mut stream = futures_util::stream::iter(rooms)
        .map(move |room| {
            let uid = user_id.clone();
            let progress_for_room = progress_for_stream.clone();
            let latest_event_id = latest_events
                .get(room.room_id().as_str())
                .map(|(id, _)| id.as_str());
            crawl_single_room(
                room,
                cache,
                latest_event_id,
                window_start_ts,
                window_end_ts,
                uid,
                progress_for_room,
                db,
            )
        })
        .buffer_unordered(MAX_CONCURRENCY);

    while let Some((room, room_name, crawl, spinner)) = stream.next().await {
        // Finish spinner before printing results
        if let Some(ref sp) = spinner {
            sp.finish_and_clear();
        }

        let room_id = room.room_id().to_string();
        let RoomCrawl {
            read,
            detailed: detailed_stats,
            room_type,
            opened,
        } = crawl;

        match read {
            // From the room cache: the crawl DB already holds this room's
            // coverage; only its status, set to in progress above, changes.
            Ok(None) => {
                success_count += 1;
                let _ = db.set_crawl_status(&room_id, db::CrawlStatus::Success);
                if let (Some(room_type), Some(detailed)) = (room_type, detailed_stats) {
                    room_stats_inputs.push(stats_builder::RoomStatsInput {
                        room_id,
                        room_name: Some(room_name),
                        room_type,
                        stats: detailed,
                        opened,
                    });
                }
            }
            Ok(Some(stats)) => {
                let room_name = stats.room_name.clone();

                if let Err(e) = db.update_room_metadata(
                    &stats.room_id,
                    stats.oldest_event_id,
                    stats.oldest_ts,
                    stats.newest_event_id,
                    stats.newest_ts,
                    stats.fully_crawled,
                ) {
                    error_count += 1;
                    // Mark as error
                    let _ = db.set_crawl_status(&room_id, db::CrawlStatus::Error(e.to_string()));
                    progress.println(&format!("  ✗ {} ({})", room_name, e));
                } else {
                    success_count += 1;
                    // Mark as success and update event counts
                    let _ = db.set_crawl_status(&room_id, db::CrawlStatus::Success);
                    let _ =
                        db.update_max_event_counts(&room_id, stats.total_events, stats.user_events);

                    // Collect room stats input for aggregation
                    if let (Some(room_type), Some(detailed)) = (room_type, detailed_stats) {
                        room_stats_inputs.push(stats_builder::RoomStatsInput {
                            room_id: stats.room_id,
                            room_name: Some(stats.room_name),
                            room_type,
                            stats: detailed,
                            opened,
                        });
                    }
                }
            }
            Err(e) => {
                error_count += 1;

                // Mark as error
                let _ = db.set_crawl_status(&room_id, db::CrawlStatus::Error(e.to_string()));
                progress.println(&format!("  ✗ {} ({})", room_name, e));
            }
        }

        progress.inc();
    }

    progress.finish();

    (success_count, error_count, room_stats_inputs)
}

/// Crawls events from a single room, or takes them from the room cache.
///
/// Returns the room, its name, the crawl, and optional spinner handle.
#[cfg(not(target_family = "wasm"))]
#[allow(clippy::too_many_arguments)]
async fn crawl_single_room(
    room: matrix_sdk::Room,
    cache: &RoomCache,
    latest_event_id: Option<&str>,
    window_start_ts: Option<i64>,
    window_end_ts: i64,
    user_id: String,
    progress: CrawlProgress,
    db: &db::CrawlDb,
) -> (
    matrix_sdk::Room,
    String,
    RoomCrawl,
    Option<indicatif::ProgressBar>,
) {
    // Fetch the room's display name before creating the progress callback
    let room_name = room
        .display_name()
        .await
        .ok()
        .map(|n| n.to_string())
        .unwrap_or_else(|| room.room_id().to_string());

    let (progress_callback, spinner) = progress.make_callback(room_name.clone());

    // Mark room as in-progress
    let room_id = room.room_id().to_string();
    if let Err(e) = db.set_crawl_status(&room_id, db::CrawlStatus::InProgress) {
        eprintln!("⚠ Failed to mark room {} as InProgress: {}", room_id, e);
    }

    let crawl = crawl_room(
        &room,
        cache,
        latest_event_id,
        window_start_ts,
        window_end_ts,
        &user_id,
        &room_name,
        &*progress_callback,
        || false,
    )
    .await;

    (room, room_name, crawl, spinner)
}

/// One room's crawl result.
pub struct RoomCrawl {
    /// What pagination read; `Ok(None)` when the aggregates came from the room cache.
    pub read: Result<Option<RoomCrawlStats>>,
    pub detailed: Option<types::DetailedPaginationStats>,
    pub room_type: Option<RoomType>,
    /// For a silent room (the user posted nothing, others did) of a window
    /// that includes today: whether the user opened it since the first
    /// message from others (`opened_since`). `None` otherwise. Never cached:
    /// receipts and markers move without a timeline event.
    pub opened: Option<bool>,
}

/// Crawls one room for the window: takes its aggregates from the room cache
/// when its latest event (`latest_event_id`, from discovery) is unchanged;
/// else pulls its keys from the key backup, paginates it and stores complete
/// aggregates in the cache. Classifies the room either way. Shared with the
/// web app, whose user can skip a room: `skip_requested` (always false on the
/// CLI) stops its pagination between batches; a skipped room keeps what was
/// read but is not cached, so the next crawl finishes it.
#[allow(clippy::too_many_arguments)]
pub async fn crawl_room<F>(
    room: &matrix_sdk::Room,
    cache: &RoomCache,
    latest_event_id: Option<&str>,
    window_start_ts: Option<i64>,
    window_end_ts: i64,
    user_id: &str,
    room_name: &str,
    progress_callback: F,
    skip_requested: impl Fn() -> bool,
) -> RoomCrawl
where
    F: Fn(&str, Option<i64>, Option<i64>, usize),
{
    let mut crawl = crawl_room_aggregates(
        room,
        cache,
        latest_event_id,
        window_start_ts,
        window_end_ts,
        user_id,
        room_name,
        progress_callback,
        skip_requested,
    )
    .await;
    // Receipts and markers are read from the store each time, cached or not.
    // A room skipped before it was fully read has a partial oldest message.
    let skipped = matches!(&crawl.read, Ok(Some(read)) if read.skipped);
    if let (Some(detailed), false) = (&crawl.detailed, skipped) {
        let now = chrono::Utc::now().timestamp_millis();
        if let (Some(since), Ok(user_id)) = (
            since_ts(detailed, window_end_ts, now),
            matrix_sdk::ruma::UserId::parse(user_id),
        ) {
            crawl.opened = opened_since(room, &user_id, since).await;
        }
    }
    crawl
}

/// The timestamp (ms) a silent room's opening is measured from, when the
/// window includes `now`: its oldest in-window message from others. `None`
/// for a past window, a room the user posted in, or one without messages
/// from others.
fn since_ts(
    detailed: &types::DetailedPaginationStats,
    window_end_ts: i64,
    now: i64,
) -> Option<i64> {
    if window_end_ts < now || detailed.user_events > 0 || detailed.other_messages == 0 {
        return None;
    }
    detailed.first_other_message_ts
}

/// Whether the user opened the room at or after `since_ts` (ms): one of their
/// read receipts (public or private, unthreaded or main thread) is that
/// recent, or the event their `m.fully_read` marker points to is. The marker
/// has no timestamp: the event is looked up in the local event cache only,
/// never fetched; an absent marker or unknown event counts as not opened.
/// `None` when a store lookup failed: the answer is unknown, never "not
/// opened". Receipts reach the store through the sliding sync receipts
/// extension (`discovery`). Read-only.
pub async fn opened_since(
    room: &matrix_sdk::Room,
    user_id: &matrix_sdk::ruma::UserId,
    since_ts: i64,
) -> Option<bool> {
    use matrix_sdk::ruma::events::fully_read::FullyReadEventContent;
    use matrix_sdk::ruma::events::receipt::{ReceiptThread, ReceiptType};

    let mut failed = false;
    for ty in [ReceiptType::Read, ReceiptType::ReadPrivate] {
        for thread in [ReceiptThread::Unthreaded, ReceiptThread::Main] {
            match room.load_user_receipt(ty.clone(), &thread, user_id).await {
                Ok(Some((_, receipt)))
                    if receipt.ts.is_some_and(|t| i64::from(t.get()) >= since_ts) =>
                {
                    return Some(true)
                }
                Ok(_) => {}
                Err(e) => {
                    failed = true;
                    tracing::warn!("Receipt read failed for {}: {:#}", room.room_id(), e);
                }
            }
        }
    }

    let marker = match room.account_data_static::<FullyReadEventContent>().await {
        Ok(Some(raw)) => match raw.deserialize() {
            Ok(marker) => Some(marker),
            Err(e) => {
                failed = true;
                tracing::warn!("Read marker invalid for {}: {:#}", room.room_id(), e);
                None
            }
        },
        Ok(None) => None,
        Err(e) => {
            failed = true;
            tracing::warn!("Read marker read failed for {}: {:#}", room.room_id(), e);
            None
        }
    };
    if let Some(marker) = marker {
        match pagination::setup_event_cache(room).await {
            Ok((event_cache, _drop_handles)) => {
                match event_cache.find_event(&marker.content.event_id).await {
                    Ok(Some(event)) => {
                        if event
                            .timestamp()
                            .is_some_and(|t| i64::from(t.get()) >= since_ts)
                        {
                            return Some(true);
                        }
                    }
                    Ok(None) => {}
                    Err(e) => {
                        failed = true;
                        tracing::warn!(
                            "Read marker event lookup failed for {}: {:#}",
                            room.room_id(),
                            e
                        );
                    }
                }
            }
            Err(e) => {
                failed = true;
                tracing::warn!("Event cache setup failed for {}: {:#}", room.room_id(), e);
            }
        }
    }
    (!failed).then_some(false)
}

#[allow(clippy::too_many_arguments)]
async fn crawl_room_aggregates<F>(
    room: &matrix_sdk::Room,
    cache: &RoomCache,
    latest_event_id: Option<&str>,
    window_start_ts: Option<i64>,
    window_end_ts: i64,
    user_id: &str,
    room_name: &str,
    progress_callback: F,
    skip_requested: impl Fn() -> bool,
) -> RoomCrawl
where
    F: Fn(&str, Option<i64>, Option<i64>, usize),
{
    if let Some(latest) = latest_event_id {
        if let Some(detailed) = cache.get(room.room_id().as_str(), latest).await {
            return RoomCrawl {
                read: Ok(None),
                detailed: Some(detailed),
                room_type: classify_room_type(room).await.ok(),
                opened: None,
            };
        }
    }

    // Pull this room's keys from the user's existing key backup so its history
    // decrypts. Read-only; a no-op when no backup key was imported at login.
    if room.encryption_state().is_encrypted() {
        if let Err(e) = room
            .client()
            .encryption()
            .backups()
            .download_room_keys_for_room(room.room_id())
            .await
        {
            tracing::warn!("Key backup download failed for {}: {:#}", room.room_id(), e);
        }
    }

    // Setup event cache and collect detailed stats (single pagination)
    // Note: Keep drop_handles alive throughout pagination to maintain cache subscription
    let room_event_cache_res = pagination::setup_event_cache(room).await;

    if let Ok((room_event_cache, _drop_handles)) = room_event_cache_res {
        // Call the unified pagination function that collects both basic and detailed stats
        match pagination::paginate_and_collect_detailed_stats(
            room,
            &room_event_cache,
            window_start_ts,
            window_end_ts,
            user_id,
            room_name,
            None, // No initial newest event - start from current
            None, // No initial newest ts
            progress_callback,
            skip_requested,
        )
        .await
        {
            Ok((crawl_stats, detailed)) => {
                if let Some(latest) =
                    latest_event_id.filter(|_| cacheable(&crawl_stats, &detailed, window_start_ts))
                {
                    if let Err(e) = cache.put(room.room_id().as_str(), latest, &detailed).await {
                        tracing::warn!("Room cache write failed for {}: {:#}", room.room_id(), e);
                    }
                }
                RoomCrawl {
                    read: Ok(Some(crawl_stats)),
                    detailed: Some(detailed),
                    room_type: classify_room_type(room).await.ok(),
                    opened: None,
                }
            }
            Err(e) => RoomCrawl {
                read: Err(e),
                detailed: None,
                room_type: None,
                opened: None,
            },
        }
    } else {
        RoomCrawl {
            read: Err(room_event_cache_res.unwrap_err()),
            detailed: None,
            room_type: None,
            opened: None,
        }
    }
}

/// Whether a paginated room's aggregates go in the room cache: they cover the
/// window and the user did not skip the room.
fn cacheable(
    read: &RoomCrawlStats,
    detailed: &types::DetailedPaginationStats,
    window_start_ts: Option<i64>,
) -> bool {
    !read.skipped && room_cache::is_complete(detailed, window_start_ts)
}

/// Room classification (DM, public, private).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoomType {
    Dm,
    Public,
    Private,
}

/// Classifies a room as DM, public, or private.
///
/// Uses the Matrix SDK's direct-message flag and join rules to determine room type:
/// - DM: as Element X counts it (`m.direct` and at most 2 active members, see
///   `sdk::client_builder`)
/// - Public: join_rules = public
/// - Private: everything else (non-public rooms that are not marked as DMs)
async fn classify_room_type(room: &matrix_sdk::Room) -> Result<RoomType> {
    use matrix_sdk::ruma::events::room::join_rules::JoinRule;

    if room.compute_is_dm().await.anyhow()? {
        return Ok(RoomType::Dm);
    }

    // Get join rules
    let join_rule = room.join_rule();
    match join_rule {
        Some(JoinRule::Public) => Ok(RoomType::Public),
        _ => Ok(RoomType::Private),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn since_ts_only_for_silent_room_of_current_window() {
        let silent = types::DetailedPaginationStats {
            other_messages: 3,
            first_other_message_ts: Some(500),
            ..Default::default()
        };
        assert_eq!(since_ts(&silent, 2_000, 1_000), Some(500), "current window");
        assert_eq!(since_ts(&silent, 900, 1_000), None, "past window");
        let active = types::DetailedPaginationStats {
            user_events: 1,
            other_messages: 3,
            first_other_message_ts: Some(500),
            ..Default::default()
        };
        assert_eq!(since_ts(&active, 2_000, 1_000), None, "user posted");
        let quiet = types::DetailedPaginationStats::default();
        assert_eq!(
            since_ts(&quiet, 2_000, 1_000),
            None,
            "no messages from others"
        );
    }

    #[test]
    fn skipped_room_is_not_cached() {
        let detailed = types::DetailedPaginationStats {
            fully_crawled: true,
            ..Default::default()
        };
        let mut read = RoomCrawlStats {
            room_id: "!r:example.org".into(),
            oldest_event_id: None,
            oldest_ts: None,
            newest_event_id: None,
            newest_ts: None,
            fully_crawled: true,
            room_name: "Room".into(),
            total_events: 0,
            user_events: 0,
            skipped: false,
        };
        assert!(cacheable(&read, &detailed, None));
        read.skipped = true;
        assert!(!cacheable(&read, &detailed, None));
    }
}
