//! Call counting: legacy 1:1 calls, Jitsi widgets and Element Call (MatrixRTC).
//!
//! `observe` sees every in-window event, from any sender, in any order
//! (pagination walks newest to oldest, cached events come oldest first), so it
//! only records what it sees; `finish` pairs starts and ends once the room is
//! read. Only counts and durations survive `finish`: no per-call times.
//!
//! Edge cases (stats_spec §10 leaves them to the builder):
//! - A legacy call with no hangup read (none sent, or sent after the window)
//!   ends at `min(answer + 4 h, now, window end)`.
//! - An Element Call membership with no leave ends at
//!   `min(start + expires, now, window end)`: `start` is the membership's
//!   `created_ts` when it has one (a refresh keeps it), else the event time;
//!   `expires` is the membership's `expires` field in ms (the largest
//!   deadline in a `memberships` array), else 4 h; a negative one is ignored.
//!   A later join of the same device renews it. A membership is a join only
//!   if its content has `device_id`, `application` or `focus_active`: a
//!   leave is an empty content, or `{"leave_reason": ...}`.
//! - A call started before the window start is not counted: its start is not
//!   read, a membership whose `created_ts` is before the window start is a
//!   refresh and ignored, and an end without a start is ignored.
//! - Several devices of the account in one call count once: a call runs from
//!   the first device joining to the last one leaving.
//! - Cached counts: changing the call type strings or this aggregation changes
//!   what the room cache holds, so bump `room_cache::VERSION`. Known gap: the
//!   cache freezes an ongoing call's minutes until the room's next event.

use matrix_sdk::ruma::events::AnySyncTimelineEvent;
use matrix_sdk::ruma::serde::Raw;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

// ponytail: known strings until the spike (Task 1) confirms what servers send.
/// MatrixRTC membership event types: per-user (`memberships` array) and
/// per-device state events, and MSC4354 sticky events.
const RTC_MEMBER_TYPES: &[&str] = &[
    "m.call.member",
    "org.matrix.msc3401.call.member",
    "m.rtc.member",
    "org.matrix.msc4143.rtc.member",
];
/// Widget state event type, and the `content.type` values of a Jitsi widget.
const WIDGET_TYPE: &str = "im.vector.modular.widgets";
const JITSI_WIDGET_TYPES: &[&str] = &["jitsi", "m.jitsi"];
/// Content field of MSC4354 sticky events that keys them like a state key.
const STICKY_KEY_FIELD: &str = "msc4354_sticky_key";
/// Lifetime of a membership without an `expires` field, and of an answered
/// legacy call without a hangup, in ms.
const DEFAULT_EXPIRES_MS: i64 = 14_400_000;

/// Calls started in a month, and their total duration.
#[derive(Default, Debug, PartialEq, Serialize, Deserialize, Clone, Copy)]
pub struct CallMonth {
    pub calls: i32,
    pub ms: i64,
}

/// Local month `YYYY-MM` of a ms timestamp, as `by_month` elsewhere.
#[cfg(test)]
fn month_key(ts: i64) -> Option<String> {
    use chrono::TimeZone;
    let dt = chrono::Local.timestamp_millis_opt(ts).single()?;
    Some(dt.format("%Y-%m").to_string())
}

/// Adds calls and ms to the month and hour of the call's start `ts`, and
/// keeps the longest call. Called once per call with its duration (an Element
/// Call start is recorded with 0 ms first).
fn record(c: &mut CallCounters, ts: i64, calls: i32, ms: i64) {
    use chrono::TimeZone;
    c.longest_ms = c.longest_ms.max(ms);
    let Some(dt) = chrono::Local.timestamp_millis_opt(ts).single() else {
        return;
    };
    let month = dt.format("%Y-%m").to_string();
    let hour = dt.format("%Y-%m-%dT%H").to_string();
    for (map, key) in [(&mut c.by_month, month), (&mut c.by_hour, hour)] {
        let m = map.entry(key).or_default();
        m.calls += calls;
        m.ms += ms;
    }
}

