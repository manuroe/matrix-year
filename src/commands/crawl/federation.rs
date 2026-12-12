//! The stats sections built from the account's joined rooms: people and
//! servers (`federation`), `spaces` and `room_versions`. Pure functions over
//! the crawl's `Network` and per-room aggregates.
use std::collections::{BTreeSet, HashMap, HashSet};

use chrono::{Datelike, Local, NaiveDate, TimeZone};

use super::members::{Network, SpaceInfo};
use super::stats_builder::{period_of, RoomStatsInput};
use super::types::MemberChange;
use crate::stats::{
    Federation, Reach, ReachPeriod, ScopeKind, ServerEntry, SpaceEntry, SpaceJoin, SpaceNode,
    Spaces, StartEnd,
};
use crate::window::WindowScope;

/// Members at `t`: `joined` (today's) rewound through the `changes` (newest
/// first) after `t`.
pub fn members_at(joined: &BTreeSet<String>, changes: &[MemberChange], t: i64) -> BTreeSet<String> {
    let mut members = joined.clone();
    for change in changes.iter().filter(|c| c.ts > t) {
        if change.before {
            members.insert(change.user_id.clone());
        } else {
            members.remove(&change.user_id);
        }
    }
    members
}

/// Server name of a user ID: the part after the first `:`.
pub fn server_of(user_id: &str) -> Option<&str> {
    user_id
        .split_once(':')
        .map(|(_, server)| server)
        .filter(|server| !server.is_empty())
}

/// The `federation` section; `None` without any joined room.
pub fn build_federation(
    network: &Network,
    inputs: &[RoomStatsInput],
    user_id: &str,
    scope: &WindowScope,
) -> Option<Federation> {
    if network.rooms.is_empty() {
        return None;
    }
    let (start, end) = scope.to_timestamp_range();
    let end = end.min(network.now_ms);
    let points = Points {
        start,
        end,
        periods: period_ends(scope, first_year(network, inputs, user_id), end),
    };
    Some(federation_at(network, inputs, user_id, scope, &points))
}

/// The `spaces` section; `None` without any joined space. See stats_spec
/// "spaces" for the tree and the counts.
pub fn build_spaces(
    network: &Network,
    inputs: &[RoomStatsInput],
    user_id: &str,
    scope: &WindowScope,
) -> Option<Spaces> {
    if network.spaces.is_empty() {
        return None;
    }
    let graph = SpaceGraph::new(&network.spaces, &network.room_ids);
    let spaces = graph.spaces;
    let sent: HashMap<&str, i32> = inputs
        .iter()
        .map(|i| (i.room_id.as_str(), i.stats.user_events as i32))
        .collect();
    let messages =
        |rooms: &BTreeSet<&str>| -> i32 { rooms.iter().filter_map(|r| sent.get(r)).sum() };

    // Top-levels: spaces no other joined space lists, then spaces left
    // unvisited by the walk (cycles), in room ID order.
    let listed: HashSet<usize> = graph.subs.iter().flatten().copied().collect();
    let mut tops: Vec<usize> = (0..spaces.len()).filter(|i| !listed.contains(i)).collect();
    graph.sort(&mut tops);
    let mut walk = Walk {
        graph: &graph,
        visited: vec![false; spaces.len()],
        drawn: HashSet::new(),
        depth: 0,
    };
    let mut tree: Vec<SpaceNode> = tops.iter().map(|&i| walk.node(i, 1)).collect();
    let mut by_id: Vec<usize> = (0..spaces.len()).collect();
    by_id.sort_by(|&a, &b| spaces[a].room_id.cmp(&spaces[b].room_id));
    for i in by_id {
        if !walk.visited[i] {
            tops.push(i);
            tree.push(walk.node(i, 1));
        }
    }

    let entry = |i: usize, subs: Vec<SpaceEntry>| SpaceEntry {
        name: spaces[i].name.clone(),
        rooms: graph.reach[i].len() as i32,
        messages: messages(&graph.reach[i]),
        subs,
    };
    let by_messages = |a: &SpaceEntry, b: &SpaceEntry| {
        b.messages
            .cmp(&a.messages)
            .then_with(|| a.name.cmp(&b.name))
    };
    let mut top: Vec<SpaceEntry> = tops
        .iter()
        .map(|&i| {
            let mut subs: Vec<SpaceEntry> = graph.subs[i]
                .iter()
                .map(|&j| entry(j, Vec::new()))
                .collect();
            subs.sort_by(by_messages);
            subs.truncate(2);
            entry(i, subs)
        })
        .collect();
    top.sort_by(by_messages);
    top.truncate(8);

    let mut listings: HashMap<&str, i32> = HashMap::new();
    for room in graph.rooms.iter().flatten() {
        *listings.entry(room).or_insert(0) += 1;
    }
    let in_space: BTreeSet<&str> = listings.keys().copied().collect();
    let total = spaces.len() as i32;
    let life = scope.scope_type == ScopeKind::Life;
    let mut joined_months: Vec<SpaceJoin> = spaces
        .iter()
        .filter(|_| !life)
        .filter_map(|s| {
            let month = Local.timestamp_millis_opt(s.joined_ts?).single()?;
            Some(SpaceJoin {
                month: month.format("%Y-%m").to_string(),
                name: s.name.clone(),
            })
        })
        .collect();
    joined_months.sort_by(|a, b| a.month.cmp(&b.month).then_with(|| a.name.cmp(&b.name)));
    let (_, end) = scope.to_timestamp_range();
    let end = end.min(network.now_ms);
    let periods = period_ends(scope, first_year(network, inputs, user_id), end);
    let by_period = (!periods.is_empty()).then(|| {
        periods
            .into_iter()
            .map(|(key, t)| {
                let later = spaces.iter().filter(|s| s.joined_ts.is_some_and(|j| j > t));
                (key, total - later.count() as i32)
            })
            .collect()
    });
    Some(Spaces {
        total,
        depth: walk.depth,
        rooms: network.room_ids.len() as i32,
        rooms_in_space: in_space.len() as i32,
        rooms_in_several: Some(listings.values().filter(|&&n| n >= 2).count() as i32)
            .filter(|&n| n > 0),
        messages_in_space: Some(messages(&in_space)).filter(|&n| n > 0),
        joined: (!life).then(|| spaces.iter().filter(|s| s.joined_ts.is_some()).count() as i32),
        joined_months,
        by_period,
        tree,
        top,
    })
}

