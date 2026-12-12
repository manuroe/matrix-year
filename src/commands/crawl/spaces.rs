//! The account's joined spaces: name, children and when the account joined
//! each within the window. Spaces are read with the same pagination and room
//! cache as rooms (`crawl_room`, read-only), but never count as rooms: they
//! stay out of the room inputs, the crawl DB and every room figure.
use std::collections::HashMap;

use futures_util::StreamExt;
use matrix_sdk::Client;

use super::members::{space_children, SpaceInfo};
use super::room_cache::RoomCache;
use super::types::DetailedPaginationStats;
use super::MAX_CONCURRENCY;

/// Every joined space, sorted by room ID. `latest` is each room's latest
/// event `(id, ts)` from discovery, so an unchanged space comes from the room
/// cache.
pub async fn load_spaces(
    client: &Client,
    cache: &RoomCache,
    latest: &HashMap<String, (String, i64)>,
    window_start_ts: Option<i64>,
    window_end_ts: i64,
    user_id: &str,
) -> Vec<SpaceInfo> {
    let joined: Vec<_> = client
        .joined_rooms()
        .into_iter()
        .filter(|room| room.is_space())
        .collect();
    let mut spaces: Vec<SpaceInfo> = futures_util::stream::iter(joined)
        .map(|space| async move {
            let room_id = space.room_id().to_string();
            let name = match space.display_name().await {
                Ok(name) => name.to_string(),
                Err(_) => "(unnamed space)".to_owned(),
            };
            let crawl = super::crawl_room(
                &space,
                cache,
                latest.get(&room_id).map(|(id, _)| id.as_str()),
                window_start_ts,
                window_end_ts,
                user_id,
                &name,
                |_, _, _, _| {},
                || false,
            )
            .await;
            if let Err(e) = &crawl.read {
                tracing::warn!("Failed to read space {room_id}: {e:#}");
            }
            let joined_ts = crawl
                .detailed
                .as_ref()
                .and_then(|d| own_join(d, user_id, window_start_ts, window_end_ts));
            SpaceInfo {
                children: space_children(&space).await,
                room_id,
                name,
                joined_ts,
            }
        })
        .buffer_unordered(MAX_CONCURRENCY)
        .collect()
        .await;
    spaces.sort_by(|a, b| a.room_id.cmp(&b.room_id));
    spaces
}

/// When the account last joined the room within the window, from its crawl.
/// `None` when the crawl does not cover the window: an older join is then
/// indistinguishable from a missed one.
pub fn own_join(
    stats: &DetailedPaginationStats,
    user_id: &str,
    window_start_ts: Option<i64>,
    window_end_ts: i64,
) -> Option<i64> {
    let complete = stats.fully_crawled
        || matches!((stats.oldest_ts, window_start_ts), (Some(o), Some(s)) if o <= s);
    if !complete {
        return None;
    }
    stats
        .member_changes
        .iter()
        .filter(|c| c.user_id == user_id && !c.before && c.after)
        .map(|c| c.ts)
        .filter(|ts| window_start_ts.is_none_or(|s| *ts >= s) && *ts <= window_end_ts)
        .max()
}

#[cfg(test)]
mod tests {
    use super::super::types::MemberChange;
    use super::*;

    const ME: &str = "@me:example.org";

    fn change(ts: i64, user_id: &str, before: bool, after: bool) -> MemberChange {
        MemberChange {
            ts,
            user_id: user_id.to_owned(),
            before,
            after,
        }
    }

    /// A space crawl that reached the room creation, changes newest first.
    fn crawled(member_changes: Vec<MemberChange>) -> DetailedPaginationStats {
        DetailedPaginationStats {
            fully_crawled: true,
            member_changes,
            ..Default::default()
        }
    }

    #[test]
    fn join_in_window_found() {
        let stats = crawled(vec![
            change(500, "@other:example.org", false, true),
            change(400, ME, false, true),
        ]);
        assert_eq!(own_join(&stats, ME, Some(100), 1_000), Some(400));
        assert_eq!(own_join(&stats, ME, None, 1_000), Some(400), "life");
    }

    #[test]
    fn incomplete_space_crawl_has_no_join() {
        let stats = DetailedPaginationStats {
            fully_crawled: false,
            oldest_ts: Some(300),
            member_changes: vec![change(400, ME, false, true)],
            ..Default::default()
        };
        assert_eq!(own_join(&stats, ME, Some(100), 1_000), None);
        assert_eq!(own_join(&stats, ME, None, 1_000), None, "life");
        let reached = DetailedPaginationStats {
            oldest_ts: Some(100),
            ..stats
        };
        assert_eq!(
            own_join(&reached, ME, Some(100), 1_000),
            Some(400),
            "reached the window start"
        );
    }

    #[test]
    fn join_before_window_ignored() {
        // Pagination records changes from the window start on, but a cached
        // or life crawl may hold older ones; the window end bounds them too.
        let stats = crawled(vec![
            change(1_500, ME, false, true),
            change(1_200, ME, true, false),
            change(50, ME, false, true),
        ]);
        assert_eq!(own_join(&stats, ME, Some(100), 1_000), None);
    }

    #[test]
    fn latest_join_wins() {
        let stats = crawled(vec![
            change(700, ME, false, true),
            change(500, ME, true, false),
            change(200, ME, false, true),
        ]);
        assert_eq!(own_join(&stats, ME, Some(100), 1_000), Some(700));
    }
}