/// Call counters of one room, or summed across rooms.
#[derive(Default, Debug, PartialEq, Serialize, Deserialize)]
pub struct CallCounters {
    pub legacy_calls: usize,
    pub legacy_ms: i64,
    pub element_calls: usize,
    pub element_ms: i64,
    pub jitsi_started: usize,
    /// Calls and minutes by local month `YYYY-MM`, each call in the month it
    /// started (legacy: answered).
    pub by_month: HashMap<String, CallMonth>,
    /// Same by local hour `YYYY-MM-DDTHH`, for the stats' minute buckets.
    pub by_hour: HashMap<String, CallMonth>,
    /// Longest single call, in ms.
    pub longest_ms: i64,
    /// What `observe` saw, until `finish` pairs it. Never stored.
    #[serde(skip)]
    pending: Pending,
}

#[derive(Default, Debug, PartialEq)]
struct Pending {
    legacy: HashMap<String, LegacyCall>,
    /// The account's MatrixRTC memberships, in observation order.
    rtc: Vec<Membership>,
}

#[derive(Debug, PartialEq)]
struct Membership {
    ts: i64,
    key: String,
    /// None if left, else the join's start (`created_ts` or event time) and
    /// its expiry deadline.
    join: Option<(i64, i64)>,
}

#[derive(Default, Debug, PartialEq)]
struct LegacyCall {
    by_user: bool,
    answer_ts: Option<i64>,
    hangup_ts: Option<i64>,
}

impl CallCounters {
    pub fn add(&mut self, other: &CallCounters) {
        self.legacy_calls += other.legacy_calls;
        self.legacy_ms += other.legacy_ms;
        self.element_calls += other.element_calls;
        self.element_ms += other.element_ms;
        self.jitsi_started += other.jitsi_started;
        self.longest_ms = self.longest_ms.max(other.longest_ms);
        for (mine, theirs) in [
            (&mut self.by_month, &other.by_month),
            (&mut self.by_hour, &other.by_hour),
        ] {
            for (key, m) in theirs {
                let e = mine.entry(key.clone()).or_default();
                e.calls += m.calls;
                e.ms += m.ms;
            }
        }
    }
}

/// The parts of an event `observe` reads.
#[derive(Deserialize)]
struct CallEvent {
    state_key: Option<String>,
    #[serde(default)]
    content: serde_json::Value,
}

/// Records one in-window event. `is_user`: the account sent it.
pub fn observe(c: &mut CallCounters, raw: &Raw<AnySyncTimelineEvent>, ts: i64, is_user: bool) {
    let Ok(Some(kind)) = raw.get_field::<String>("type") else {
        return;
    };
    let legacy = matches!(
        kind.as_str(),
        "m.call.invite" | "m.call.answer" | "m.call.hangup"
    );
    let rtc = is_user && RTC_MEMBER_TYPES.contains(&kind.as_str());
    let widget = is_user && kind == WIDGET_TYPE;
    if !(legacy || rtc || widget) {
        return;
    }
    let Ok(event) = serde_json::from_str::<CallEvent>(raw.json().get()) else {
        return;
    };
    let content = &event.content;

    if legacy {
        let Some(call_id) = content.get("call_id").and_then(|v| v.as_str()) else {
            return;
        };
        let call = c.pending.legacy.entry(call_id.to_owned()).or_default();
        // The earliest answer and hangup win.
        let earliest = |old: Option<i64>| Some(old.map_or(ts, |o| o.min(ts)));
        match kind.as_str() {
            "m.call.invite" => call.by_user |= is_user,
            "m.call.answer" => {
                call.by_user |= is_user;
                call.answer_ts = earliest(call.answer_ts);
            }
            _ => call.hangup_ts = earliest(call.hangup_ts),
        }
    } else if rtc {
        // Per-user and per-device state events are keyed by state key, sticky
        // events by their sticky key, else one key per type.
        let key = event
            .state_key
            .or_else(|| {
                content
                    .get(STICKY_KEY_FIELD)
                    .and_then(|v| v.as_str())
                    .map(str::to_owned)
            })
            .unwrap_or(kind);
        // (start, deadline) of a membership object, from its created_ts and
        // expires.
        let join_of = |m: &serde_json::Value| {
            let start = m
                .get("created_ts")
                .and_then(|v| v.as_i64())
                .map_or(ts, |c| c.min(ts));
            let expires = m
                .get("expires")
                .and_then(|v| v.as_i64())
                .filter(|&e| e >= 0)
                .unwrap_or(DEFAULT_EXPIRES_MS);
            (start, start.saturating_add(expires))
        };
        let join = match content.get("memberships") {
            Some(m) => m
                .as_array()
                .and_then(|m| m.iter().map(join_of).max_by_key(|&(_, deadline)| deadline)),
            None => ["device_id", "application", "focus_active"]
                .iter()
                .any(|k| content.get(k).is_some())
                .then(|| join_of(content)),
        };
        c.pending.rtc.push(Membership { ts, key, join });
    } else if content
        .get("type")
        .and_then(|v| v.as_str())
        .is_some_and(|t| JITSI_WIDGET_TYPES.contains(&t))
    {
        c.jitsi_started += 1;
    }
}

