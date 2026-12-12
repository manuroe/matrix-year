use super::html::busiest_hour;
use super::md::{duration, format_number, percent};
use crate::stats::{ScopeKind, Stats};
use std::collections::HashMap;
use std::ops::RangeInclusive;

// Rule thresholds, also shown in the "Who" details.
pub(super) const NIGHT_SHARE: f64 = 0.20;
pub(super) const EARLY_SHARE: f64 = 0.25;
pub(super) const WEEKEND_SHARE: f64 = 0.40;
pub(super) const EVENING_HOURS: RangeInclusive<usize> = 18..=23;
pub(super) const THREAD_SHARE: f64 = 0.30;
pub(super) const REPLY_SHARE: f64 = 0.15;
pub(super) const CALL_MINUTES: i32 = 600;
/// Quiet Reader: silent rooms at least this many times the active rooms.
pub(super) const QUIET_RATIO: i32 = 2;
pub(super) const EDIT_SHARE: f64 = 0.10;

/// "The {time} {role}" plus the facts that decided it, for the "Who" card.
pub struct Persona {
    pub name: String,
    /// The rules that matched, e.g. `Evening` and `Replier`.
    pub time: &'static str,
    pub role: &'static str,
    /// At most 4 sentences, each a fact from the stats.
    pub reasons: Vec<String>,
}

/// Derived from stats, never stored. Fixed rules, first match wins in each part:
///
/// - Time: `Night` if `night_owl_share >= 0.20`; `Early` if hours 05-08 hold `>= 0.25` of
///   `by_hour`; `Weekend` if `weekend_share >= 0.40` (not for a day); `Evening` if the busiest hour is 18-23;
///   else `Daytime`.
/// - Role: `Thread Weaver` if `threads.share >= 0.30`; `Replier` if
///   `replies_sent / messages_sent >= 0.15`; `Reactor` if `reactions_given >= messages_sent`;
///   `Caller` if `calls.minutes >= 600`; `Quiet Reader` if
///   `lurking_rooms + unopened_rooms >= 2 * active_rooms`; `Editor` if
///   `edits / messages_sent >= 0.10`; else `Talker`.
///
/// Reasons: one per deciding fact, plus an edits line when there are edits.
/// None when no message was sent.
pub fn persona(stats: &Stats) -> Option<Persona> {
    let messages = stats.summary.messages_sent;
    if messages <= 0 {
        return None;
    }
    let sent = f64::from(messages);
    let fun = stats.fun.as_ref();
    let count = |f: fn(&crate::stats::Fun) -> Option<i32>| fun.and_then(f).unwrap_or(0);
    let by_hour = stats.activity.as_ref().and_then(|a| a.by_hour.as_ref());
    let busiest = by_hour.and_then(busiest_hour);
    let early = by_hour.and_then(early_share);
    let busiest_line = |h: usize| format!("{h:02}:00 is your busiest hour");
    let mut reasons = Vec::new();

    let night = fun
        .and_then(|f| f.night_owl_share)
        .filter(|s| *s >= NIGHT_SHARE);
    let weekend = fun
        .and_then(|f| f.weekend_share)
        .filter(|s| *s >= WEEKEND_SHARE && stats.scope.kind != ScopeKind::Day);
    let time = if let Some(share) = night {
        reasons.push(format!(
            "{} of your messages land between 00:00 and 06:00",
            percent(share)
        ));
        "Night"
    } else if let Some(share) = early.filter(|s| *s >= EARLY_SHARE) {
        reasons.push(format!(
            "{} of your messages land between 05:00 and 09:00",
            percent(share)
        ));
        "Early"
    } else if let Some(share) = weekend {
        reasons.push(format!(
            "{} of your messages land on weekends",
            percent(share)
        ));
        "Weekend"
    } else if let Some(h) = busiest.filter(|h| EVENING_HOURS.contains(h)) {
        reasons.push(busiest_line(h));
        "Evening"
    } else {
        reasons.extend(busiest.map(busiest_line));
        "Daytime"
    };

    let replies = count(|f| f.replies_sent);
    let reactions = count(|f| f.reactions_given);
    let edits = count(|f| f.edits);
    let quiet = count(|f| f.lurking_rooms) + count(|f| f.unopened_rooms);
    let call_minutes = stats.calls.as_ref().map_or(0, |c| c.minutes);
    let threads = stats.threads.as_ref().and_then(|t| t.share);
    let role = if let Some(share) = threads.filter(|s| *s >= THREAD_SHARE) {
        reasons.push(format!(
            "{} of your messages are in threads",
            percent(share)
        ));
        "Thread Weaver"
    } else if f64::from(replies) / sent >= REPLY_SHARE {
        reasons.push(format!(
            "1 message in {} is a reply",
            (sent / f64::from(replies)).round().max(1.0)
        ));
        "Replier"
    } else if reactions >= messages {
        reasons.push(format!(
            "{} reactions given for {} messages",
            format_number(reactions),
            format_number(messages)
        ));
        "Reactor"
    } else if call_minutes >= CALL_MINUTES {
        reasons.push(format!("{} on calls", duration(call_minutes)));
        "Caller"
    } else if quiet > 0 && quiet >= QUIET_RATIO.saturating_mul(stats.summary.active_rooms) {
        reasons.push(format!(
            "{} rooms followed in silence, {} where you talked",
            format_number(quiet),
            format_number(stats.summary.active_rooms)
        ));
        "Quiet Reader"
    } else if f64::from(edits) / sent >= EDIT_SHARE {
        // The edits line below is the reason.
        "Editor"
    } else {
        "Talker"
    };
    if edits > 0 {
        let take = if edits <= messages {
            format!(
                "1 message in {} gets a second take",
                (sent / f64::from(edits)).round()
            )
        } else {
            "more edits than messages".to_owned()
        };
        reasons.push(format!("{} edits: {take}", format_number(edits)));
    }

    Some(Persona {
        name: format!("The {time} {role}"),
        time,
        role,
        reasons,
    })
}