/// Joined spaces as a graph over their indices.
struct SpaceGraph<'a> {
    spaces: &'a [SpaceInfo],
    /// Listed sub-spaces, the space itself left out.
    subs: Vec<BTreeSet<usize>>,
    /// Listed joined rooms.
    rooms: Vec<BTreeSet<&'a str>>,
    /// Distinct rooms of the space and every space reachable through `subs`.
    reach: Vec<BTreeSet<&'a str>>,
}

impl<'a> SpaceGraph<'a> {
    fn new(spaces: &'a [SpaceInfo], room_ids: &[String]) -> Self {
        let index: HashMap<&str, usize> = spaces
            .iter()
            .enumerate()
            .map(|(i, s)| (s.room_id.as_str(), i))
            .collect();
        let joined: HashSet<&str> = room_ids.iter().map(String::as_str).collect();
        let mut subs: Vec<BTreeSet<usize>> = Vec::new();
        let mut rooms: Vec<BTreeSet<&str>> = Vec::new();
        for (i, space) in spaces.iter().enumerate() {
            let children = space.children.iter().map(String::as_str);
            subs.push(
                children
                    .clone()
                    .filter_map(|c| index.get(c).copied())
                    .filter(|&j| j != i)
                    .collect(),
            );
            rooms.push(children.filter(|c| joined.contains(c)).collect());
        }
        // ponytail: one graph search per space, O(spaces × links); fine for
        // the hundred spaces of a big account.
        let reach = (0..spaces.len())
            .map(|i| {
                let mut seen = vec![false; spaces.len()];
                let mut stack = vec![i];
                let mut reach = BTreeSet::new();
                while let Some(j) = stack.pop() {
                    if std::mem::replace(&mut seen[j], true) {
                        continue;
                    }
                    reach.extend(rooms[j].iter().copied());
                    stack.extend(subs[j].iter().copied());
                }
                reach
            })
            .collect();
        Self {
            spaces,
            subs,
            rooms,
            reach,
        }
    }

    /// Sibling order: distinct rooms in the subtree (desc), then room ID.
    fn sort(&self, siblings: &mut [usize]) {
        siblings.sort_by(|&a, &b| {
            self.reach[b]
                .len()
                .cmp(&self.reach[a].len())
                .then_with(|| self.spaces[a].room_id.cmp(&self.spaces[b].room_id))
        });
    }
}

/// Depth-first walk drawing each space once and each room in the first space
/// reaching it.
struct Walk<'g, 'a> {
    graph: &'g SpaceGraph<'a>,
    visited: Vec<bool>,
    drawn: HashSet<&'a str>,
    /// Deepest level reached, top level = 1.
    depth: i32,
}

impl Walk<'_, '_> {
    /// The node of space `i` at `level`; from level 3 down, sub-spaces fold
    /// their rooms into it.
    fn node(&mut self, i: usize, level: i32) -> SpaceNode {
        self.visited[i] = true;
        self.depth = self.depth.max(level);
        let graph = self.graph;
        let mut node = SpaceNode {
            rooms: graph.rooms[i]
                .iter()
                .filter(|r| self.drawn.insert(r))
                .count() as i32,
            subs: Vec::new(),
        };
        let mut subs: Vec<usize> = graph.subs[i].iter().copied().collect();
        graph.sort(&mut subs);
        for j in subs {
            if self.visited[j] {
                continue;
            }
            let sub = self.node(j, level + 1);
            if level >= 3 {
                node.rooms += sub.rooms;
            } else {
                node.subs.push(sub);
            }
        }
        node
    }
}

