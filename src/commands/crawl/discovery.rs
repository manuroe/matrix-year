/// Room discovery via Matrix sliding sync.
///
/// Discovers joined rooms and fetches their latest event information
/// in a single, efficient sync operation. Does not paginate events.
use anyhow::{Context, Result};
use futures_util::StreamExt;
use matrix_sdk::ruma::events::StateEventType;
#[cfg(not(target_family = "wasm"))]
use std::path::Path;

use super::types::RoomInfo;
use crate::sdk::SdkResultExt;

/// State event types needed for room list sync.
/// Inspired by: https://github.com/matrix-org/matrix-rust-sdk/blob/matrix-sdk-ui-0.16.0/crates/matrix-sdk-ui/src/room_list_service/mod.rs#L81
const REQUIRED_STATE: &[(StateEventType, &str)] = &[
    (StateEventType::RoomName, ""),
    (StateEventType::RoomEncryption, ""),
    (StateEventType::RoomMember, "$LAZY"),
    (StateEventType::RoomMember, "$ME"),
    (StateEventType::RoomCanonicalAlias, ""),
    (StateEventType::CallMember, "*"),
    (StateEventType::RoomJoinRules, ""),
    (StateEventType::RoomTombstone, ""),
    (StateEventType::RoomCreate, ""),
    (StateEventType::RoomHistoryVisibility, ""),
    (StateEventType::MemberHints, ""),
    (StateEventType::SpaceParent, "*"),
    (StateEventType::SpaceChild, "*"),
];

/// Batch size for sliding sync room discovery (rooms per batch).
const SLIDING_SYNC_BATCH_SIZE: usize = 50;

/// Initializes the account's client and database.
///
/// Restores an existing SDK session from the account directory and initializes
/// the crawl metadata database.
///
/// # Arguments
///
/// * `account_id` - Matrix user ID (e.g., "@alice:example.org")
/// * `account_dir` - Path to the account directory
#[cfg(not(target_family = "wasm"))]
pub async fn setup_account(
    account_id: &str,
    account_dir: &Path,
) -> Result<(std::path::PathBuf, matrix_sdk::Client, super::db::CrawlDb)> {
    if !account_dir.exists() {
        anyhow::bail!("Account directory not found: {}", account_dir.display());
    }

    let db = super::db::CrawlDb::init(account_dir)
        .context("Failed to initialize crawl metadata database")?;

    let client = crate::sdk::restore_client_for_account(account_dir, account_id)
        .await
        .context("Failed to restore client")?;

    Ok((account_dir.to_path_buf(), client, db))
}

