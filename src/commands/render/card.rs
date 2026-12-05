use super::html::{busiest_hour, esc, WEEKDAYS};
use super::md::{finer, format_number, scope_label};
use crate::stats::*;
use anyhow::Result;
use std::collections::HashMap;

const FONT: &str = "system-ui,-apple-system,'Segoe UI',Roboto,'Helvetica Neue',sans-serif";

/// Render a shareable summary card: one self-contained 1080×1920 SVG (story format).
///
/// Counts only, so it is safe to post publicly: no room names, no DM partners, no user ID, no
/// display name, no links. `full` is ignored: the card never shows the extended stats
/// (stats_spec §7), so both modes give the same card.
pub fn render(stats: &Stats, _full: bool) -> Result<String> {
    let period = match stats.scope.kind {
        ScopeKind::Year => "year",
        ScopeKind::Month => "month",
        ScopeKind::Week => "week",
        ScopeKind::Day => "day",
        ScopeKind::Life => "life",
    };
    let kpis = kpis(stats);

    let mut out = String::new();
    out.push_str(&format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"1080\" height=\"1920\" viewBox=\"0 0 1080 1920\" \
         role=\"img\" font-family=\"{FONT}\" fill=\"#fff\">\n"
    ));
    out.push_str(&format!(
        "<title>My {period} on Matrix: {}</title>\n",
        esc(&kpis
            .iter()
            .map(|(value, label)| format!("{value} {label}"))
            .collect::<Vec<_>>()
            .join(", "))
    ));
    // Same gradient as the story card of design A: purple top left, orange bottom right.
    out.push_str(
        "<defs>\n\
         <radialGradient id=\"tl\" gradientUnits=\"userSpaceOnUse\" cx=\"0\" cy=\"0\" r=\"1150\">\
         <stop offset=\"0\" stop-color=\"#7b2ff7\"/><stop offset=\"1\" stop-color=\"#7b2ff7\" stop-opacity=\"0\"/></radialGradient>\n\
         <radialGradient id=\"br\" gradientUnits=\"userSpaceOnUse\" cx=\"1080\" cy=\"1920\" r=\"1150\">\
         <stop offset=\"0\" stop-color=\"#ff9a3c\"/><stop offset=\"1\" stop-color=\"#ff9a3c\" stop-opacity=\"0\"/></radialGradient>\n\
         </defs>\n\
         <rect width=\"1080\" height=\"1920\" fill=\"#2a0b45\"/>\n\
         <rect width=\"1080\" height=\"1920\" fill=\"url(#tl)\"/>\n\
         <rect width=\"1080\" height=\"1920\" fill=\"url(#br)\"/>\n",
    );

    // Escape after upper-casing, or "&amp;" would become "&AMP;".
    out.push_str(&format!(
        "<text x=\"72\" y=\"150\" font-size=\"36\" font-weight=\"700\" letter-spacing=\"5\" fill-opacity=\".85\">MATRIX · {}</text>\n",
        esc(&scope_label(&stats.scope).to_uppercase())
    ));
    out.push_str(&format!(
        "<text font-size=\"128\" font-weight=\"800\" letter-spacing=\"-4\">\
         <tspan x=\"72\" y=\"340\">My {period},</tspan><tspan x=\"72\" y=\"470\">wrapped.</tspan></text>\n"
    ));

    for (i, (value, label)) in kpis.iter().enumerate() {
        let x = 72 + (i % 2) * 480;
        let y = 580 + (i / 2) * 224;
        // ponytail: shrink long values (over a million) instead of measuring text.
        let size = if value.chars().count() > 7 { 60 } else { 80 };
        out.push_str(&format!(
            "<rect x=\"{x}\" y=\"{y}\" width=\"456\" height=\"200\" rx=\"36\" fill-opacity=\".1\"/>\
             <text x=\"{}\" y=\"{}\" font-size=\"{size}\" font-weight=\"800\">{}</text>\
             <text x=\"{}\" y=\"{}\" font-size=\"34\" fill-opacity=\".8\">{}</text>\n",
            x + 40,
            y + 112,
            esc(value),
            x + 40,
            y + 165,
            esc(label)
        ));
    }

    if let Some((caption, bars)) = series(stats) {
        chart(&mut out, caption, &bars);
    }

    out.push_str(
        "<text x=\"72\" y=\"1840\" font-size=\"30\" fill-opacity=\".7\">Made with matrix-year</text>\n</svg>\n",
    );
    Ok(out)
}