/// Joined rooms by room version; `None` without any joined room.
pub fn room_versions(network: &Network) -> Option<HashMap<String, i32>> {
    let mut versions = HashMap::new();
    for room in &network.rooms {
        *versions.entry(room.version.clone()).or_insert(0) += 1;
    }
    (!versions.is_empty()).then_some(versions)
}

/// Times the levels are taken at.
struct Points {
    /// Window start; none for life.
    start: Option<i64>,
    end: i64,
    /// Period key and its last ms, in order; empty for short windows.
    periods: Vec<(String, i64)>,
}

fn federation_at(
    network: &Network,
    inputs: &[RoomStatsInput],
    user_id: &str,
    scope: &WindowScope,
    points: &Points,
) -> Federation {
    let own_server = server_of(user_id);
    let level = |t: i64| {
        let people = people_at(network, user_id, t);
        let servers = servers_of(people.iter().map(String::as_str)).len() as i32;
        (people.len() as i32, servers)
    };
    // Period key -> value, `None` for windows without periods.
    let period_map = |value: &dyn Fn(&str) -> i32| {
        (!points.periods.is_empty()).then(|| {
            points
                .periods
                .iter()
                .map(|(key, _)| (key.clone(), value(key)))
                .collect::<HashMap<_, _>>()
        })
    };
    let period_levels: Vec<(String, (i32, i32))> = points
        .periods
        .iter()
        .map(|(key, t)| (key.clone(), level(*t)))
        .collect();
    let level_map = |pick: fn((i32, i32)) -> i32| {
        (!period_levels.is_empty()).then(|| {
            period_levels
                .iter()
                .map(|(key, l)| (key.clone(), pick(*l)))
                .collect::<HashMap<_, _>>()
        })
    };

    // End: people by server, for the top servers.
    let people_end = people_at(network, user_id, points.end);
    let mut people_by_server: HashMap<&str, i32> = HashMap::new();
    for server in people_end.iter().filter_map(|p| server_of(p)) {
        *people_by_server.entry(server).or_insert(0) += 1;
    }
    let mut received: HashMap<&str, i32> = HashMap::new();
    for (server, n) in inputs.iter().flat_map(|i| &i.stats.received_by_server) {
        *received.entry(server).or_insert(0) += n;
    }
    let mut top_servers: Vec<ServerEntry> = people_by_server
        .iter()
        .map(|(&server, &people)| ServerEntry {
            server: server.to_owned(),
            people,
            messages_received: received.get(server).copied().unwrap_or(0),
        })
        .collect();
    top_servers.sort_by(|a, b| {
        b.people
            .cmp(&a.people)
            .then_with(|| a.server.cmp(&b.server))
    });
    top_servers.truncate(10);

    // Writers: each sender's first month across rooms.
    let mut first_month: HashMap<&str, &str> = HashMap::new();
    for (sender, month) in inputs.iter().flat_map(|i| &i.stats.writers) {
        let first = first_month.entry(sender).or_insert(month);
        *first = (*first).min(month.as_str());
    }
    let people_wrote = Some(first_month.len() as i32).filter(|&n| n > 0);
    let wrote_by = |key: &str| {
        first_month
            .values()
            .filter(|m| period_of(m, scope.scope_type).is_some_and(|p| p.as_str() <= key))
            .count() as i32
    };

    // Reach: today's members of the rooms the account wrote in, each room
    // from the first period it did.
    let wrote_in: HashMap<&str, &RoomStatsInput> = inputs
        .iter()
        .filter(|i| i.stats.user_events > 0)
        .map(|i| (i.room_id.as_str(), i))
        .collect();
    let reached: Vec<(&BTreeSet<String>, Option<String>)> = network
        .rooms
        .iter()
        .filter_map(|room| {
            let input = wrote_in.get(room.room_id.as_str())?;
            Some((&room.joined, first_period(input, scope)))
        })
        .collect();
    let reach_people = others(reached.iter().map(|(joined, _)| *joined), user_id);
    let reach = (!reach_people.is_empty()).then(|| Reach {
        people: reach_people.len() as i32,
        servers: servers_of(reach_people.iter().copied()).len() as i32,
        own_server_people: reach_people
            .iter()
            .filter(|p| server_of(p) == own_server)
            .count() as i32,
    });
    let reach_by_period = (reach.is_some() && !points.periods.is_empty()).then(|| {
        points
            .periods
            .iter()
            .map(|(key, _)| {
                let rooms = reached
                    .iter()
                    .filter(|(_, first)| first.as_deref().is_some_and(|f| f <= key.as_str()))
                    .map(|(joined, _)| *joined);
                let people = others(rooms, user_id);
                let servers = servers_of(people.iter().copied()).len() as i32;
                let people = people.len() as i32;
                (key.clone(), ReachPeriod { people, servers })
            })
            .collect()
    });

    let start = points.start.map(level);
    let approximate_rooms = network.rooms.iter().filter(|r| !r.rewindable).count() as i32;
    Federation {
        people: StartEnd {
            start: start.map(|(people, _)| people),
            end: people_end.len() as i32,
        },
        servers: StartEnd {
            start: start.map(|(_, servers)| servers),
            end: people_by_server.len() as i32,
        },
        own_server_people: own_server
            .and_then(|s| people_by_server.get(s))
            .copied()
            .unwrap_or(0),
        top_servers,
        people_wrote,
        reach,
        people_by_period: level_map(|(people, _)| people),
        servers_by_period: level_map(|(_, servers)| servers),
        people_wrote_by_period: people_wrote.and(period_map(&wrote_by)),
        reach_by_period,
        approximate_rooms: Some(approximate_rooms).filter(|&n| n > 0),
    }
}