/// Share of `by_hour` in hours 05-08; None when it is empty.
pub(super) fn early_share(by_hour: &HashMap<String, i32>) -> Option<f64> {
    let at = |hour: usize| by_hour.get(&format!("{hour:02}")).copied().unwrap_or(0);
    let total: i32 = (0..24).map(at).sum();
    (total > 0).then(|| f64::from((5..=8).map(at).sum::<i32>()) / f64::from(total))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn example() -> Stats {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/stats/example-stats.json");
        Stats::load_from_file(&path).unwrap()
    }

    #[test]
    fn alice_is_the_evening_replier() {
        let p = persona(&example()).unwrap();
        assert_eq!(p.name, "The Evening Replier");
        assert_eq!(
            p.reasons,
            [
                "21:00 is your busiest hour",
                "1 message in 6 is a reply",
                "386 edits: 1 message in 13 gets a second take",
            ]
        );
    }

    #[test]
    fn zero_messages_has_no_persona() {
        let mut stats = example();
        stats.summary.messages_sent = 0;
        assert!(persona(&stats).is_none());
    }

    #[test]
    fn night_share_wins_time_part() {
        let mut stats = example();
        let fun = stats.fun.as_mut().unwrap();
        fun.night_owl_share = Some(0.25);
        fun.weekend_share = Some(0.5);
        let p = persona(&stats).unwrap();
        assert_eq!(p.name, "The Night Replier");
        assert_eq!(
            p.reasons[0],
            "25% of your messages land between 00:00 and 06:00"
        );
        assert!(p.reasons.len() <= 4);
    }

    #[test]
    fn day_scope_has_no_weekend_persona() {
        let mut stats = example();
        stats.scope.kind = ScopeKind::Day;
        let fun = stats.fun.as_mut().unwrap();
        fun.night_owl_share = Some(0.0);
        fun.weekend_share = Some(1.0);
        stats.activity.as_mut().unwrap().by_hour = None;
        assert!(!persona(&stats).unwrap().name.contains("Weekend"));
        stats.scope.kind = ScopeKind::Year;
        assert!(persona(&stats).unwrap().name.contains("Weekend"));
    }

    #[test]
    fn many_edits_never_read_one_in_zero() {
        let mut stats = example();
        stats.summary.messages_sent = 2;
        stats.fun.as_mut().unwrap().edits = Some(5);
        let p = persona(&stats).unwrap();
        assert!(
            p.reasons.iter().all(|r| !r.contains("in 0")),
            "{:?}",
            p.reasons
        );
        assert!(p
            .reasons
            .last()
            .unwrap()
            .contains("more edits than messages"));
    }
}