/// Up to six (value, label) figures, in priority order, from the fields present.
fn kpis(stats: &Stats) -> Vec<(String, &'static str)> {
    let fun = stats.fun.as_ref();
    let reactions = stats.reactions.as_ref();
    // ponytail: a reaction key can be any text or an mxc:// image; 8 chars keeps emoji
    // (ZWJ sequences too) and drops most text. Exact emoji detection needs a new crate.
    let top_reaction = reactions
        .and_then(|r| r.top_emojis.as_ref()?.first())
        .map(|e| e.emoji.clone())
        .filter(|e| e.chars().count() <= 8);
    let by_hour = stats.activity.as_ref().and_then(|a| a.by_hour.as_ref());
    let days = |n: i32| format!("{} day{}", format_number(n), if n == 1 { "" } else { "s" });
    // A day report has one day: no day counts.
    let days_apart = finer(ScopeKind::Day, &stats.scope.kind);

    let candidates = [
        Some((format_number(stats.summary.messages_sent), "messages")),
        stats
            .coverage
            .days_active
            .filter(|_| days_apart)
            .map(|n| (format_number(n), "active days")),
        Some((format_number(stats.summary.active_rooms), "active rooms")),
        by_hour
            .and_then(busiest_hour)
            .map(|h| (format!("{h:02}:00"), "favorite hour")),
        top_reaction.map(|e| (e, "top reaction")),
        fun.and_then(|f| f.longest_streak_days)
            .filter(|_| days_apart)
            .map(|n| (days(n), "longest streak")),
        reactions
            .and_then(|r| r.total)
            .map(|n| (format_number(n), "reactions received")),
        stats
            .threads
            .as_ref()
            .and_then(|t| t.started)
            .map(|n| (format_number(n), "threads started")),
    ];
    candidates.into_iter().flatten().take(6).collect()
}

/// The activity series that fits the scope, as (caption, counts). None when absent or all zero.
fn series(stats: &Stats) -> Option<(&'static str, Vec<i32>)> {
    let activity = stats.activity.as_ref()?;
    let pick = |map: &Option<HashMap<String, i32>>, keys: Vec<String>| {
        let map = map.as_ref()?;
        Some(
            keys.iter()
                .map(|k| map.get(k).copied().unwrap_or(0))
                .collect::<Vec<_>>(),
        )
    };
    let padded = |range: std::ops::RangeInclusive<i32>| -> Vec<String> {
        range.map(|n| format!("{n:02}")).collect()
    };
    let (caption, bars) = match stats.scope.kind {
        ScopeKind::Year | ScopeKind::Life => (
            "Messages by month",
            pick(&activity.by_month, padded(1..=12))?,
        ),
        ScopeKind::Month => ("Messages by day", pick(&activity.by_day, padded(1..=31))?),
        ScopeKind::Week => (
            "Messages by weekday",
            pick(
                &activity.by_weekday,
                WEEKDAYS.iter().map(|d| d.to_string()).collect(),
            )?,
        ),
        ScopeKind::Day => ("Messages by hour", pick(&activity.by_hour, padded(0..=23))?),
    };
    bars.iter().any(|n| *n > 0).then_some((caption, bars))
}