/// People (not `user_id`) of the rooms `user_id` is a member of at `t`.
/// Rooms that cannot be rewound use today's members.
fn people_at(network: &Network, user_id: &str, t: i64) -> BTreeSet<String> {
    let mut people = BTreeSet::new();
    for room in &network.rooms {
        // ponytail: clones each room's members per point; fine for hundreds
        // of rooms and 14 points, borrow from `joined` if it shows in profiles.
        let members = if room.rewindable {
            members_at(&room.joined, &room.changes, t)
        } else {
            room.joined.clone()
        };
        if members.contains(user_id) {
            people.extend(members);
        }
    }
    people.remove(user_id);
    people
}

/// Union of `sets` without `user_id`.
fn others<'a>(
    sets: impl Iterator<Item = &'a BTreeSet<String>>,
    user_id: &str,
) -> BTreeSet<&'a str> {
    sets.flatten()
        .map(String::as_str)
        .filter(|p| *p != user_id)
        .collect()
}

fn servers_of<'a>(people: impl Iterator<Item = &'a str>) -> BTreeSet<&'a str> {
    people.filter_map(server_of).collect()
}

/// Period of the room's first message from the account: its `by_month` "MM"
/// in the window year, or its `by_year` for life.
fn first_period(input: &RoomStatsInput, scope: &WindowScope) -> Option<String> {
    let first = |counts: &HashMap<String, i32>| {
        counts
            .iter()
            .filter(|(_, &n)| n > 0)
            .map(|(k, _)| k.clone())
            .min()
    };
    match scope.scope_type {
        ScopeKind::Year => first(&input.stats.by_month).map(|m| format!("{}-{m}", scope.key)),
        ScopeKind::Life => first(&input.stats.by_year),
        _ => None,
    }
}

/// First year of the life window's periods: the year of the account's first
/// message, of the first message from others or of its first room join.
fn first_year(network: &Network, inputs: &[RoomStatsInput], user_id: &str) -> Option<i32> {
    let from_keys = inputs
        .iter()
        .flat_map(|i| i.stats.by_year.keys().chain(i.stats.writers.values()))
        .filter_map(|k| k.get(..4)?.parse().ok());
    let joins = network
        .rooms
        .iter()
        .flat_map(|r| &r.changes)
        .filter(|c| c.after && c.user_id == user_id)
        .filter_map(|c| local_year(c.ts));
    from_keys.chain(joins).min()
}

/// Period keys of a year (months) or life (years) window with each period's
/// last ms in local time. Periods starting after `end` are left out and the
/// last one ends at `end`, so it agrees with the window's end level. Other
/// windows have none.
fn period_ends(scope: &WindowScope, first_year: Option<i32>, end: i64) -> Vec<(String, i64)> {
    let first_of = |y: i32, m: u32| NaiveDate::from_ymd_opt(y, m, 1).and_then(local_ms);
    let periods: Vec<(String, Option<i64>, Option<i64>)> = match scope.scope_type {
        ScopeKind::Year => {
            let y = scope.from.year();
            (1..=12)
                .map(|m| {
                    let next = if m == 12 {
                        first_of(y + 1, 1)
                    } else {
                        first_of(y, m + 1)
                    };
                    (format!("{y}-{m:02}"), first_of(y, m), next)
                })
                .collect()
        }
        ScopeKind::Life => {
            let Some(last) = local_year(end) else {
                return Vec::new();
            };
            (first_year.unwrap_or(last).min(last)..=last)
                .map(|y| (y.to_string(), first_of(y, 1), first_of(y + 1, 1)))
                .collect()
        }
        _ => return Vec::new(),
    };
    let mut ends: Vec<(String, i64)> = periods
        .into_iter()
        .filter_map(|(key, start, next)| {
            let (start, next) = (start?, next?);
            (start <= end).then(|| (key, (next - 1).min(end)))
        })
        .collect();
    if let Some(last) = ends.last_mut() {
        last.1 = end;
    }
    ends
}

