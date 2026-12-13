use super::md::{
    call_facts, federation_facts, finer, format_number, fun_facts, has_received, scope_label,
    scope_phrase, space_facts, space_top, utd_text,
};
use crate::stats::*;
use anyhow::Result;
use chrono::Datelike;
use std::collections::HashMap;

pub(super) const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
pub(super) const WEEKDAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

// "Annual report" look: paper tones, serif headings from system stacks, one teal accent.
const STYLE: &str = "\
:root{color-scheme:light dark;--paper:#fffdf8;--bg:#f7f5f0;--fg:#1d1d1f;--muted:#6a6862;--line:#e2ddd2;\
--accent:#0a7d61;--dm:#0a7d61;--private:#5550c8;--public:#c46a05;\
--serif:ui-serif,\"Iowan Old Style\",\"Palatino Linotype\",Palatino,Georgia,\"Times New Roman\",serif;\
--sans:system-ui,-apple-system,\"Segoe UI\",Roboto,\"Helvetica Neue\",sans-serif}
@media (prefers-color-scheme:dark){:root{--paper:#1a1a1d;--bg:#121214;--fg:#ececf0;--muted:#a09f9a;\
--line:#2f2f34;--accent:#35c79d;--dm:#35c79d;--private:#9490f2;--public:#f0a441}}
*{box-sizing:border-box}
body{margin:0;background:var(--paper);color:var(--fg);font:16px/1.55 var(--sans)}
main{max-width:760px;margin:0 auto;padding:48px 24px 64px;counter-reset:chapter}
a{color:var(--accent)}
h1,h2{font-family:var(--serif);font-weight:600;letter-spacing:-.01em}
.masthead{display:flex;justify-content:space-between;gap:12px;font-size:.75rem;text-transform:uppercase;\
letter-spacing:.16em;color:var(--muted);border-bottom:1px solid var(--fg);padding-bottom:8px}
h1{font-size:clamp(2.1rem,5vw,3.1rem);line-height:1.05;margin:22px 0 10px}
.byline{color:var(--muted);font-size:.9rem;margin:0 0 28px}
.lede{font-family:var(--serif);font-size:1.35rem;line-height:1.5;margin:0 0 32px}
.lede strong{color:var(--accent)}
.figures{display:grid;grid-template-columns:repeat(auto-fit,minmax(140px,1fr));border-top:1px solid var(--line);\
border-bottom:1px solid var(--line);margin-bottom:12px}
.figures div{padding:16px 12px;border-left:1px solid var(--line)}
.figures div:first-child{border-left:0;padding-left:0}
.figures b{display:block;font-family:var(--serif);font-size:2.1rem;font-weight:600;line-height:1.1;\
font-variant-numeric:tabular-nums lining-nums}
.figures span{font-size:.8rem;color:var(--muted)}
.note{font-size:.85rem;color:var(--muted)}
section{margin-top:52px}
h2{font-size:1.6rem;margin:0 0 4px;display:flex;gap:12px;align-items:baseline}
h2::before{counter-increment:chapter;content:counter(chapter,upper-roman);font:500 .75rem var(--sans);\
letter-spacing:.12em;color:var(--muted)}
p.intro{color:var(--muted);margin:0 0 18px}
h3{font-size:.78rem;text-transform:uppercase;letter-spacing:.1em;color:var(--muted);margin:28px 0 10px;font-weight:600}
ul.hbars{list-style:none;margin:0;padding:0}
.hbars li{display:grid;grid-template-columns:150px 1fr 110px;gap:12px;align-items:center;padding:5px 0}
.hbars .name{overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.hbars .bar{display:block;height:10px;border-radius:2px;background:var(--accent)}
.hbars .val{text-align:right;font-variant-numeric:tabular-nums;color:var(--muted);font-size:.85rem}
.peaks{display:grid;grid-template-columns:repeat(auto-fit,minmax(130px,1fr));gap:14px}
.peaks div{border-top:2px solid var(--accent);padding-top:8px}
.peaks b{display:block;font-family:var(--serif);font-size:1.15rem;font-weight:600}
.peaks span{font-size:.8rem;color:var(--muted)}
.heat{display:grid;grid-template-columns:repeat(24,1fr);gap:2px}
.heat i{aspect-ratio:1/1.6;border-radius:2px;background:var(--accent)}
.cal{display:grid;grid-template-rows:repeat(7,1fr);grid-auto-flow:column;grid-auto-columns:1fr;gap:2px}
.cal i{aspect-ratio:1;border-radius:2px;background:var(--line);opacity:.5}
.cal i.on{background:var(--accent)}
.heatlab{display:grid;grid-template-columns:repeat(4,1fr);font-size:.72rem;color:var(--muted);margin-top:4px}
.emoji-row{display:grid;grid-template-columns:repeat(auto-fit,minmax(90px,1fr));gap:10px;text-align:center}
.emoji-row div{background:var(--bg);border:1px solid var(--line);border-radius:10px;padding:10px 4px}
.emoji-row span{display:block;font-size:1.8rem;overflow:hidden;text-overflow:ellipsis}
table{width:100%;border-collapse:collapse;font-variant-numeric:tabular-nums;font-size:.92rem}
th,td{text-align:left;padding:7px 6px;border-bottom:1px solid var(--line)}
th{color:var(--muted);font-weight:600;font-size:.78rem}
.num{text-align:right}
dl.facts{display:grid;grid-template-columns:1fr 1fr;gap:0 32px;margin:0}
dl.facts div{display:flex;justify-content:space-between;gap:12px;padding:8px 0;border-bottom:1px dotted var(--line)}
dl.facts dt{color:var(--muted)}
dl.facts dd{margin:0;font-weight:600;font-variant-numeric:tabular-nums;text-align:right}
svg.chart{width:100%;height:auto;display:block}
svg.chart .bar{fill:var(--accent)}
svg.chart .dim{opacity:.4}
svg.chart text{fill:var(--muted);font-size:11px;font-family:var(--sans)}
svg.chart .axis{stroke:var(--line)}
.dm{fill:var(--dm);background:var(--dm)}
.private{fill:var(--private);background:var(--private)}
.public{fill:var(--public);background:var(--public)}
ul.legend{list-style:none;padding:0;margin:8px 0 0;display:flex;flex-wrap:wrap;gap:4px 18px;font-size:.85rem;color:var(--muted)}
.swatch{display:inline-block;width:9px;height:9px;border-radius:2px;margin-right:6px}
.colophon{margin-top:56px;padding-top:14px;border-top:1px solid var(--fg);font-size:.8rem;color:var(--muted)}
@media (max-width:760px){main{padding:32px 16px 48px}.hbars li{grid-template-columns:100px 1fr 80px}\
dl.facts{grid-template-columns:1fr}.figures{grid-template-columns:1fr 1fr}\
.figures div:nth-child(odd){border-left:0;padding-left:0}}
@media print{:root{color-scheme:light;--paper:#fff;--bg:#fff;--fg:#000;--muted:#555;--line:#ccc;--accent:#0a7d61;\
--dm:#0a7d61;--private:#5550c8;--public:#c46a05}\
body{font-size:12pt;-webkit-print-color-adjust:exact;print-color-adjust:exact}main{max-width:none;padding:0}\
a{color:inherit;text-decoration:none}h2,h3{break-after:avoid}.figures,.peaks,.heat,svg,li,tr,dl.facts div{break-inside:avoid}}
";

/// Render stats to one self-contained HTML page: inline CSS and SVG, no script, no remote asset.
/// Sections follow the Markdown report; `full` adds the extended stats (stats_spec §7, Render modes).
pub fn render(stats: &Stats, full: bool) -> Result<String> {
    let title = match stats.account.display_name {
        Some(ref name) => format!("Your Matrix {} — {}", scope_label(&stats.scope), name),
        None => format!("Your Matrix {}", scope_label(&stats.scope)),
    };

    let mut out = String::new();
    out.push_str("<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n");
    out.push_str("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n");
    out.push_str(&format!("<title>{}</title>\n", esc(&title)));
    out.push_str(&format!(
        "<style>\n{STYLE}</style>\n</head>\n<body>\n<main>\n"
    ));

    let report = match stats.scope.kind {
        ScopeKind::Year => "Annual report",
        ScopeKind::Month => "Monthly report",
        ScopeKind::Week => "Weekly report",
        ScopeKind::Day => "Daily report",
        ScopeKind::Life => "Lifetime report",
    };
    out.push_str(&format!(
        "<header>\n<div class=\"masthead\"><span>Matrix · {report}</span><span>{}</span></div>\n",
        esc(&scope_label(&stats.scope))
    ));
    out.push_str(&format!("<h1>{}</h1>\n", esc(&headline(stats))));

    render_account(&mut out, stats);
    render_summary(&mut out, stats, full);
    out.push_str("</header>\n");

    if let Some(ref rooms) = stats.rooms {
        render_rooms(&mut out, rooms, stats.summary.messages_sent, full);
    }
    if let Some(created_rooms) = stats.created_rooms.as_ref().filter(|_| full) {
        render_created_rooms(&mut out, created_rooms, &stats.scope);
    }
    if let Some(reactions) = stats.reactions.as_ref().filter(|r| has_received(r, full)) {
        render_reactions(&mut out, reactions, full);
    }
    if let Some(ref activity) = stats.activity {
        render_activity(&mut out, activity, &stats.scope, &stats.summary);
    }
    if let Some(ref threads) = stats.threads {
        render_threads(&mut out, threads);
    }
    if let Some(ref calls) = stats.calls {
        render_calls(&mut out, calls);
    }
    if let Some(ref spaces) = stats.spaces {
        render_spaces(&mut out, spaces, stats.summary.messages_sent);
    }
    if let Some(ref federation) = stats.federation {
        render_federation(&mut out, federation, full);
    }
    if let Some(ref fun) = stats.fun {
        render_fun(&mut out, fun, &stats.scope.kind);
    }

    out.push_str(&format!(
        "<p class=\"colophon\">{}</p>\n",
        esc(&colophon(&stats.generated_at))
    ));
    out.push_str("</main>\n</body>\n</html>\n");
    Ok(out)
}

/// "Made with matrix-year · 5 December 2026"; an unparsable date is shown as is.
fn colophon(generated_at: &str) -> String {
    let date = chrono::NaiveDate::parse_from_str(generated_at, "%Y-%m-%d")
        .map(|d| d.format("%-d %B %Y").to_string())
        .unwrap_or_else(|_| generated_at.to_string());
    format!("Made with matrix-year · {date}")
}

/// "Alice’s year in conversation".
fn headline(stats: &Stats) -> String {
    let period = match stats.scope.kind {
        ScopeKind::Year => "year",
        ScopeKind::Month => "month",
        ScopeKind::Week => "week",
        ScopeKind::Day => "day",
        ScopeKind::Life => "years",
    };
    match stats.account.display_name {
        Some(ref name) => format!("{name}’s {period} in conversation"),
        None => format!("Your {period} in conversation"),
    }
}

/// Byline under the title: user ID, covered dates, joined rooms.
fn render_account(out: &mut String, stats: &Stats) {
    let account = &stats.account;
    let coverage = &stats.coverage;
    let permalink = format!("https://matrix.to/#/{}", account.user_id);
    let dates = if coverage.from == coverage.to {
        esc(&coverage.from)
    } else {
        format!("{} to {}", esc(&coverage.from), esc(&coverage.to))
    };
    out.push_str(&format!(
        "<p class=\"byline\">{} · {dates} · {} joined</p>\n",
        link(&permalink, &esc(&account.user_id)),
        count(account.rooms_total, "room")
    ));
}

/// Lede sentence and figure strip.
fn render_summary(out: &mut String, stats: &Stats, full: bool) {
    let summary = &stats.summary;
    out.push_str(&format!("<p class=\"lede\">{}</p>\n", lede(stats)));

    let figures = [
        ("Messages sent", Some(summary.messages_sent)),
        ("Active days", stats.coverage.days_active),
        ("Active rooms", Some(summary.active_rooms)),
        (
            "Reactions received",
            stats.reactions.as_ref().and_then(|r| r.total),
        ),
    ];
    out.push_str("<div class=\"figures\">\n");
    for (label, value) in figures {
        if let Some(value) = value {
            out.push_str(&format!(
                "<div><b>{}</b><span>{label}</span></div>\n",
                format_number(value)
            ));
        }
    }
    out.push_str("</div>\n");

    let room_kinds: Vec<_> = [
        ("DM rooms", summary.dm_rooms),
        ("Public rooms", summary.public_rooms),
        ("Private rooms", summary.private_rooms),
    ]
    .into_iter()
    .filter(|_| full)
    .filter_map(|(label, n)| n.map(|n| format!("{label}: {}", format_number(n))))
    .collect();
    if !room_kinds.is_empty() {
        out.push_str(&format!(
            "<p class=\"note\">{}</p>\n",
            room_kinds.join(" · ")
        ));
    }
    if let Some(text) = stats.coverage.undecrypted_events.and_then(utd_text) {
        out.push_str(&format!("<p class=\"note\">UTDs: {}</p>\n", esc(&text)));
    }
    if !matches!(stats.scope.kind, ScopeKind::Life) {
        out.push_str(&format!(
            "<p class=\"note\">All sections below refer to {}.</p>\n",
            esc(&scope_phrase(&stats.scope))
        ));
    }
}

/// "You sent 4,832 messages in 12 rooms, on 220 days. Friends was where you talked most, …".
/// Returns HTML: every value from stats is escaped.
fn lede(stats: &Stats) -> String {
    let summary = &stats.summary;
    let mut text = format!(
        "{}, you sent <strong>{}</strong> in {}",
        period_intro(&stats.scope),
        count(summary.messages_sent, "message"),
        count(summary.active_rooms, "room")
    );
    if let Some(days) = stats
        .coverage
        .days_active
        .filter(|_| stats.scope.kind != ScopeKind::Day)
    {
        text.push_str(&format!(", on {}", count(days, "day")));
    }
    text.push('.');

    let mut clauses = Vec::new();
    let top_room = stats.rooms.as_ref().and_then(|r| r.top.as_ref()?.first());
    if let Some(name) = top_room.and_then(|r| r.name.as_deref()) {
        clauses.push(format!(
            "<strong>{}</strong> was where you talked most",
            esc(name)
        ));
    }
    let peaks = summary.peaks.as_ref();
    let busiest = match stats.scope.kind {
        ScopeKind::Year => peaks
            .and_then(|p| p.month.as_ref())
            .map(|m| (&m.month, "month")),
        ScopeKind::Life => peaks
            .and_then(|p| p.year.as_ref())
            .map(|y| (&y.year, "year")),
        ScopeKind::Month | ScopeKind::Week => {
            peaks.and_then(|p| p.day.as_ref()).map(|d| (&d.day, "day"))
        }
        ScopeKind::Day => None,
    };
    if let Some((when, unit)) = busiest {
        // A day reads "21 March" in a month, "Saturday" in a week.
        let format = match stats.scope.kind {
            ScopeKind::Month => Some("%-d %B"),
            ScopeKind::Week => Some("%A"),
            _ => None,
        };
        let when = format
            .and_then(|f| Some(parse_date(when)?.format(f).to_string()))
            .unwrap_or_else(|| when.clone());
        clauses.push(format!(
            "<strong>{}</strong> was your busiest {unit}",
            esc(&when)
        ));
    }
    let by_hour = stats.activity.as_ref().and_then(|a| a.by_hour.as_ref());
    if let Some(hour) = by_hour.and_then(busiest_hour) {
        clauses.push(format!(
            "<strong>{hour:02}:00</strong> was your favorite hour"
        ));
    }
    match clauses.as_slice() {
        [] => {}
        [a] => text.push_str(&format!(" {a}.")),
        [a, b] => text.push_str(&format!(" {a} and {b}.")),
        [rest @ .., last] => text.push_str(&format!(" {}, and {last}.", rest.join(", "))),
    }
    text
}

/// How the lede opens: "In 2026", "In March 2026", "In week 12 of 2026",
/// "On 15 March 2026", "So far". Falls back to the key when it does not parse.
fn period_intro(scope: &Scope) -> String {
    let key = &scope.key;
    let date = |s: &str, format: &str| parse_date(s).map(|d| d.format(format).to_string());
    let text = match scope.kind {
        ScopeKind::Life => Some("So far".to_string()),
        ScopeKind::Year => Some(format!("In {key}")),
        ScopeKind::Month => date(&format!("{key}-01"), "In %B %Y"),
        ScopeKind::Week => key
            .split_once("-W")
            .map(|(year, week)| format!("In week {} of {year}", week.trim_start_matches('0'))),
        ScopeKind::Day => date(key, "On %-d %B %Y"),
    };
    esc(&text.unwrap_or_else(|| format!("In {key}")))
}

fn parse_date(s: &str) -> Option<chrono::NaiveDate> {
    chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").ok()
}

/// Hour (0–23) with the most messages; the earliest one on a tie. None when all are zero.
pub(super) fn busiest_hour(by_hour: &HashMap<String, i32>) -> Option<usize> {
    let (hour, n) = (0..24)
        .map(|h| bucket(by_hour, &format!("{h:02}")))
        .enumerate()
        .fold(
            (0, 0),
            |best, (h, n)| if n > best.1 { (h, n) } else { best },
        );
    (n > 0).then_some(hour)
}

/// "1 room", "12 rooms".
pub(super) fn count(n: i32, what: &str) -> String {
    format!(
        "{} {what}{}",
        format_number(n),
        if n == 1 { "" } else { "s" }
    )
}

/// Opens a chapter; CSS numbers the `h2`s.
fn chapter(out: &mut String, title: &str) {
    out.push_str(&format!("<section>\n<h2>{}</h2>\n", esc(title)));
}

/// One label/value row of a `dl.facts`. `value` must be escaped.
fn fact(out: &mut String, label: &str, value: &str) {
    out.push_str(&format!(
        "<div><dt>{}</dt><dd>{value}</dd></div>\n",
        esc(label)
    ));
}

/// Horizontal bars, one per room, scaled to the busiest one.
fn room_bars(out: &mut String, rooms: &[RoomEntry]) {
    let max = rooms.iter().map(|r| r.messages).max().unwrap_or(0).max(1) as f64;
    out.push_str("<ul class=\"hbars\">\n");
    for room in rooms {
        let name = esc(room.name.as_deref().unwrap_or("(unnamed room)"));
        let value = match room.percentage {
            Some(pct) => format!("{} · {pct:.1}%", format_number(room.messages)),
            None => format_number(room.messages),
        };
        out.push_str(&format!(
            "<li><span class=\"name\">{}</span><span class=\"bar\" style=\"width:{:.1}%\"></span><span class=\"val\">{value}</span></li>\n",
            link(&room.permalink, &name),
            room.messages as f64 / max * 100.0
        ));
    }
    out.push_str("</ul>\n");
}

fn render_rooms(out: &mut String, rooms: &Rooms, messages_sent: i32, full: bool) {
    chapter(out, "Rooms");
    out.push_str(&format!(
        "<p class=\"intro\">You sent {} in {}.</p>\n",
        count(messages_sent, "message"),
        count(rooms.total, "room")
    ));

    if let Some(top) = rooms.top.as_ref().filter(|t| !t.is_empty()) {
        out.push_str("<h3>Your most active rooms</h3>\n");
        room_bars(out, &top[..top.len().min(5)]);
    }

    if let Some(split) = rooms.messages_by_room_type.as_ref().filter(|_| full) {
        render_room_type_split(out, split);
    }
    out.push_str("</section>\n");
}

/// One stacked bar: share of messages sent in DMs, private and public rooms.
fn render_room_type_split(out: &mut String, split: &MessagesByRoomType) {
    let parts: Vec<_> = [
        ("dm", "DMs", split.dm),
        ("private", "Private rooms", split.private),
        ("public", "Public rooms", split.public),
    ]
    .into_iter()
    .filter_map(|(class, label, n)| n.filter(|n| *n > 0).map(|n| (class, label, n)))
    .collect();
    let total: i32 = parts.iter().map(|(_, _, n)| n).sum();
    if total == 0 {
        return;
    }

    out.push_str("<h3>Messages by room type</h3>\n");
    out.push_str("<svg class=\"chart\" viewBox=\"0 0 720 12\" role=\"img\" aria-label=\"Messages by room type\">\n");
    let mut x = 0.0;
    for (class, label, n) in &parts {
        let width = *n as f64 / total as f64 * 720.0;
        out.push_str(&format!(
            "<rect class=\"{class}\" x=\"{x:.1}\" y=\"0\" width=\"{width:.1}\" height=\"12\"><title>{label}: {}</title></rect>\n",
            format_number(*n)
        ));
        x += width;
    }
    out.push_str("</svg>\n<ul class=\"legend\">\n");
    for (class, label, n) in &parts {
        out.push_str(&format!(
            "<li><span class=\"swatch {class}\"></span>{label}: {} ({:.0}%)</li>\n",
            format_number(*n),
            *n as f64 / total as f64 * 100.0
        ));
    }
    out.push_str("</ul>\n");
}

fn render_created_rooms(out: &mut String, created_rooms: &CreatedRooms, scope: &Scope) {
    let scope_context = match scope.kind {
        ScopeKind::Year => "this year",
        ScopeKind::Month => "this month",
        ScopeKind::Week => "this week",
        ScopeKind::Day => "today",
        ScopeKind::Life => "in your lifetime",
    };
    chapter(out, "Rooms You Created");
    out.push_str(&format!(
        "<p class=\"intro\">You created {} {}.</p>\n<dl class=\"facts\">\n",
        count(created_rooms.total, "room"),
        scope_context
    ));
    let lines = [
        ("DM rooms", created_rooms.dm_rooms),
        ("Public rooms", created_rooms.public_rooms),
        ("Private rooms", created_rooms.private_rooms),
    ];
    for (label, value) in lines {
        if let Some(value) = value {
            fact(out, label, &format_number(value));
        }
    }
    out.push_str("</dl>\n</section>\n");
}

fn render_reactions(out: &mut String, reactions: &Reactions, full: bool) {
    chapter(out, "Reactions");
    if let Some(total) = reactions.total {
        out.push_str(&format!(
            "<p class=\"intro\">Your messages drew {}.</p>\n",
            count(total, "reaction")
        ));
    }

    if let Some(top_emojis) = reactions.top_emojis.as_ref().filter(|t| !t.is_empty()) {
        out.push_str("<h3>Top reactions</h3>\n<div class=\"emoji-row\">\n");
        for entry in top_emojis.iter().take(5) {
            out.push_str(&format!(
                "<div><span>{}</span><b>{}</b></div>\n",
                esc(&entry.emoji),
                format_number(entry.count)
            ));
        }
        out.push_str("</div>\n");
    }

    if let Some(top_messages) = reactions.top_messages.as_ref().filter(|_| full) {
        if !top_messages.is_empty() {
            out.push_str("<h3>Most reacted messages</h3>\n<table>\n");
            out.push_str("<tr><th>#</th><th>Message</th><th class=\"num\">Reactions</th></tr>\n");
            for (i, entry) in top_messages.iter().take(5).enumerate() {
                out.push_str(&format!(
                    "<tr><td>{}</td><td>{}</td><td class=\"num\">{}</td></tr>\n",
                    i + 1,
                    link(&entry.permalink, "open in Matrix"),
                    format_number(entry.reaction_count)
                ));
            }
            out.push_str("</table>\n");
        }
    }
    out.push_str("</section>\n");
}

fn render_activity(out: &mut String, activity: &Activity, scope: &Scope, summary: &Summary) {
    chapter(out, "Activity");
    render_peaks(out, summary, &scope.kind);

    if let Some(by_year) = activity
        .by_year
        .as_ref()
        .filter(|_| finer(ScopeKind::Year, &scope.kind))
    {
        let mut years: Vec<_> = by_year.iter().map(|(y, n)| (y.clone(), *n)).collect();
        years.sort();
        bar_chart(out, "By year", &years);
    }

    // Same scope rules as the Markdown report.
    if matches!(scope.kind, ScopeKind::Year | ScopeKind::Life) {
        if let Some(ref by_month) = activity.by_month {
            let bars: Vec<_> = MONTHS
                .iter()
                .enumerate()
                .map(|(i, m)| (m.to_string(), bucket(by_month, &format!("{:02}", i + 1))))
                .collect();
            bar_chart(out, "By month", &bars);
        }
    }

    if matches!(scope.kind, ScopeKind::Year) {
        if let Some(ref by_week) = activity.by_week {
            let mut weeks: Vec<_> = by_week.iter().map(|(w, n)| (w.clone(), *n)).collect();
            weeks.sort();
            // "2026-W12" → "W12"
            let weeks: Vec<_> = weeks
                .into_iter()
                .map(|(w, n)| (w.rsplit('-').next().unwrap_or(&w).to_string(), n))
                .collect();
            bar_chart(out, "By week", &weeks);
        }
    }

    if matches!(scope.kind, ScopeKind::Month) {
        if let Some(ref by_day) = activity.by_day {
            let bars: Vec<_> = (1..=31)
                .map(|d| {
                    let key = format!("{:02}", d);
                    let n = bucket(by_day, &key);
                    (key, n)
                })
                .collect();
            bar_chart(out, "By day", &bars);
        }
    }

    if let Some(by_weekday) = activity
        .by_weekday
        .as_ref()
        .filter(|_| finer(ScopeKind::Day, &scope.kind))
    {
        let bars: Vec<_> = WEEKDAYS
            .iter()
            .map(|d| (d.to_string(), bucket(by_weekday, d)))
            .collect();
        bar_chart(out, "By weekday", &bars);
    }

    if let Some(ref by_date) = activity.by_date {
        year_calendar(out, by_date, &scope.key);
    }

    if let Some(ref by_hour) = activity.by_hour {
        hour_heat_strip(out, by_hour);
    }
    out.push_str("</section>\n");
}

fn render_peaks(out: &mut String, summary: &Summary, scope: &ScopeKind) {
    let Some(ref peaks) = summary.peaks else {
        return;
    };
    let mut items = Vec::new();
    if let Some(year) = peaks
        .year
        .as_ref()
        .filter(|_| finer(ScopeKind::Year, scope))
    {
        items.push((year.year.clone(), "Peak year".to_string(), year.messages));
    }
    if let Some(month) = peaks
        .month
        .as_ref()
        .filter(|_| finer(ScopeKind::Month, scope))
    {
        items.push((
            month.month.clone(),
            "Peak month".to_string(),
            month.messages,
        ));
    }
    if let Some(week) = peaks
        .week
        .as_ref()
        .filter(|_| finer(ScopeKind::Week, scope))
    {
        items.push((week.week.clone(), "Peak week".to_string(), week.messages));
    }
    if let Some(day) = peaks.day.as_ref().filter(|_| finer(ScopeKind::Day, scope)) {
        items.push((day.day.clone(), "Peak day".to_string(), day.messages));
    }
    if let Some(ref hour) = peaks.hour {
        let label = match hour.date {
            Some(ref date) => format!("Peak hour, {date}"),
            None => "Peak hour".to_string(),
        };
        items.push((format!("{}:00", hour.hour), label, hour.messages));
    }
    if items.is_empty() {
        return;
    }

    out.push_str("<h3>Peaks</h3>\n<div class=\"peaks\">\n");
    for (when, label, messages) in items {
        out.push_str(&format!(
            "<div><b>{}</b><span>{} · {}</span></div>\n",
            esc(&when),
            esc(&label),
            count(messages, "message")
        ));
    }
    out.push_str("</div>\n");
}

/// 24 cells, one per hour; the busier the hour, the stronger the accent.
fn hour_heat_strip(out: &mut String, by_hour: &HashMap<String, i32>) {
    let counts: Vec<i32> = (0..24)
        .map(|h| bucket(by_hour, &format!("{h:02}")))
        .collect();
    let max = counts.iter().copied().max().unwrap_or(0).max(1) as f64;
    let label = match busiest_hour(by_hour) {
        Some(hour) => format!("Messages by hour, busiest at {hour:02}:00"),
        None => "Messages by hour".to_string(),
    };
    out.push_str(&format!(
        "<h3>By hour (local time)</h3>\n<div class=\"heat\" role=\"img\" aria-label=\"{label}\">\n"
    ));
    for (hour, n) in counts.iter().enumerate() {
        out.push_str(&format!(
            "<i style=\"opacity:{:.2}\" title=\"{hour:02}:00 · {}\"></i>",
            0.08 + 0.92 * *n as f64 / max,
            format_number(*n)
        ));
    }
    out.push_str(
        "\n</div>\n<div class=\"heatlab\"><span>00</span><span>06</span><span>12</span><span>18</span></div>\n",
    );
}

fn render_threads(out: &mut String, threads: &Threads) {
    chapter(out, "Threads");
    out.push_str("<dl class=\"facts\">\n");
    let share = threads
        .share
        .map(|f| format!(" ({:.0}% of your messages)", f * 100.0))
        .unwrap_or_default();
    fact(
        out,
        "Thread messages",
        &format!("{}{share}", format_number(threads.messages)),
    );
    let lines = [
        ("Threads started", threads.started),
        ("Threads replied in", threads.replied_in),
        ("Replies to your threads", threads.replies_received),
    ];
    for (label, value) in lines {
        if let Some(n) = value {
            fact(out, label, &format_number(n));
        }
    }
    if let Some(ref busiest) = threads.busiest_thread {
        let text = format!("{} replies", format_number(busiest.replies));
        fact(out, "Busiest thread", &link(&busiest.permalink, &text));
    }
    out.push_str("</dl>\n");

    if let Some(top) = threads.top_rooms.as_ref().filter(|t| !t.is_empty()) {
        out.push_str("<h3>Your most threaded rooms</h3>\n");
        room_bars(out, top);
    }
    out.push_str("</section>\n");
}

fn render_calls(out: &mut String, calls: &Calls) {
    let rows = call_facts(calls);
    if rows.is_empty() {
        return;
    }
    chapter(out, "Calls");
    out.push_str("<dl class=\"facts\">\n");
    for (_, label, value) in rows {
        fact(out, label, &esc(&value));
    }
    out.push_str("</dl>\n</section>\n");
}

fn render_spaces(out: &mut String, spaces: &Spaces, sent: i32) {
    if spaces.total <= 0 {
        return;
    }
    chapter(out, "Spaces");
    out.push_str("<dl class=\"facts\">\n");
    for (_, label, value) in space_facts(spaces, sent) {
        fact(out, label, &esc(&value));
    }
    for (_, name, value) in space_top(spaces) {
        fact(out, &name, &esc(&value));
    }
    out.push_str("</dl>\n</section>\n");
}

fn render_federation(out: &mut String, fed: &Federation, full: bool) {
    chapter(out, "Federation");
    out.push_str("<dl class=\"facts\">\n");
    for (label, value) in federation_facts(fed, full) {
        fact(out, label, &esc(&value));
    }
    out.push_str("</dl>\n</section>\n");
}

/// Year calendar: one column per week, Monday on top, one cell per day of the year.
/// Days in `by_date` get an accent cell (class `on`) shaded by their share of the busiest day.
fn year_calendar(out: &mut String, by_date: &HashMap<String, i32>, year_key: &str) {
    let days: HashMap<chrono::NaiveDate, i32> = by_date
        .iter()
        .filter_map(|(d, n)| parse_date(d).map(|d| (d, *n)))
        .collect();
    let Some(first) = year_key
        .parse::<i32>()
        .ok()
        .and_then(|y| chrono::NaiveDate::from_ymd_opt(y, 1, 1))
        .or_else(|| days.keys().min().copied())
    else {
        return;
    };
    let max = days.values().copied().max().unwrap_or(0).max(1) as f64;
    out.push_str(
        "<h3>Calendar</h3>\n<div class=\"cal\" role=\"img\" aria-label=\"Messages per day\">\n",
    );
    let mut day = first;
    while day.year() == first.year() {
        // The first day sets its weekday row; the rest flow on from it.
        let row = if day == first {
            format!("grid-row-start:{};", day.weekday().number_from_monday())
        } else {
            String::new()
        };
        match days.get(&day) {
            Some(n) => out.push_str(&format!(
                "<i class=\"on\" style=\"{row}opacity:{:.2}\" title=\"{day} · {}\"></i>",
                0.2 + 0.8 * *n as f64 / max,
                format_number(*n)
            )),
            None => out.push_str(&format!("<i style=\"{row}\" title=\"{day}\"></i>")),
        }
        day += chrono::Duration::days(1);
    }
    out.push_str("\n</div>\n");
}

fn render_fun(out: &mut String, fun: &Fun, scope: &ScopeKind) {
    let facts = fun_facts(fun, scope);
    if facts.is_empty() {
        return;
    }

    chapter(out, "Fun Facts");
    out.push_str("<dl class=\"facts\">\n");
    for (_, label, value) in facts {
        fact(out, label, &esc(&value));
    }
    out.push_str("</dl>\n</section>\n");
}

/// Vertical bar chart as inline SVG. The tallest bars keep the full accent, the others are dimmed.
/// Hovering a bar shows its value; values are also printed above the bars when they fit.
fn bar_chart(out: &mut String, title: &str, bars: &[(String, i32)]) {
    if bars.is_empty() {
        return;
    }
    const WIDTH: f64 = 720.0;
    const BASELINE: f64 = 170.0;
    const MAX_BAR: f64 = 150.0;
    let top = bars.iter().map(|(_, n)| *n).max().unwrap_or(0);
    let max = top.max(1) as f64;
    let slot = WIDTH / bars.len() as f64;
    let bar_width = slot * 0.7;
    let show_values = bars.len() <= 24;
    let label_every = bars.len().div_ceil(24);

    out.push_str(&format!(
        "<h3>{}</h3>\n<svg class=\"chart\" viewBox=\"0 0 720 190\" role=\"img\" aria-label=\"{}\">\n",
        esc(title),
        esc(title)
    ));
    out.push_str("<line class=\"axis\" x1=\"0\" y1=\"170\" x2=\"720\" y2=\"170\"/>\n");
    for (i, (label, n)) in bars.iter().enumerate() {
        let height = *n as f64 / max * MAX_BAR;
        let x = i as f64 * slot + (slot - bar_width) / 2.0;
        let y = BASELINE - height;
        let center = x + bar_width / 2.0;
        let value = format_number(*n);
        let class = if *n == top { "bar" } else { "bar dim" };
        out.push_str(&format!(
            "<g><title>{}: {value}</title><rect class=\"{class}\" x=\"{x:.1}\" y=\"{y:.1}\" width=\"{bar_width:.1}\" height=\"{height:.1}\" rx=\"2\"/>",
            esc(label)
        ));
        if show_values && *n > 0 {
            out.push_str(&format!(
                "<text x=\"{center:.1}\" y=\"{:.1}\" text-anchor=\"middle\">{value}</text>",
                y - 4.0
            ));
        }
        if i % label_every == 0 {
            out.push_str(&format!(
                "<text x=\"{center:.1}\" y=\"185\" text-anchor=\"middle\">{}</text>",
                esc(label)
            ));
        }
        out.push_str("</g>\n");
    }
    out.push_str("</svg>\n");
}

pub(super) fn bucket(map: &HashMap<String, i32>, key: &str) -> i32 {
    map.get(key).copied().unwrap_or(0)
}

/// Link to a matrix.to permalink. Anything else stays plain text: a stats file is input, and
/// an arbitrary URL scheme (`javascript:`) must not become a link. `text` must be escaped.
fn link(url: &str, text: &str) -> String {
    if url.starts_with("https://matrix.to/") {
        format!("<a href=\"{}\">{}</a>", esc(url), text)
    } else {
        text.to_string()
    }
}

/// Escape text for HTML (and SVG/XML) element content and quoted attribute values.
pub(super) fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn stats_with(rooms_and_reactions: serde_json::Value) -> Stats {
        let mut stats = serde_json::json!({
            "schema_version": 2,
            "scope": { "type": "year", "key": "2026" },
            "generated_at": "2026-12-20",
            "account": { "user_id": "@a:example.org", "display_name": "<b>Al & \"Bo\"</b>", "rooms_total": 1 },
            "coverage": { "from": "2026-01-01", "to": "2026-12-31" },
            "summary": { "messages_sent": 3, "active_rooms": 1 }
        });
        if let serde_json::Value::Object(extra) = rooms_and_reactions {
            stats.as_object_mut().unwrap().extend(extra);
        }
        serde_json::from_value(stats).unwrap()
    }

    fn example() -> Stats {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/stats/example-stats.json");
        Stats::load_from_file(&path).unwrap()
    }

    #[test]
    fn no_reactions_chapter_when_only_given() {
        let stats = stats_with(serde_json::json!({
            "reactions": { "given_top_by_period": { "👍": { "2026-01": 2 } } }
        }));
        assert!(!render(&stats, true).unwrap().contains("<h2>Reactions</h2>"));
    }

    #[test]
    fn html_shows_year_calendar() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/stats/example-stats.json");
        let stats = Stats::load_from_file(&path).unwrap();
        let by_date = stats.activity.as_ref().unwrap().by_date.as_ref().unwrap();
        let html = render(&stats, false).unwrap();
        assert_eq!(html.matches("<i class=\"on\"").count(), by_date.len());
        assert_eq!(html.matches("<div class=\"cal\"").count(), 1);
        for text in ["Calls", "Text messages", "Voice messages", "UTDs"] {
            assert!(html.contains(text), "html lacks {text}");
        }
    }

    #[test]
    fn html_shows_spaces() {
        let html = render(&example(), false).unwrap();
        for text in [
            "<h2>Spaces</h2>",
            "<dt>Spaces</dt><dd>7 · 3 levels deep</dd>",
            "<dt>Rooms in a space</dt><dd>9 of 27 (33%)</dd>",
            "<dt>Messages in a space</dt><dd>41%</dd>",
            "<dt>Joined this period</dt><dd>2</dd>",
            "<dt>Open Source Club</dt><dd>5 rooms · 1,204 messages</dd>",
            "<dt>↳ Dev</dt>",
            "<dt>Average call</dt><dd>29 min</dd>",
        ] {
            assert!(html.contains(text), "html lacks {text}");
        }
        let stats = stats_with(serde_json::json!({
            "spaces": { "total": 1, "depth": 1, "top": [{
                "name": "<i>Club</i>", "rooms": 1, "messages": 2
            }]}
        }));
        let html = render(&stats, false).unwrap();
        assert!(html.contains("<dt>&lt;i&gt;Club&lt;/i&gt;</dt>"));
        assert!(html.contains("1 level deep"));
        assert!(!html.contains("<i>Club"));
    }

    #[test]
    fn escapes_strings_from_stats() {
        assert_eq!(
            esc("<a href=\"x\">'&'</a>"),
            "&lt;a href=&quot;x&quot;&gt;&#39;&amp;&#39;&lt;/a&gt;"
        );

        let stats = stats_with(serde_json::json!({
            "rooms": { "total": 1, "top": [{
                "name": "<script>alert(1)</script>", "messages": 3,
                "permalink": "https://matrix.to/#/!r:example.org?a=1&b=\"2\""
            }, {
                "name": "evil", "messages": 1, "permalink": "javascript:alert(1)"
            }]},
            "reactions": { "top_emojis": [{ "emoji": "<img src=x>", "count": 1 }] }
        }));
        let html = render(&stats, true).unwrap();
        assert!(!html.contains("<script"));
        assert!(!html.contains("<img"));
        assert!(!html.contains("<b>Al"));
        assert!(html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
        assert!(html.contains("&lt;b&gt;Al &amp; &quot;Bo&quot;&lt;/b&gt;"));
        assert!(
            html.contains("href=\"https://matrix.to/#/!r:example.org?a=1&amp;b=&quot;2&quot;\"")
        );
        assert!(!html.contains("javascript:"));
    }

    #[test]
    fn renders_fun_section() {
        let mut out = String::new();
        render_fun(&mut out, &Fun::default(), &ScopeKind::Year);
        assert_eq!(out, "");

        let fun = Fun {
            longest_streak_days: Some(1),
            favorite_reaction: Some("<3".into()),
            ..Default::default()
        };
        render_fun(&mut out, &fun, &ScopeKind::Year);
        assert_eq!(
            out,
            "<section>\n<h2>Fun Facts</h2>\n<dl class=\"facts\">\n\
             <div><dt>Longest streak</dt><dd>1 day</dd></div>\n\
             <div><dt>Favorite reaction</dt><dd>&lt;3</dd></div>\n\
             </dl>\n</section>\n"
        );
    }

    #[test]
    fn lede_sums_up_the_example() {
        assert_eq!(
            lede(&example()),
            "In 2026, you sent <strong>4,832 messages</strong> in 12 rooms, on 220 days. \
             <strong>Friends</strong> was where you talked most, \
             <strong>October</strong> was your busiest month, \
             and <strong>21:00</strong> was your favorite hour."
        );
        let minimal = stats_with(serde_json::json!({}));
        assert_eq!(
            lede(&minimal),
            "In 2026, you sent <strong>3 messages</strong> in 1 room."
        );
        for (kind, key, intro) in [
            (ScopeKind::Month, "2026-03", "In March 2026"),
            (ScopeKind::Week, "2026-W09", "In week 9 of 2026"),
            (ScopeKind::Day, "2026-03-15", "On 15 March 2026"),
            (ScopeKind::Life, "life", "So far"),
            (ScopeKind::Month, "bad", "In bad"),
        ] {
            let scope = Scope {
                kind,
                key: key.into(),
                label: None,
            };
            assert_eq!(period_intro(&scope), intro);
        }
    }

    #[test]
    fn breakdowns_finer_than_the_scope_only() {
        let mut stats = stats_with(serde_json::json!({
            "activity": { "by_year": { "2026": 3 }, "by_weekday": { "Mon": 3 } },
            "summary": { "messages_sent": 3, "active_rooms": 1, "peaks": {
                "year": { "year": "2026", "messages": 3 },
                "month": { "month": "2026-03", "messages": 3 },
                "day": { "day": "2026-03-02", "messages": 3 }
            }}
        }));
        let shown = |stats: &Stats| {
            let html = render(stats, true).unwrap();
            [
                "By year",
                "Peak year",
                "Peak month",
                "Peak day",
                "By weekday",
            ]
            .into_iter()
            .filter(|s| html.contains(s))
            .collect::<Vec<_>>()
        };
        assert_eq!(shown(&stats), ["Peak month", "Peak day", "By weekday"]);
        stats.scope.kind = ScopeKind::Life;
        assert_eq!(
            shown(&stats),
            [
                "By year",
                "Peak year",
                "Peak month",
                "Peak day",
                "By weekday"
            ]
        );
        stats.scope.kind = ScopeKind::Month;
        assert_eq!(shown(&stats), ["Peak day", "By weekday"]);
        stats.scope.kind = ScopeKind::Day;
        assert!(shown(&stats).is_empty());
    }

    #[test]
    fn busiest_hour_takes_the_earliest_tie() {
        let by_hour: HashMap<String, i32> = [("03", 5), ("21", 5), ("22", 1)]
            .map(|(h, n)| (h.to_string(), n))
            .into();
        assert_eq!(busiest_hour(&by_hour), Some(3));
        assert_eq!(busiest_hour(&HashMap::new()), None);
    }

    #[test]
    fn colophon_is_one_short_line() {
        assert_eq!(
            colophon("2026-12-05"),
            "Made with matrix-year · 5 December 2026"
        );
        assert_eq!(colophon("soon"), "Made with matrix-year · soon");
    }

    #[test]
    fn hour_heat_strip_has_24_cells() {
        let mut out = String::new();
        let by_hour: HashMap<String, i32> = [("21".to_string(), 612)].into();
        hour_heat_strip(&mut out, &by_hour);
        assert_eq!(out.matches("<i ").count(), 24);
        assert!(out.contains("<i style=\"opacity:1.00\" title=\"21:00 · 612\">"));
        assert!(out.contains("busiest at 21:00"));
    }

    #[test]
    fn example_render_is_deterministic_and_self_contained() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/stats/example-stats.json");
        // Each load gets its own HashMap seeds, so equal output means no iteration-order leak.
        let first = render(&Stats::load_from_file(&path).unwrap(), true).unwrap();
        let second = render(&Stats::load_from_file(&path).unwrap(), true).unwrap();
        assert_eq!(first, second);

        for part in [
            "class=\"masthead\"",
            "class=\"byline\"",
            "class=\"lede\"",
            "class=\"figures\"",
            "class=\"colophon\"",
        ] {
            assert!(first.contains(part), "missing {part}");
        }
        for section in [
            "Rooms",
            "Rooms You Created",
            "Reactions",
            "Activity",
            "Threads",
            "Fun Facts",
            "Federation",
        ] {
            assert!(
                first.contains(&format!("<h2>{section}</h2>")),
                "missing {section}"
            );
        }
        for remote in [
            "<script", "<link", "<img", "src=", "url(", "@import", "http://",
        ] {
            assert!(!first.contains(remote), "found {remote}");
        }
    }

    #[test]
    fn extended_stats_only_in_full_mode() {
        let stats = example();
        let minimal = render(&stats, false).unwrap();
        let full = render(&stats, true).unwrap();

        let extended = [
            "DM rooms",
            "Messages by room type",
            "Most reacted messages",
            "Rooms You Created",
            "Top servers",
        ];
        for text in extended {
            assert!(!minimal.contains(text), "minimal has {text}");
            assert!(full.contains(text), "full lacks {text}");
        }
        for core in [
            "Messages sent",
            "Your most active rooms",
            "Top reactions",
            "By hour",
            "Fun Facts",
            "Federation",
        ] {
            assert!(minimal.contains(core), "minimal lacks {core}");
        }
    }
}