/// Column chart between y=1340 and the 1700 baseline; the tallest bars stay opaque and the
/// first of them carries its value.
fn chart(out: &mut String, caption: &str, bars: &[i32]) {
    const LEFT: f64 = 72.0;
    const WIDTH: f64 = 936.0;
    const BASELINE: f64 = 1700.0;
    const MAX_BAR: f64 = 300.0;
    let top = bars.iter().copied().max().unwrap_or(0);
    let slot = WIDTH / bars.len() as f64;
    let width = slot * 0.7;
    let radius = (width / 2.0).min(8.0);

    out.push_str(&format!(
        "<text x=\"72\" y=\"1320\" font-size=\"34\" fill-opacity=\".8\">{caption}</text>\n"
    ));
    let mut labelled = false;
    for (i, n) in bars.iter().enumerate() {
        let height = (*n as f64 / top.max(1) as f64 * MAX_BAR).max(4.0);
        let x = LEFT + i as f64 * slot + (slot - width) / 2.0;
        let y = BASELINE - height;
        let opacity = if *n == top { "1" } else { ".38" };
        out.push_str(&format!(
            "<rect x=\"{x:.1}\" y=\"{y:.1}\" width=\"{width:.1}\" height=\"{height:.1}\" rx=\"{radius:.1}\" fill-opacity=\"{opacity}\"/>\n"
        ));
        if *n == top && !labelled {
            labelled = true;
            out.push_str(&format!(
                "<text x=\"{:.1}\" y=\"{:.1}\" font-size=\"32\" font-weight=\"700\" text-anchor=\"middle\">{}</text>\n",
                x + width / 2.0,
                y - 14.0,
                format_number(*n)
            ));
        }
    }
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
    fn example_card_is_deterministic_and_self_contained() {
        // Each load gets its own HashMap seeds, so equal output means no iteration-order leak.
        let first = render(&example(), true).unwrap();
        assert_eq!(first, render(&example(), true).unwrap());
        assert_eq!(first, render(&example(), false).unwrap());

        assert!(first.starts_with(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"1080\" height=\"1920\""
        ));
        assert!(first.ends_with("</svg>\n"));
        assert_eq!(first.matches("fill-opacity=\".1\"").count(), 6);
        assert!(first.contains(">4,832</text>"));
        assert!(first.contains(">21:00</text>"));
        assert!(first.contains(">Messages by month</text>"));
        for remote in ["<script", "<image", "href", "https://", "@import"] {
            assert!(!first.contains(remote), "found {remote}");
        }
    }

    #[test]
    fn card_holds_no_names_or_ids() {
        let stats = example();
        let card = render(&stats, true).unwrap();
        let mut private = vec![stats.account.user_id.clone(), "example.org".to_string()];
        private.extend(stats.account.display_name.clone());
        let rooms = stats.rooms.as_ref().and_then(|r| r.top.as_ref()).unwrap();
        let thread_rooms = stats
            .threads
            .as_ref()
            .and_then(|t| t.top_rooms.as_ref())
            .unwrap();
        private.extend(
            rooms
                .iter()
                .chain(thread_rooms)
                .filter_map(|r| r.name.clone()),
        );
        for text in private {
            assert!(!card.contains(&text), "card leaks {text}");
        }
    }

    #[test]
    fn card_escapes_strings_from_stats() {
        let stats: Stats = serde_json::from_value(serde_json::json!({
            "schema_version": 3,
            "scope": { "type": "year", "key": "2026", "label": "<b>a&b</b>" },
            "generated_at": "2026-12-20",
            "account": { "user_id": "@a:example.org", "rooms_total": 1 },
            "coverage": { "from": "2026-01-01", "to": "2026-12-31" },
            "summary": { "messages_sent": 3, "active_rooms": 1 },
            "reactions": { "top_emojis": [{ "emoji": "<i>&", "count": 1 }] }
        }))
        .unwrap();
        let card = render(&stats, false).unwrap();
        assert!(!card.contains("<b>") && !card.contains("<i>"));
        assert!(card.contains("MATRIX · &lt;B&gt;A&amp;B&lt;/B&gt;"));
        assert!(card.contains(">&lt;i&gt;&amp;</text>"));

        // Text reactions and mxc:// images stay off the card.
        let mut stats = stats;
        stats
            .reactions
            .as_mut()
            .unwrap()
            .top_emojis
            .as_mut()
            .unwrap()[0]
            .emoji = "mxc://example.org/abc".to_string();
        assert!(!render(&stats, false).unwrap().contains("mxc"));
    }
}