/// First valid local time of `date`: midnight, or the next hour when a DST
/// gap skips midnight.
fn local_ms(date: NaiveDate) -> Option<i64> {
    (0..3).find_map(|h| {
        date.and_hms_opt(h, 0, 0)?
            .and_local_timezone(Local)
            .earliest()
            .map(|t| t.timestamp_millis())
    })
}

fn local_year(ts: i64) -> Option<i32> {
    Local.timestamp_millis_opt(ts).single().map(|t| t.year())
}

#[cfg(test)]
mod tests {
    use super::super::members::RoomMembers;
    use super::super::types::DetailedPaginationStats;
    use super::super::RoomType;
    use super::*;
    use crate::stats::{Reach, ReachPeriod, ServerEntry, SpaceNode, StartEnd};

    const ME: &str = "@me:x";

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

    fn room(id: &str, joined: &[&str]) -> RoomMembers {
        RoomMembers {
            room_id: id.to_owned(),
            joined: set(joined),
            rewindable: true,
            version: "10".to_owned(),
            ..Default::default()
        }
    }

    fn input(id: &str, stats: DetailedPaginationStats) -> RoomStatsInput {
        RoomStatsInput {
            room_id: id.to_owned(),
            room_name: None,
            room_type: RoomType::Private,
            stats,
            opened: None,
        }
    }

    fn network(rooms: Vec<RoomMembers>) -> Network {
        Network {
            rooms,
            room_ids: Vec::new(),
            spaces: Vec::new(),
            now_ms: ms("2027-06-15"),
        }
    }

    /// Local noon of a `YYYY-MM-DD` date, far from any period boundary.
    fn ms(date: &str) -> i64 {
        chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d")
            .unwrap()
            .and_hms_opt(12, 0, 0)
            .unwrap()
            .and_local_timezone(chrono::Local)
            .unwrap()
            .timestamp_millis()
    }

    fn scope(key: &str) -> WindowScope {
        WindowScope::parse(key).unwrap()
    }

    #[test]
    fn members_at_rewinds() {
        let joined = set(&["@a:x", "@c:y"]);
        let changes = [
            change(800, "@c:y", false, true),
            change(600, "@b:x", true, false),
        ];
        assert_eq!(members_at(&joined, &changes, 900), set(&["@a:x", "@c:y"]));
        assert_eq!(members_at(&joined, &changes, 700), set(&["@a:x"]));
        assert_eq!(members_at(&joined, &changes, 500), set(&["@a:x", "@b:x"]));
    }

    #[test]
    fn own_join_mid_window_counts_only_after() {
        let mut r = room("!r", &[ME, "@b:y"]);
        r.changes = vec![change(600, ME, false, true)];
        let points = Points {
            start: Some(100),
            end: 1000,
            periods: Vec::new(),
        };
        let f = federation_at(&network(vec![r]), &[], ME, &scope("2026-03"), &points);
        let level = |start, end| StartEnd { start, end };
        assert_eq!(f.people, level(Some(0), 1));
        assert_eq!(f.servers, level(Some(0), 1));
        assert_eq!(f.approximate_rooms, None);
    }

    #[test]
    fn room_joined_after_past_window_left_out() {
        // A 2025 crawl of a room the account joined in 2026: pagination reached
        // the join, so the room is rewound out of every 2025 point.
        let mut r = room("!r", &[ME, "@b:y"]);
        r.changes = vec![change(ms("2026-03-10"), ME, false, true)];
        let f = build_federation(&network(vec![r]), &[], ME, &scope("2025")).unwrap();
        let level = |start, end| StartEnd { start, end };
        assert_eq!(f.people, level(Some(0), 0));
        assert_eq!(f.servers, level(Some(0), 0));
        assert!(f.people_by_period.unwrap().values().all(|&n| n == 0));
        assert!(f.top_servers.is_empty());
    }

    #[test]
    fn server_of_ignores_bad_ids() {
        assert_eq!(server_of("@a:x.org"), Some("x.org"));
        assert_eq!(server_of("@a:x.org:8448"), Some("x.org:8448"));
        assert_eq!(server_of("nocolon"), None);
    }