/// Discovers joined rooms and their latest event via sliding sync.
///
/// Uses growing-mode sliding sync to fetch all joined rooms in batches,
/// requesting only the latest event from each room. This is a fast, deterministic
/// operation that provides room metadata and freshness information for the
/// crawl decision logic.
///
/// # Operation
///
/// 1. Sets up sliding sync in growing mode with batch size of 50 rooms
/// 2. Requests only 1 timeline event per room (the latest)
/// 3. Waits for sync completion (typically 1-2 batches)
/// 4. Extracts room list with latest event ID and timestamp
///
/// # Returns
///
/// A vector of `RoomInfo` containing room ID, latest event ID/timestamp, and join state.
pub async fn fetch_room_list_via_sliding_sync(
    client: &matrix_sdk::Client,
) -> Result<Vec<RoomInfo>> {
    use matrix_sdk::ruma::api::error::ErrorKind;
    use matrix_sdk::sliding_sync::{SlidingSyncList, SlidingSyncListLoadingState, SlidingSyncMode};

    // Prepare a list builder in growing mode with a reasonable batch size.
    let list_builder = SlidingSyncList::builder("all_rooms")
        .sync_mode(SlidingSyncMode::new_growing(SLIDING_SYNC_BATCH_SIZE as u32))
        .timeline_limit(1) // Only fetch the latest event per room
        .required_state(
            REQUIRED_STATE
                .iter()
                .map(|(state_event, value)| (state_event.clone(), (*value).to_owned()))
                .collect(),
        );

    use matrix_sdk::ruma::api::client::sync::sync_events::msc4186::request::{
        AccountData, Receipts, ToDevice, E2EE,
    };
    use matrix_sdk::ruma::assign;

    // Receive-only extensions: to-device + E2EE deliver room keys and keep this
    // device's one-time keys topped up (otherwise new messages stay undecryptable);
    // account data delivers `m.direct`, which `Room::compute_is_dm()` needs;
    // receipts deliver the account's own read receipts, which `opened_since`
    // reads (receiving them sends none).
    // This is the process's only E2EE sliding sync, as the SDK requires.
    // `share_pos()` resumes from the previous run's `pos` (in the crypto
    // store), so the server sends only what changed. Only when the state store
    // knows rooms: after `my reset` (which keeps the crypto store) it is empty,
    // and changes alone would find no rooms.
    let mut builder = client.sliding_sync("my-all").anyhow()?;
    if !client.joined_rooms().is_empty() {
        builder = builder.share_pos();
    }
    let sliding = builder
        .add_cached_list(list_builder)
        .await
        .anyhow()?
        .poll_timeout(std::time::Duration::from_secs(0))
        .with_to_device_extension(assign!(ToDevice::default(), { enabled: true }))
        .with_e2ee_extension(assign!(E2EE::default(), { enabled: true }))
        .with_account_data_extension(assign!(AccountData::default(), { enabled: Some(true) }))
        .with_receipt_extension(assign!(Receipts::default(), { enabled: Some(true) }))
        .build()
        .await
        .anyhow()
        .context("Failed to build sliding sync")?;

    // The list handle shares state with the sync, so it reflects each response.
    let list = sliding
        .on_list("all_rooms", |list| {
            futures_util::future::ready(list.clone())
        })
        .await
        .context("Sliding sync list missing")?;

    let mut sync_stream = Box::pin(sliding.sync());
    let mut restarted = false;

    // Hidden automatically when stderr is not a terminal.
    #[cfg(not(target_family = "wasm"))]
    let spinner = indicatif::ProgressBar::new_spinner().with_message("Syncing room list…");
    #[cfg(not(target_family = "wasm"))]
    spinner.enable_steady_tick(std::time::Duration::from_millis(100));

    while let Some(result) = sync_stream.next().await {
        match result {
            // The server dropped the stored `pos`: the SDK reset it and ended
            // the stream. Start over once, as a fresh session.
            Err(e) if !restarted && e.client_api_error_kind() == Some(&ErrorKind::UnknownPos) => {
                restarted = true;
                sync_stream = Box::pin(sliding.sync());
                continue;
            }
            result => result.anyhow().context("Room list sync failed")?,
        };
        if matches!(list.state(), SlidingSyncListLoadingState::FullyLoaded) {
            break;
        }
    }

    // One more iteration drains to-device messages (room keys) queued behind the room list.
    if let Some(result) = sync_stream.next().await {
        result.anyhow().context("Final sync iteration failed")?;
    }
    #[cfg(not(target_family = "wasm"))]
    spinner.finish_and_clear();

    // Extract room list with latest events
    let mut room_list = Vec::new();

    let event_cache = client.event_cache().context("Event cache is disabled")?;
    // Spaces included: their latest event lets `spaces::load_spaces` take
    // them from the room cache. Callers keep them out of the room crawl.
    for room in client.joined_rooms() {
        let room_id = room.room_id().to_string();
        let last_event = match event_cache.room(room.room_id()).await {
            Ok((cache, _)) => cache
                .rfind_map_event_in_memory_by(|event| {
                    let event_id = event.event_id()?;
                    let ts: i64 = event.timestamp()?.get().into();
                    Some((event_id.to_string(), ts))
                })
                .await
                .ok()
                .flatten(),
            Err(_) => None,
        };

        room_list.push(RoomInfo {
            room_id,
            last_event_id: last_event.as_ref().map(|(id, _)| id.clone()),
            last_event_ts: last_event.map(|(_, ts)| ts),
        });
    }

    Ok(room_list)
}