/// Pairs what `observe` saw into counts and durations.
pub fn finish(c: &mut CallCounters, window_start_ts: Option<i64>, window_end_ts: i64) {
    let close_ts = window_end_ts.min(chrono::Utc::now().timestamp_millis());
    let pending = std::mem::take(&mut c.pending);

    for call in pending.legacy.into_values() {
        if let (true, Some(answer)) = (call.by_user, call.answer_ts) {
            c.legacy_calls += 1;
            let end = call
                .hangup_ts
                .unwrap_or_else(|| close_ts.min(answer.saturating_add(DEFAULT_EXPIRES_MS)));
            let ms = (end - answer).max(0);
            c.legacy_ms += ms;
            record(c, answer, 1, ms);
        }
    }

    // A call runs while any of the account's devices is in it, until each
    // one leaves or its membership expires.
    let mut rtc = pending.rtc;
    // A join whose call started before the window is a refresh: not ours.
    rtc.retain(|m| match (m.join, window_start_ts) {
        (Some((start, _)), Some(w)) => start >= w,
        _ => true,
    });
    rtc.sort_by_key(|m| (m.ts, m.join.is_none())); // joins first on ties
    let mut deadlines: HashMap<String, i64> = HashMap::new();
    let mut started = 0;
    for Membership { ts, key, join } in rtc {
        // Memberships that expired before this event end the call if they
        // were the last ones.
        let expired = deadlines.values().filter(|&&d| d < ts).max().copied();
        deadlines.retain(|_, d| *d >= ts);
        if let (Some(end), true) = (expired, deadlines.is_empty()) {
            let ms = (end - started).max(0);
            c.element_ms += ms;
            record(c, started, 0, ms);
        }

        let was_in_call = !deadlines.is_empty();
        // A membership already expired on arrival is a leave.
        let join = join.filter(|&(_, deadline)| deadline > ts);
        match join {
            Some((_, deadline)) => deadlines.insert(key, deadline),
            None => deadlines.remove(&key),
        };
        match (was_in_call, deadlines.is_empty()) {
            (false, false) => {
                c.element_calls += 1;
                started = ts;
                record(c, started, 1, 0);
            }
            (true, true) => {
                c.element_ms += ts - started;
                record(c, started, 0, ts - started);
            }
            _ => {}
        }
    }
    if let Some(&end) = deadlines.values().max() {
        let ms = (end.min(close_ts) - started).max(0);
        c.element_ms += ms;
        record(c, started, 0, ms);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const ME: &str = "@me:example.org";
    const BOB: &str = "@bob:example.org";
    /// A window end in the past, so `min(now, end)` is the end.
    const END: i64 = 1_700_000_000_000;
    /// A window start far before every test event.
    const START: Option<i64> = Some(END - 100_000_000);

    struct Ev {
        sender: &'static str,
        ts: i64,
        kind: &'static str,
        state_key: Option<&'static str>,
        content: serde_json::Value,
    }

    fn ev(sender: &'static str, ts: i64, kind: &'static str, content: serde_json::Value) -> Ev {
        Ev {
            sender,
            ts,
            kind,
            state_key: None,
            content,
        }
    }

    fn state(
        sender: &'static str,
        ts: i64,
        kind: &'static str,
        state_key: &'static str,
        content: serde_json::Value,
    ) -> Ev {
        Ev {
            state_key: Some(state_key),
            ..ev(sender, ts, kind, content)
        }
    }

    /// Feeds `events` newest first, as back-pagination does, then finishes.
    fn count(events: Vec<Ev>) -> CallCounters {
        count_from(events, START)
    }

    fn count_from(mut events: Vec<Ev>, window_start: Option<i64>) -> CallCounters {
        events.sort_by_key(|e| std::cmp::Reverse(e.ts));
        let mut c = CallCounters::default();
        for (i, e) in events.iter().enumerate() {
            let mut v = json!({
                "event_id": format!("$e{i}"),
                "sender": e.sender,
                "origin_server_ts": e.ts,
                "type": e.kind,
                "content": e.content,
            });
            if let Some(key) = e.state_key {
                v["state_key"] = json!(key);
            }
            let raw: Raw<AnySyncTimelineEvent> = serde_json::from_value(v).unwrap();
            observe(&mut c, &raw, e.ts, e.sender == ME);
        }
        finish(&mut c, window_start, END);
        for (name, map) in [("by_month", &c.by_month), ("by_hour", &c.by_hour)] {
            let sum = map
                .values()
                .fold((0, 0), |(n, ms), m| (n + m.calls, ms + m.ms));
            assert_eq!(
                sum,
                (
                    (c.legacy_calls + c.element_calls) as i32,
                    c.legacy_ms + c.element_ms
                ),
                "{name} totals"
            );
        }
        c
    }

    /// Local-time epoch ms of the given date and hour.
    fn local_ms(y: i32, m: u32, d: u32, h: u32) -> i64 {
        use chrono::TimeZone;
        chrono::Local
            .with_ymd_and_hms(y, m, d, h, 0, 0)
            .single()
            .unwrap()
            .timestamp_millis()
    }

    fn legacy(kind: &'static str, sender: &'static str, ts: i64) -> Ev {
        ev(
            sender,
            ts,
            kind,
            json!({ "call_id": "c1", "version": "1", "party_id": "p" }),
        )
    }

    #[test]
    fn legacy_call_answered_counts_with_minutes() {
        let c = count(vec![
            legacy("m.call.invite", ME, END - 1_000_000),
            legacy("m.call.answer", BOB, END - 940_000),
            legacy("m.call.hangup", BOB, END - 340_000),
        ]);
        assert_eq!(c.legacy_calls, 1);
        assert_eq!(c.legacy_ms, 600_000);
    }

    /// A legacy call id `id`, answered at `answer` and hung up `mins` later.
    fn legacy_call(id: &str, answer: i64, mins: i64) -> Vec<Ev> {
        let c = json!({ "call_id": id, "version": "1", "party_id": "p" });
        vec![
            ev(ME, answer - 1000, "m.call.invite", c.clone()),
            ev(BOB, answer, "m.call.answer", c.clone()),
            ev(BOB, answer + mins * 60_000, "m.call.hangup", c),
        ]
    }

    #[test]
    fn longest_call_kept() {
        let mut events = legacy_call("a", END - 50_000_000, 10);
        events.extend(legacy_call("b", END - 40_000_000, 30));
        events.push(state(
            ME,
            END - 30_000_000,
            "m.call.member",
            "_@me:example.org_D1",
            json!({ "device_id": "D1", "application": "m.call" }),
        ));
        events.push(state(
            ME,
            END - 30_000_000 + 20 * 60_000,
            "m.call.member",
            "_@me:example.org_D1",
            json!({}),
        ));
        let c = count(events);
        assert_eq!(c.longest_ms, 30 * 60_000);

        let mut a = CallCounters {
            longest_ms: 5,
            ..Default::default()
        };
        a.add(&CallCounters {
            longest_ms: 9,
            ..Default::default()
        });
        a.add(&CallCounters {
            longest_ms: 2,
            ..Default::default()
        });
        assert_eq!(a.longest_ms, 9);
    }

    #[test]
    fn by_hour_keys_call_start() {
        let start = local_ms(2026, 3, 2, 21) + 50 * 60_000;
        let c = count_from(legacy_call("a", start, 20), Some(start - 10_000_000));
        let hours: Vec<_> = c.by_hour.iter().collect();
        assert_eq!(
            hours,
            vec![(
                &"2026-03-02T21".to_string(),
                &CallMonth {
                    calls: 1,
                    ms: 20 * 60_000
                }
            )]
        );
    }

    #[test]
    fn legacy_call_never_answered_is_not_counted() {
        let c = count(vec![
            legacy("m.call.invite", ME, END - 1_000_000),
            legacy("m.call.hangup", ME, END - 940_000),
        ]);
        assert_eq!(c, CallCounters::default());
    }

    #[test]
    fn legacy_call_between_others_is_not_counted() {
        let c = count(vec![
            legacy("m.call.invite", "@carol:example.org", END - 1_000_000),
            legacy("m.call.answer", BOB, END - 940_000),
        ]);
        assert_eq!(c.legacy_calls, 0);
    }

    fn widget(sender: &'static str, kind: &str) -> Ev {
        state(
            sender,
            END - 1000,
            WIDGET_TYPE,
            "jitsi_1",
            json!({ "type": kind, "url": "https://meet.example.org", "name": "Jitsi" }),
        )
    }

    #[test]
    fn jitsi_widget_by_me_counts_started() {
        let c = count(vec![widget(ME, "jitsi")]);
        assert_eq!(c.jitsi_started, 1);
        let c = count(vec![widget(ME, "m.jitsi")]);
        assert_eq!(c.jitsi_started, 1);
        let c = count(vec![widget(ME, "m.custom")]);
        assert_eq!(c.jitsi_started, 0, "not a Jitsi widget");
    }

    #[test]
    fn jitsi_widget_by_someone_else_is_not_counted() {
        let c = count(vec![widget(BOB, "jitsi")]);
        assert_eq!(c.jitsi_started, 0);
    }

    fn member(device: &'static str, ts: i64, joined: bool) -> Ev {
        let content = if joined {
            json!({ "application": "m.call", "call_id": "", "device_id": device, "scope": "m.room" })
        } else {
            json!({})
        };
        state(ME, ts, "org.matrix.msc3401.call.member", device, content)
    }

    #[test]
    fn element_call_join_leave_two_devices_counts_once() {
        let t = END - 1_000_000;
        let c = count(vec![
            member("_@me:example.org_A", t, true),
            member("_@me:example.org_B", t + 60_000, true),
            member("_@me:example.org_A", t + 120_000, false),
            member("_@me:example.org_B", t + 600_000, false),
        ]);
        assert_eq!(c.element_calls, 1);
        assert_eq!(c.element_ms, 600_000);
    }

    #[test]
    fn element_call_rejoin_counts_twice_and_others_are_ignored() {
        let t = END - 1_000_000;
        let mut bob = member("_@bob:example.org_X", t, true);
        bob.sender = BOB;
        let c = count(vec![
            bob,
            member("_@me:example.org_A", t, true),
            member("_@me:example.org_A", t + 60_000, false),
            member("_@me:example.org_A", t + 120_000, true),
            member("_@me:example.org_A", t + 180_000, false),
        ]);
        assert_eq!(c.element_calls, 2);
        assert_eq!(c.element_ms, 120_000);
    }

    #[test]
    fn element_call_per_user_memberships_and_sticky_events() {
        let t = END - 1_000_000;
        let memberships = |devices: &[&str]| json!({ "memberships": devices.iter().map(|d| json!({ "device_id": d, "call_id": "" })).collect::<Vec<_>>() });
        let c = count(vec![
            state(ME, t, "m.call.member", ME, memberships(&["A"])),
            state(
                ME,
                t + 30_000,
                "m.call.member",
                ME,
                memberships(&["A", "B"]),
            ),
            state(ME, t + 60_000, "m.call.member", ME, memberships(&[])),
            ev(
                ME,
                t + 100_000,
                "org.matrix.msc4143.rtc.member",
                json!({ "msc4354_sticky_key": "k", "application": { "type": "m.call" } }),
            ),
            ev(
                ME,
                t + 160_000,
                "org.matrix.msc4143.rtc.member",
                json!({ "msc4354_sticky_key": "k" }),
            ),
        ]);
        assert_eq!(c.element_calls, 2);
        assert_eq!(c.element_ms, 60_000 + 60_000);
    }

    #[test]
    fn element_call_leave_with_reason_is_a_leave() {
        let t = END - 1_000_000;
        let lost = |ts| {
            state(
                ME,
                ts,
                "org.matrix.msc3401.call.member",
                "_@me:example.org_A",
                json!({ "leave_reason": "m.lost_connection" }),
            )
        };
        let c = count(vec![
            member("_@me:example.org_A", t, true),
            lost(t + 300_000),
        ]);
        assert_eq!(c.element_calls, 1);
        assert_eq!(c.element_ms, 300_000);

        let c = count(vec![lost(t)]);
        assert_eq!(c, CallCounters::default());
    }

    #[test]
    fn element_call_expiry_counts_from_created_ts() {
        const HOUR: i64 = 3_600_000;
        // Refreshed 3 h after creation with expires 5 h, never left: ends
        // 5 h after the creation, not after the refresh.
        let created = END - 10 * HOUR;
        let mut m = member("_@me:example.org_A", created + 3 * HOUR, true);
        m.content["created_ts"] = json!(created);
        m.content["expires"] = json!(5 * HOUR);
        let c = count(vec![m]);
        assert_eq!(c.element_calls, 1);
        assert_eq!(c.element_ms, 2 * HOUR);
    }

    #[test]
    fn element_call_membership_expired_on_arrival_is_a_leave() {
        const HOUR: i64 = 3_600_000;
        let created = END - 10 * HOUR;
        let mut m = member("_@me:example.org_A", created + 6 * HOUR, true);
        m.content["created_ts"] = json!(created);
        m.content["expires"] = json!(5 * HOUR);
        assert_eq!(count(vec![m]), CallCounters::default());
    }

    #[test]
    fn element_call_refresh_of_a_call_started_before_the_window_is_ignored() {
        let mut m = member("_@me:example.org_A", END - 1_000_000, true);
        m.content["created_ts"] = json!(START.unwrap() - 1);
        let c = count(vec![m]);
        assert_eq!(c, CallCounters::default());
    }

    #[test]
    fn call_without_end_is_capped_at_window_end() {
        let c = count(vec![member("_@me:example.org_A", END - 120_000, true)]);
        assert_eq!(c.element_calls, 1);
        assert_eq!(c.element_ms, 120_000);

        let c = count(vec![
            legacy("m.call.invite", BOB, END - 300_000),
            legacy("m.call.answer", ME, END - 60_000),
        ]);
        assert_eq!(c.legacy_calls, 1);
        assert_eq!(c.legacy_ms, 60_000);
    }

    #[test]
    fn element_call_without_leave_is_capped_at_expiry() {
        const HOUR: i64 = 3_600_000;
        let c = count(vec![member("_@me:example.org_A", END - 10 * HOUR, true)]);
        assert_eq!(c.element_ms, 14_400_000, "default expiry: 4 h");

        let mut short = member("_@me:example.org_A", END - 10 * HOUR, true);
        short.content["expires"] = json!(HOUR);
        let c = count(vec![short]);
        assert_eq!(c.element_ms, HOUR);

        // A device that never left, then a new call later: two calls.
        let c = count(vec![
            member("_@me:example.org_A", END - 10 * HOUR, true),
            member("_@me:example.org_A", END - 2 * HOUR, true),
            member("_@me:example.org_A", END - HOUR, false),
        ]);
        assert_eq!(c.element_calls, 2);
        assert_eq!(c.element_ms, 4 * HOUR + HOUR);
    }

    #[test]
    fn element_call_expires_out_of_range_is_safe() {
        const HOUR: i64 = 3_600_000;
        let joined = |expires: i64| {
            let mut e = member("_@me:example.org_A", END - 10 * HOUR, true);
            e.content["expires"] = json!(expires);
            count(vec![e])
        };
        assert_eq!(joined(-1).element_ms, 4 * HOUR, "ignored: default 4 h");
        assert_eq!(
            joined(i64::MAX).element_ms,
            10 * HOUR,
            "capped at window end"
        );
    }

    #[test]
    fn legacy_call_without_hangup_is_capped_at_four_hours() {
        const HOUR: i64 = 3_600_000;
        let c = count(vec![
            legacy("m.call.invite", BOB, END - 10 * HOUR),
            legacy("m.call.answer", ME, END - 9 * HOUR),
        ]);
        assert_eq!(c.legacy_calls, 1);
        assert_eq!(c.legacy_ms, 4 * HOUR);
    }

    #[test]
    fn legacy_call_lands_in_its_answer_month() {
        let c = count(vec![
            legacy("m.call.invite", ME, END - 1_000_000),
            legacy("m.call.answer", BOB, END - 940_000),
            legacy("m.call.hangup", BOB, END - 340_000),
        ]);
        let month = month_key(END - 940_000).unwrap();
        assert_eq!(
            c.by_month,
            HashMap::from([(
                month,
                CallMonth {
                    calls: 1,
                    ms: 600_000
                }
            )])
        );
    }

    #[test]
    fn element_call_across_a_month_boundary_counts_in_its_start_month() {
        let start = local_ms(2023, 10, 31, 23);
        let end = local_ms(2023, 11, 1, 1);
        let c = count_from(
            vec![
                member("_@me:example.org_A", start, true),
                member("_@me:example.org_A", end, false),
            ],
            Some(start - 1),
        );
        assert_eq!(c.element_ms, end - start);
        assert_eq!(
            c.by_month,
            HashMap::from([(
                month_key(start).unwrap(),
                CallMonth {
                    calls: 1,
                    ms: end - start
                }
            )])
        );
    }

    #[test]
    fn add_merges_months() {
        let month = |calls, ms| HashMap::from([("2024-01".to_owned(), CallMonth { calls, ms })]);
        let mut a = CallCounters {
            by_month: month(1, 10),
            ..Default::default()
        };
        a.add(&CallCounters {
            by_month: month(2, 5),
            ..Default::default()
        });
        a.add(&CallCounters {
            by_month: HashMap::from([("2024-02".to_owned(), CallMonth { calls: 1, ms: 1 })]),
            ..Default::default()
        });
        assert_eq!(a.by_month["2024-01"], CallMonth { calls: 3, ms: 15 });
        assert_eq!(a.by_month["2024-02"], CallMonth { calls: 1, ms: 1 });
    }

    #[test]
    fn add_sums_counters() {
        let counters = || CallCounters {
            legacy_calls: 1,
            legacy_ms: 10,
            element_calls: 2,
            element_ms: 20,
            jitsi_started: 3,
            ..Default::default()
        };
        let mut a = counters();
        a.add(&counters());
        assert_eq!(
            (
                a.legacy_calls,
                a.legacy_ms,
                a.element_calls,
                a.element_ms,
                a.jitsi_started
            ),
            (2, 20, 4, 40, 6)
        );
    }
}