    #[test]
    fn top_servers_sorted_and_capped() {
        // s01..s09 have 12..4 people; a, b and s10 tie on 3: 12 servers.
        let mut joined = vec![ME.to_owned()];
        for n in 1..=9 {
            joined.extend((0..13 - n).map(|p| format!("@p{p}:s{n:02}")));
        }
        for server in ["a", "b", "s10"] {
            joined.extend((0..3).map(|p| format!("@p{p}:{server}")));
        }
        let r = RoomMembers {
            joined: joined.into_iter().collect(),
            ..room("!r", &[])
        };
        let received = |pairs: &[(&str, i32)]| DetailedPaginationStats {
            received_by_server: pairs.iter().map(|&(s, n)| (s.to_owned(), n)).collect(),
            ..Default::default()
        };
        let inputs = [
            input("!r", received(&[("s01", 5), ("a", 1)])),
            input("!q", received(&[("s01", 2)])),
        ];
        let f = build_federation(&network(vec![r]), &inputs, ME, &scope("2026-03")).unwrap();
        assert_eq!(f.top_servers.len(), 10);
        assert_eq!(
            f.top_servers[0],
            ServerEntry {
                server: "s01".to_owned(),
                people: 12,
                messages_received: 7,
            }
        );
        let tail: Vec<_> = f.top_servers[8..]
            .iter()
            .map(|e| (e.server.as_str(), e.people, e.messages_received))
            .collect();
        assert_eq!(tail, [("s09", 4, 0), ("a", 3, 1)]);
        assert_eq!(f.servers.end, 12);
        assert_eq!(f.own_server_people, 0);
    }

    #[test]
    fn running_totals_for_year() {
        let writers = |pairs: &[(&str, &str)]| -> HashMap<String, String> {
            pairs
                .iter()
                .map(|&(w, m)| (w.to_owned(), m.to_owned()))
                .collect()
        };
        let mine = |month: &str| -> HashMap<String, i32> { HashMap::from([(month.to_owned(), 1)]) };
        let inputs = [
            input(
                "!a",
                DetailedPaginationStats {
                    user_events: 1,
                    by_month: mine("01"),
                    writers: writers(&[("@w1:x", "2026-02"), ("@w2:y", "2026-01")]),
                    ..Default::default()
                },
            ),
            input(
                "!b",
                DetailedPaginationStats {
                    user_events: 1,
                    by_month: mine("03"),
                    writers: writers(&[("@w1:x", "2026-01"), ("@w3:z", "2026-03")]),
                    ..Default::default()
                },
            ),
        ];
        let net = network(vec![
            room("!a", &[ME, "@a1:x", "@a2:y"]),
            room("!b", &[ME, "@b1:z"]),
        ]);
        let f = build_federation(&net, &inputs, ME, &scope("2026")).unwrap();
        let wrote = f.people_wrote_by_period.unwrap();
        assert_eq!(wrote.len(), 12);
        assert_eq!(
            (wrote["2026-01"], wrote["2026-02"], wrote["2026-03"]),
            (2, 2, 3)
        );
        assert_eq!(f.people_wrote, Some(3));
        let reach = f.reach_by_period.unwrap();
        let at = |people, servers| ReachPeriod { people, servers };
        assert_eq!(reach["2026-01"], at(2, 2));
        assert_eq!(reach["2026-02"], at(2, 2));
        assert_eq!(reach["2026-03"], at(3, 3));
        assert_eq!(
            f.reach,
            Some(Reach {
                people: 3,
                servers: 3,
                own_server_people: 1,
            })
        );
        assert_eq!(f.people_by_period.unwrap()["2026-06"], 3);
        assert_eq!(f.servers_by_period.unwrap()["2026-12"], 3);
    }

    #[test]
    fn life_window_has_no_start() {
        let inputs = [input(
            "!r",
            DetailedPaginationStats {
                user_events: 1,
                by_year: HashMap::from([("2024".to_owned(), 1)]),
                ..Default::default()
            },
        )];
        let mut net = network(vec![room("!r", &[ME, "@b:y"])]);
        net.now_ms = ms("2026-06-15");
        let f = build_federation(&net, &inputs, ME, &scope("life")).unwrap();
        assert_eq!(f.people.start, None);
        assert_eq!(f.servers.start, None);
        let mut keys: Vec<_> = f.people_by_period.unwrap().into_keys().collect();
        keys.sort();
        assert_eq!(keys, ["2024", "2025", "2026"]);
        assert_eq!(f.reach_by_period.unwrap()["2024"].people, 1);
    }

    #[test]
    fn period_after_now_left_out() {
        let mut net = network(vec![room("!r", &[ME, "@b:y"])]);
        net.now_ms = ms("2026-06-15");
        let f = build_federation(&net, &[], ME, &scope("2026")).unwrap();
        let people = f.people_by_period.unwrap();
        assert_eq!(people.len(), 6);
        assert_eq!(people["2026-06"], 1);
    }

    #[test]
    fn last_period_agrees_with_window_end() {
        let scope = scope("2026");
        let (_, end) = scope.to_timestamp_range();
        let mut r = room("!r", &[ME, "@b:y", "@c:z"]);
        // Joined in the last ms of the window, after the local year's end in
        // zones east of UTC.
        r.changes = vec![change(end - 1, "@c:z", false, true)];
        let f = build_federation(&network(vec![r]), &[], ME, &scope).unwrap();
        assert_eq!(f.people.end, 2);
        assert_eq!(f.people_by_period.unwrap()["2026-12"], f.people.end);
        assert_eq!(f.servers_by_period.unwrap()["2026-12"], f.servers.end);
    }

    #[test]
    fn short_window_has_no_periods() {
        let net = network(vec![room("!r", &[ME, "@b:y"])]);
        let f = build_federation(&net, &[], ME, &scope("2026-03")).unwrap();
        assert_eq!(f.people.start, Some(1));
        assert_eq!(f.people_by_period, None);
        assert_eq!(f.servers_by_period, None);
        assert_eq!(f.people_wrote_by_period, None);
        assert_eq!(f.reach_by_period, None);
        assert_eq!(f.people_wrote, None);
        assert_eq!(f.reach, None);
    }

    #[test]
    fn approximate_rooms_counted() {
        let mut r = room("!r", &[ME, "@b:y", "@c:x"]);
        // Would leave nobody at the window start if it were rewound.
        r.changes = vec![change(ms("2026-03-20"), ME, false, true)];
        r.rewindable = false;
        let f = build_federation(&network(vec![r]), &[], ME, &scope("2026-03")).unwrap();
        assert_eq!(f.approximate_rooms, Some(1));
        assert_eq!(
            f.people,
            StartEnd {
                start: Some(2),
                end: 2
            }
        );
        assert_eq!(f.own_server_people, 1);
    }

    #[test]
    fn no_rooms_no_federation() {
        assert_eq!(
            build_federation(&network(Vec::new()), &[], ME, &scope("2026")),
            None
        );
        assert_eq!(room_versions(&network(Vec::new())), None);
    }

    /// A joined space `id` named `name` listing `children`.
    fn space(id: &str, name: &str, children: &[&str], joined: Option<&str>) -> SpaceInfo {
        SpaceInfo {
            room_id: id.to_owned(),
            name: name.to_owned(),
            children: children.iter().map(|c| c.to_string()).collect(),
            joined_ts: joined.map(ms),
        }
    }

    fn sent(id: &str, n: usize) -> RoomStatsInput {
        input(
            id,
            DetailedPaginationStats {
                user_events: n,
                ..Default::default()
            },
        )
    }

    fn spaces_network(spaces: Vec<SpaceInfo>, room_ids: &[&str]) -> Network {
        let mut net = network(Vec::new());
        net.room_ids = room_ids.iter().map(|r| r.to_string()).collect();
        net.room_ids.sort();
        net.spaces = spaces;
        net.spaces.sort_by(|a, b| a.room_id.cmp(&b.room_id));
        net
    }

    fn node(rooms: i32, subs: Vec<SpaceNode>) -> SpaceNode {
        SpaceNode { rooms, subs }
    }

    #[test]
    fn spaces_small_account() {
        // The spaces card mockup's `SMALL` account; `!r2` is listed by Open
        // Source Club and Stands.
        let spaces = vec![
            space("!osc", "Open Source Club", &["!r1", "!r2", "!dev"], None),
            space("!dev", "Dev", &["!r3", "!r4", "!rust"], None),
            space("!rust", "Rust", &["!r5"], None),
            space("!family", "Family", &["!dm-mum", "!r6"], None),
            space("!fosdem", "FOSDEM", &["!r7", "!stands"], Some("2026-02-10")),
            space("!stands", "Stands", &["!r8", "!r2", "!gone"], None),
            space("!book", "Book club", &[], Some("2026-09-10")),
        ];
        // 27 joined rooms, as the example's `account.rooms_total`.
        let mut rooms: Vec<String> = [
            "!r1", "!r2", "!r3", "!r4", "!r5", "!dm-mum", "!r6", "!r7", "!r8", "!loose1",
            "!loose2", "!loose3",
        ]
        .map(String::from)
        .into();
        rooms.extend((4..=18).map(|i| format!("!loose{i}")));
        let rooms: Vec<&str> = rooms.iter().map(String::as_str).collect();
        let inputs: Vec<_> = [
            ("!r1", 224),
            ("!r2", 0),
            ("!r3", 610),
            ("!r4", 0),
            ("!r5", 370),
            ("!dm-mum", 640),
            ("!r6", 0),
            ("!r7", 78),
            ("!r8", 40),
            ("!loose1", 500),
            ("!loose2", 200),
            ("!loose3", 38),
        ]
        .into_iter()
        .map(|(id, n)| sent(id, n))
        .collect();
        let net = spaces_network(spaces, &rooms);
        let s = build_spaces(&net, &inputs, ME, &scope("2026")).unwrap();

        let example: serde_json::Value =
            serde_json::from_str(include_str!("../../../examples/stats/example-stats.json"))
                .unwrap();
        let expected: Spaces = serde_json::from_value(example["spaces"].clone()).unwrap();
        assert_eq!(s, expected);
    }

    #[test]
    fn space_cycle_and_two_parents() {
        // A lists B and C, B lists A and C: no space is top-level by listing.
        let spaces = vec![
            space("!a", "A", &["!b", "!c", "!ra"], None),
            space("!b", "B", &["!a", "!c", "!rb"], None),
            space("!c", "C", &["!rc", "!ra"], None),
        ];
        let net = spaces_network(spaces, &["!ra", "!rb", "!rc"]);
        let s = build_spaces(&net, &[], ME, &scope("2026-03")).unwrap();
        assert_eq!(s.total, 3);
        // A falls back to top-level; B reaches 3 rooms, C 2: B first, then C
        // is drawn under B and skipped under A.
        assert_eq!(s.tree, [node(1, vec![node(1, vec![node(1, Vec::new())])])]);
        assert_eq!(s.depth, 3);
        assert_eq!(s.rooms_in_space, 3);
        assert_eq!(s.rooms_in_several, Some(1));
        assert_eq!(s.top.len(), 1);
        assert_eq!((s.top[0].name.as_str(), s.top[0].rooms), ("A", 3));
        let subs: Vec<_> = s.top[0]
            .subs
            .iter()
            .map(|e| (e.name.as_str(), e.rooms))
            .collect();
        assert_eq!(subs, [("B", 3), ("C", 2)]);
    }

    #[test]
    fn deep_levels_fold() {
        let spaces = vec![
            space("!s1", "S1", &["!s2", "!r1"], None),
            space("!s2", "S2", &["!s3", "!r2"], None),
            space("!s3", "S3", &["!s4", "!r3"], None),
            space("!s4", "S4", &["!s5", "!r4"], None),
            space("!s5", "S5", &["!r5", "!r1"], None),
        ];
        let net = spaces_network(spaces, &["!r1", "!r2", "!r3", "!r4", "!r5"]);
        let s = build_spaces(&net, &[], ME, &scope("2026-03")).unwrap();
        assert_eq!(s.tree, [node(1, vec![node(1, vec![node(3, Vec::new())])])]);
        assert_eq!(s.depth, 5);
        assert_eq!(s.rooms_in_space, 5);
        assert_eq!(s.top[0].rooms, 5);
        assert_eq!(s.joined, Some(0));
        assert_eq!(s.by_period, None);
    }

    #[test]
    fn no_spaces_is_none() {
        let net = spaces_network(Vec::new(), &["!r1"]);
        assert_eq!(
            build_spaces(&net, &[sent("!r1", 3)], ME, &scope("2026")),
            None
        );
    }

    #[test]
    fn life_has_no_joined() {
        let spaces = vec![
            space("!x", "X", &["!r1"], Some("2025-03-01")),
            space("!y", "Y", &[], None),
        ];
        let mut net = spaces_network(spaces, &["!r1"]);
        net.now_ms = ms("2026-06-15");
        let inputs = [input(
            "!r1",
            DetailedPaginationStats {
                user_events: 1,
                by_year: HashMap::from([("2024".to_owned(), 1)]),
                ..Default::default()
            },
        )];
        let s = build_spaces(&net, &inputs, ME, &scope("life")).unwrap();
        assert_eq!(s.joined, None);
        assert!(s.joined_months.is_empty());
        assert_eq!(
            s.by_period,
            Some(HashMap::from([
                ("2024".to_owned(), 1),
                ("2025".to_owned(), 2),
                ("2026".to_owned(), 2),
            ]))
        );
        assert_eq!(s.messages_in_space, Some(1));
    }

    #[test]
    fn top_spaces_by_messages_then_name() {
        let spaces = vec![
            space("!f", "F", &["!a"], None),
            space("!e", "E", &["!a"], None),
            space("!d", "D", &["!b"], None),
            space("!c", "C", &["!a", "!b", "!z"], None),
            space("!bb", "B", &[], None),
            space("!aa", "A", &["!b"], None),
        ];
        let net = spaces_network(spaces, &["!a", "!b", "!z"]);
        let s = build_spaces(&net, &[sent("!a", 5), sent("!b", 2)], ME, &scope("2026-03")).unwrap();
        let top: Vec<_> = s
            .top
            .iter()
            .map(|e| (e.name.as_str(), e.rooms, e.messages))
            .collect();
        assert_eq!(
            top,
            [
                ("C", 3, 7),
                ("E", 1, 5),
                ("F", 1, 5),
                ("A", 1, 2),
                ("D", 1, 2),
                ("B", 0, 0),
            ]
        );
        assert_eq!(s.rooms_in_several, Some(2));
        assert_eq!(s.messages_in_space, Some(7));
    }

    #[test]
    fn room_versions_default_one() {
        // Task 3 records `"1"` for a create event without `room_version`.
        let mut old = room("!c", &[ME]);
        old.version = "1".to_owned();
        let net = network(vec![room("!a", &[ME]), room("!b", &[ME]), old]);
        assert_eq!(
            room_versions(&net),
            Some(HashMap::from([("10".to_owned(), 2), ("1".to_owned(), 1)]))
        );
    }
}
