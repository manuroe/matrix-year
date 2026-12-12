//! Card details: one private HTML+SVG fragment per card, shown on demand in the web app.
//! Unlike the cards they name rooms and link to them, so they stay on screen and are never
//! exported. Same rules as the other renderers: `Stats` in, same bytes out, all text escaped,
//! no script, no inline style, nothing remote.

use super::card::{nonzero, signed};
use super::html::{bucket, busiest_hour, count, esc, MONTHS, WEEKDAYS};
use super::md::{
    average_call_minutes, call_facts, duration, finer, format_number, fun_facts, people, percent,
    servers,
};
use super::persona::{self, persona};
use crate::stats::*;
use anyhow::Result;
use chrono::{Datelike, NaiveDate, Weekday};
use serde::Serialize;
use std::collections::HashMap;

/// Chart colour, from the card palette.
const ACCENT: &str = "#2563eb";
/// Colours of a chart's series, in order, from the card palette.
const SERIES: [&str; 3] = [ACCENT, "#ff9a3c", "#f0388b"];
/// Opens a 320-wide chart with its baseline.
const CHART: &str = "<svg class=\"chart\" viewBox=\"0 0 320 116\">\n\
     <line x1=\"0\" y1=\"100.5\" x2=\"320\" y2=\"100.5\" stroke=\"currentColor\" stroke-opacity=\".2\"/>\n";
/// Height of the tallest bar or highest point, from the baseline at y 100: the 12 units above
/// leave room for the max-line label.
const HEIGHT: f64 = 88.0;
const NONE: &str = "<p class=\"none\">Nothing more for this period.</p>\n";

/// The private details of one card, shown on demand under it in the web app.
// Web only: the CLI binary, which compiles this module too, never renders details.
#[allow(dead_code)]
#[derive(Serialize)]
pub struct Detail {
    pub slug: &'static str,
    pub title: &'static str,
    pub html: String,
}

/// Render the details of cards 1 to 8 (card 9 has none), in card order.
///
/// Fragment contract: each section is `<section class="dsec"><h3>…</h3><p class="take">…</p>…`;
/// every per-period mark carries `data-period="<key>"` and a `<title>` with label and value;
/// tabs are radio inputs, labels and panels; only `https://matrix.to/#/` permalinks become
/// links. A detail without data is `<p class="none">…</p>`.
#[allow(dead_code)]
pub fn render(stats: &Stats) -> Result<Vec<Detail>> {
    let details = [
        ("1-what", "What you sent", what(stats)),
        ("2-when", "When", when(stats)),
        ("3-who", "Who you are", who(stats)),
        ("4-how", "How", how(stats)),
        ("5-with-whom", "With whom", with_whom(stats)),
        ("6-calls", "Your calls", calls(stats)),
        ("7-spaces", "Your spaces", spaces_detail(stats)),
        ("8-where", "Where your rooms live", where_(stats)),
    ];
    Ok(details
        .into_iter()
        .map(|(slug, title, html)| Detail {
            slug,
            title,
            html: if html.is_empty() {
                NONE.to_string()
            } else {
                html
            },
        })
        .collect())
}

/// One section. `take` is plain text, `body` HTML.
fn section(out: &mut String, title: &str, take: Option<String>, body: &str) {
    out.push_str(&format!(
        "<section class=\"dsec\"><h3>{}</h3>\n",
        esc(title)
    ));
    if let Some(take) = take {
        out.push_str(&format!("<p class=\"take\">{}</p>\n", esc(&take)));
    }
    out.push_str(body);
    out.push_str("</section>\n");
}

/// Label/value rows, both plain text.
fn facts<L: AsRef<str>>(rows: &[(L, String)]) -> String {
    let mut out = String::from("<dl class=\"facts\">\n");
    for (label, value) in rows {
        out.push_str(&format!(
            "<div><dt>{}</dt><dd>{}</dd></div>\n",
            esc(label.as_ref()),
            esc(value)
        ));
    }
    out.push_str("</dl>\n");
    out
}

/// Radio tabs `name` (unique in the fragment), one per (label, panel HTML); the first is checked.
fn tabs(name: &str, panels: &[(&str, String)]) -> String {
    let mut out = String::from("<div class=\"tabs\">\n");
    for (i, (label, _)) in panels.iter().enumerate() {
        out.push_str(&format!(
            "<input type=\"radio\" name=\"{name}\" id=\"{name}-{i}\"{}><label for=\"{name}-{i}\">{label}</label>\n",
            if i == 0 { " checked" } else { "" }
        ));
    }
    for (_, panel) in panels {
        out.push_str(&format!("<div class=\"panel\">\n{panel}</div>\n"));
    }
    out.push_str("</div>\n");
    out
}

/// Ranked rows of (label HTML, count, value text), each with a bar scaled to the largest count.
fn ranked(items: &[(String, i32, String)]) -> String {
    let max = items.iter().map(|i| i.1).max().unwrap_or(0).max(1);
    let mut out = String::from("<ol class=\"rows\">\n");
    for (label, n, value) in items {
        out.push_str(&format!(
            "<li><span class=\"label\">{label}</span><span class=\"n\">{}</span>\
             <svg class=\"rbar\" viewBox=\"0 0 100 4\" preserveAspectRatio=\"none\" aria-hidden=\"true\">\
             <rect width=\"{:.1}\" height=\"4\" rx=\"2\" fill=\"{ACCENT}\"/></svg></li>\n",
            esc(value),
            (100.0 * f64::from(*n) / f64::from(max)).max(0.0)
        ));
    }
    out.push_str("</ol>\n");
    out
}

/// The room's name, or the html report's fallback.
fn room_name(entry: &RoomEntry) -> &str {
    entry
        .name
        .as_deref()
        .filter(|n| !n.is_empty())
        .unwrap_or("(unnamed room)")
}

/// The room's name, linked to the room.
fn room_link(entry: &RoomEntry) -> String {
    link(&entry.permalink, &esc(room_name(entry)))
}

/// `text` (HTML) linked to `url` when it is a matrix.to permalink, else `text` alone: a stats
/// file is input, and another scheme (`javascript:`) must not become a link.
fn link(url: &str, text: &str) -> String {
    if url.starts_with("https://matrix.to/#/") {
        format!(
            "<a href=\"{}\" target=\"_blank\" rel=\"noopener noreferrer\">{text}</a>",
            esc(url)
        )
    } else {
        text.to_string()
    }
}

/// Hover label of a period key: `2026-03` → `Mar 2026`, `2026-10-21` → `21 Oct` (`21 Oct 2023`
/// in a life window), hour `21` → `21:00`; anything else (`2024`, `Mon`) as is.
fn period_label(key: &str, scope: ScopeKind) -> String {
    if let Ok(day) = NaiveDate::parse_from_str(key, "%Y-%m-%d") {
        let format = if scope == ScopeKind::Life {
            "%-d %b %Y"
        } else {
            "%-d %b"
        };
        return day.format(format).to_string();
    }
    if let Ok(month) = NaiveDate::parse_from_str(&format!("{key}-01"), "%Y-%m-%d") {
        return month.format("%b %Y").to_string();
    }
    if key.len() == 2 && key.bytes().all(|b| b.is_ascii_digit()) {
        return format!("{key}:00");
    }
    key.to_string()
}

/// Axis label of a period key: `Mar` for a month, `15` for a day, otherwise the key.
fn tick(key: &str) -> String {
    let short = match key.len() {
        7 => key
            .get(5..)
            .and_then(|m| m.parse::<usize>().ok())
            .and_then(|m| MONTHS.get(m.checked_sub(1)?).copied()),
        10 => key.get(8..).map(|d| d.trim_start_matches('0')),
        _ => None,
    };
    short.unwrap_or(key).to_string()
}

/// "Wed 21 Oct" (with the year in a life window); the key itself when it is not a date.
fn day_label(key: &str, scope: ScopeKind) -> String {
    let format = if scope == ScopeKind::Life {
        "%a %-d %b %Y"
    } else {
        "%a %-d %b"
    };
    NaiveDate::parse_from_str(key, "%Y-%m-%d")
        .map(|d| d.format(format).to_string())
        .unwrap_or_else(|_| key.to_string())
}

/// `2026-W42` → "Week of 12 Oct" (with the year in a life window); the key when it does not parse.
fn week_label(key: &str, scope: ScopeKind) -> String {
    let monday = key.split_once("-W").and_then(|(year, week)| {
        NaiveDate::from_isoywd_opt(year.parse().ok()?, week.parse().ok()?, Weekday::Mon)
    });
    match monday {
        Some(d) => format!("Week of {}", period_label(&d.to_string(), scope)),
        None => key.to_string(),
    }
}

/// Days in a month, 28 when the month does not exist.
fn month_days(year: i32, month: u32) -> u32 {
    (29..=31)
        .rev()
        .find(|d| NaiveDate::from_ymd_opt(year, month, *d).is_some())
        .unwrap_or(28)
}

/// Width of one of `len` slots in a 320-wide chart.
fn slot(len: usize) -> f64 {
    320.0 / len.max(1) as f64
}

/// One period of a chart: `<g data-period>` with a hover title ("Mar 2026: 410 messages"), a
/// transparent band over slot `i` of `len`, the `marks`, and the axis label of every few slots.
fn period_group(
    key: &str,
    (i, len): (usize, usize),
    value: &str,
    marks: &str,
    scope: ScopeKind,
) -> String {
    let slot = slot(len);
    let x = i as f64 * slot;
    let mut out = format!(
        "<g data-period=\"{}\"><title>{}: {}</title>\
         <rect class=\"band\" x=\"{x:.1}\" y=\"0\" width=\"{slot:.1}\" height=\"100\" fill=\"transparent\"/>{marks}",
        esc(key),
        esc(&period_label(key, scope)),
        esc(value),
    );
    let every = if len <= 12 { 1 } else { len.div_ceil(8) };
    if i % every == 0 {
        out.push_str(&format!(
            "<text x=\"{:.1}\" y=\"112\" font-size=\"8\" fill=\"currentColor\" fill-opacity=\".6\" text-anchor=\"middle\">{}</text>",
            x + slot / 2.0,
            esc(&tick(key))
        ));
    }
    out.push_str("</g>\n");
    out
}

/// Vertical bars in a 320-wide box, one `<g data-period>` per point with a hover title
/// ("Mar 2026: 410 messages"); the tallest bars stay opaque. `unit` is singular.
fn bars(points: &[(String, i32)], unit: &str, scope: ScopeKind) -> String {
    bars_of(points, |n| count(n, unit), scope)
}

/// `bars` with each hover value written by `value` ("1,162 people").
fn bars_of(points: &[(String, i32)], value: impl Fn(i32) -> String, scope: ScopeKind) -> String {
    let max = points.iter().map(|p| p.1).max().unwrap_or(0);
    let slot = slot(points.len());
    let width = slot * 0.7;
    let mut out = String::from(CHART);
    if max > 0 {
        out.push_str(&max_line(100.0 - HEIGHT, &format_number(max)));
    }
    for (i, (key, n)) in points.iter().enumerate() {
        let height = HEIGHT * f64::from((*n).max(0)) / f64::from(max.max(1));
        let bar = format!(
            "<rect x=\"{:.1}\" y=\"{:.1}\" width=\"{width:.1}\" height=\"{height:.1}\" rx=\"{:.1}\" fill=\"{ACCENT}\" fill-opacity=\"{}\"/>",
            i as f64 * slot + (slot - width) / 2.0,
            100.0 - height,
            (width / 2.0).min(2.0),
            if *n == max { "1" } else { ".55" }
        );
        out.push_str(&period_group(
            key,
            (i, points.len()),
            &value(*n),
            &bar,
            scope,
        ));
    }
    out.push_str("</svg>\n");
    out
}

/// Dashed line across a chart at `y`, the highest value, labelled at the right just above it.
fn max_line(y: f64, label: &str) -> String {
    format!(
        "<line x1=\"0\" y1=\"{y:.1}\" x2=\"320\" y2=\"{y:.1}\" stroke=\"currentColor\" stroke-opacity=\".15\" stroke-dasharray=\"2 3\"/>\
         <text x=\"318\" y=\"{:.1}\" font-size=\"8\" fill=\"currentColor\" fill-opacity=\".6\" text-anchor=\"end\">{}</text>\n",
        y - 3.0,
        esc(label)
    )
}

/// An axis label of a chart: at `x`, anchored `anchor` (start, end).
fn axis_label(x: f64, y: f64, anchor: &str, label: &str) -> String {
    format!(
        "<text x=\"{x:.1}\" y=\"{y:.1}\" font-size=\"8\" fill=\"currentColor\" fill-opacity=\".6\" text-anchor=\"{anchor}\">{}</text>\n",
        esc(label)
    )
}

/// Bars of a level (people, servers, spaces at each period end) from its value at the window
/// `start`: the labelled baseline sits at `start`, each bar grows up or down from it to the
/// period's value, scaled over the lowest to the highest of them. Hover: "Apr 2026: 1,158
/// people (+53)". The lowest value, when under `start`, is labelled at the bottom left.
fn since_bars(
    points: &[(String, i32)],
    start: i32,
    value: impl Fn(i32) -> String,
    scope: ScopeKind,
) -> String {
    let lo = points.iter().map(|p| p.1).fold(start, i32::min);
    let hi = points.iter().map(|p| p.1).fold(start, i32::max);
    let span = f64::from(hi.saturating_sub(lo).max(1));
    // The lowest value sits at y 90, leaving room under it for its label.
    let y = |n: i32| 90.0 - (HEIGHT - 10.0) * f64::from(n.saturating_sub(lo)) / span;
    let base = y(start);
    let slot = slot(points.len());
    let width = slot * 0.7;
    let mut out = String::from("<svg class=\"chart\" viewBox=\"0 0 320 116\">\n");
    if hi > start {
        out.push_str(&max_line(y(hi), &format_number(hi)));
    }
    out.push_str(&format!(
        "<line x1=\"0\" y1=\"{base:.1}\" x2=\"320\" y2=\"{base:.1}\" stroke=\"currentColor\" stroke-opacity=\".35\"/>\n"
    ));
    // The start label goes under the baseline when the last bar rises over its spot, or when
    // the max label sits just above.
    let rises = points.last().is_some_and(|p| p.1 > start);
    let crowded = hi > start && base - y(hi) < 10.0;
    let label_y = if rises || crowded {
        base + 9.0
    } else {
        base - 3.0
    };
    out.push_str(&axis_label(318.0, label_y, "end", &format_number(start)));
    if lo < start {
        out.push_str(&axis_label(2.0, y(lo) + 9.0, "start", &format_number(lo)));
    }
    for (i, (key, n)) in points.iter().enumerate() {
        let top = y(*n).min(base);
        let bar = format!(
            "<rect x=\"{:.1}\" y=\"{top:.1}\" width=\"{width:.1}\" height=\"{:.1}\" rx=\"{:.1}\" fill=\"{ACCENT}\" fill-opacity=\"{}\"/>",
            i as f64 * slot + (slot - width) / 2.0,
            (y(*n) - base).abs(),
            (width / 2.0).min(2.0),
            if *n == hi { "1" } else { ".55" }
        );
        let change = format!("{} ({})", value(*n), signed(n.saturating_sub(start)));
        out.push_str(&period_group(key, (i, points.len()), &change, &bar, scope));
    }
    out.push_str("</svg>\n");
    out
}

/// Value of a series at period `i`, 0 when missing or negative.
fn at(values: &[i32], i: usize) -> i32 {
    values.get(i).copied().unwrap_or(0).max(0)
}

/// "172 DMs, 244 Private rooms" ("68% encrypted" for `percents`): every series at period `i`,
/// for a hover title.
fn values_at(series: &[(&str, &str, Vec<i32>)], i: usize, percents: bool) -> String {
    let unit = if percents { "%" } else { "" };
    series
        .iter()
        .map(|(name, _, values)| format!("{}{unit} {name}", format_number(at(values, i))))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Colour key of a chart with several series.
fn legend(series: &[(&str, &str, Vec<i32>)]) -> String {
    if series.len() < 2 {
        return String::new();
    }
    let mut out = String::from("<p class=\"legend\">");
    for (name, colour, _) in series {
        out.push_str(&format!(
            "<span><svg class=\"swatch\" viewBox=\"0 0 10 10\" aria-hidden=\"true\"><rect width=\"10\" height=\"10\" rx=\"3\" fill=\"{colour}\"/></svg>{}</span>",
            esc(name)
        ));
    }
    out.push_str("</p>\n");
    out
}

/// Bars of (name, colour, one value per period) stacked bottom up, scaled to the tallest stack.
fn stacked_bars(periods: &[String], series: &[(&str, &str, Vec<i32>)], scope: ScopeKind) -> String {
    let len = periods.len();
    let total = |i: usize| -> i64 { series.iter().map(|s| i64::from(at(&s.2, i))).sum() };
    let top = (0..len).map(total).max().unwrap_or(0);
    let max = top.max(1) as f64;
    let width = slot(len) * 0.7;
    let mut out = String::from(CHART);
    if top > 0 {
        let label = format_number(i32::try_from(top).unwrap_or(i32::MAX));
        out.push_str(&max_line(100.0 - HEIGHT, &label));
    }
    for (i, key) in periods.iter().enumerate() {
        let x = i as f64 * slot(len) + (slot(len) - width) / 2.0;
        let mut y = 100.0;
        let mut marks = String::new();
        for (_, colour, values) in series {
            let height = HEIGHT * f64::from(at(values, i)) / max;
            y -= height;
            if height > 0.0 {
                marks.push_str(&format!(
                    "<rect x=\"{x:.1}\" y=\"{y:.1}\" width=\"{width:.1}\" height=\"{height:.1}\" fill=\"{colour}\"/>"
                ));
            }
        }
        out.push_str(&period_group(
            key,
            (i, len),
            &values_at(series, i, false),
            &marks,
            scope,
        ));
    }
    out.push_str("</svg>\n");
    out.push_str(&legend(series));
    out
}

/// One line per (name, colour, one value per period), with a dot per period. Scaled to the
/// largest value, or to 100 when the values are `percents`.
fn lines(
    periods: &[String],
    series: &[(&str, &str, Vec<i32>)],
    scope: ScopeKind,
    percents: bool,
) -> String {
    let len = periods.len();
    let top = series
        .iter()
        .flat_map(|s| (0..len).map(|i| at(&s.2, i)))
        .max()
        .unwrap_or(0);
    let max = if percents { 100 } else { top.max(1) };
    let y = |n: i32| 100.0 - HEIGHT * f64::from(n) / f64::from(max);
    let point = |i: usize, n: i32| ((i as f64 + 0.5) * slot(len), y(n));
    let mut out = String::from(CHART);
    if top > 0 {
        let unit = if percents { "%" } else { "" };
        out.push_str(&max_line(y(top), &format!("{}{unit}", format_number(top))));
    }
    for (_, colour, values) in series {
        let points: Vec<_> = (0..len)
            .map(|i| {
                let (x, y) = point(i, at(values, i));
                format!("{x:.1},{y:.1}")
            })
            .collect();
        out.push_str(&format!(
            "<polyline points=\"{}\" fill=\"none\" stroke=\"{colour}\" stroke-width=\"2\" stroke-linejoin=\"round\"/>\n",
            points.join(" ")
        ));
    }
    for (i, key) in periods.iter().enumerate() {
        let dots: String = series
            .iter()
            .map(|(_, colour, values)| {
                let (x, y) = point(i, at(values, i));
                format!("<circle cx=\"{x:.1}\" cy=\"{y:.1}\" r=\"2.5\" fill=\"{colour}\"/>")
            })
            .collect();
        out.push_str(&period_group(
            key,
            (i, len),
            &values_at(series, i, percents),
            &dots,
            scope,
        ));
    }
    out.push_str("</svg>\n");
    out.push_str(&legend(series));
    out
}

/// Keys of an over-time chart: the 12 months of a year window, the sorted `keys` (years) of a
/// life window; None for other windows, which have no over-time chart.
fn timeline<'a>(stats: &Stats, keys: impl Iterator<Item = &'a String>) -> Option<Vec<String>> {
    match stats.scope.kind {
        ScopeKind::Year => Some(
            (1..=12)
                .map(|m| format!("{}-{m:02}", stats.scope.key))
                .collect(),
        ),
        ScopeKind::Life => {
            let mut keys: Vec<String> = keys.cloned().collect();
            keys.sort();
            keys.dedup();
            (!keys.is_empty()).then_some(keys)
        }
        ScopeKind::Month | ScopeKind::Week | ScopeKind::Day => None,
    }
}

/// The unit of an over-time chart: "year" in a life window, else "month".
fn per(scope: ScopeKind) -> &'static str {
    if scope == ScopeKind::Life {
        "year"
    } else {
        "month"
    }
}

/// " this year", " this month", …; nothing in a life window.
fn this(scope: ScopeKind) -> &'static str {
    match scope {
        ScopeKind::Year => " this year",
        ScopeKind::Month => " this month",
        ScopeKind::Week => " this week",
        ScopeKind::Day => " this day",
        ScopeKind::Life => "",
    }
}

/// "October" for a month key, the key itself (a year) otherwise.
fn period_name(key: &str) -> String {
    NaiveDate::parse_from_str(&format!("{key}-01"), "%Y-%m-%d")
        .map(|d| d.format("%B").to_string())
        .unwrap_or_else(|_| key.to_string())
}

/// "Oct 2026 was your busiest month (512 messages), Apr 2026 your quietest (290)." The
/// earliest point wins a tie; no quietest when it is empty or as busy as the busiest.
fn busiest(points: &[(String, i32)], unit: &str, scope: ScopeKind) -> Option<String> {
    let top = points
        .iter()
        .rev()
        .max_by_key(|p| p.1)
        .filter(|p| p.1 > 0)?;
    let mut take = format!(
        "{} was your busiest {unit} ({})",
        period_label(&top.0, scope),
        count(top.1, "message")
    );
    if let Some(low) = points
        .iter()
        .min_by_key(|p| p.1)
        .filter(|p| p.1 > 0 && p.1 < top.1)
    {
        take.push_str(&format!(
            ", {} your quietest ({})",
            period_label(&low.0, scope),
            format_number(low.1)
        ));
    }
    take.push('.');
    Some(take)
}

/// "19%" of `total`, "<1%" for a small non-zero part; None without a total.
fn share(n: i32, total: i32) -> Option<String> {
    (total > 0).then(|| {
        let s = f64::from(n) / f64::from(total);
        if n > 0 && s < 0.005 {
            "<1%".to_string()
        } else {
            percent(s)
        }
    })
}

/// Detail 1: messages over the year, top rooms by type, every message type, how you write,
/// messages removed.
fn what(stats: &Stats) -> String {
    let mut out = String::new();
    let scope = stats.scope.kind;
    // Over time for a year only: a life window charts its years under "When", as card 2 does.
    let by_month = stats.activity.as_ref().and_then(|a| nonzero(&a.by_month));
    if let Some(by_month) = by_month.filter(|_| scope == ScopeKind::Year) {
        let points: Vec<_> = (1..=12)
            .map(|m| {
                let n = bucket(by_month, &format!("{m:02}"));
                (format!("{}-{m:02}", stats.scope.key), n)
            })
            .collect();
        section(
            &mut out,
            "Messages per month",
            busiest(&points, "month", scope),
            &bars(&points, "message", scope),
        );
    }
    top_rooms(&mut out, stats);
    message_types(&mut out, stats);
    if let Some(fun) = stats.fun.as_ref() {
        writing(&mut out, fun, scope);
    }
    if let Some(removed) = stats
        .fun
        .as_ref()
        .and_then(|f| f.messages_removed.as_ref())
        .filter(|r| r.own > 0 || r.others > 0)
    {
        section(
            &mut out,
            "Removed",
            Some(format!(
                "You removed {}.",
                count(removed.own.saturating_add(removed.others), "message")
            )),
            &facts(&[
                ("Your own", format_number(removed.own)),
                ("Others' (as moderator)", format_number(removed.others)),
            ]),
        );
    }
    out
}

/// Top rooms, with All / DMs / Private / Public tabs for the types that have rooms.
fn top_rooms(out: &mut String, stats: &Stats) {
    let Some(rooms) = stats.rooms.as_ref() else {
        return;
    };
    let Some(top) = rooms.top.as_deref().filter(|t| !t.is_empty()) else {
        return;
    };
    let list = |rooms: &[RoomEntry]| {
        let rows: Vec<_> = rooms
            .iter()
            .take(5)
            .map(|r| (room_link(r), r.messages, format_number(r.messages)))
            .collect();
        ranked(&rows)
    };
    let by_type = rooms.top_by_type.as_ref();
    let tabs: Vec<(&str, &[RoomEntry])> = [
        ("All", Some(top)),
        ("DMs", by_type.and_then(|t| t.dm.as_deref())),
        ("Private", by_type.and_then(|t| t.private.as_deref())),
        ("Public", by_type.and_then(|t| t.public.as_deref())),
    ]
    .into_iter()
    .filter_map(|(label, rooms)| Some((label, rooms.filter(|r| !r.is_empty())?)))
    .collect();

    let body = if tabs.len() > 1 {
        let mut body = String::from("<div class=\"tabs\">\n");
        for (i, (label, _)) in tabs.iter().enumerate() {
            body.push_str(&format!(
                "<input type=\"radio\" name=\"d1-rooms\" id=\"d1-rooms-{i}\"{}><label for=\"d1-rooms-{i}\">{label}</label>\n",
                if i == 0 { " checked" } else { "" }
            ));
        }
        for (_, rooms) in &tabs {
            body.push_str(&format!("<div class=\"panel\">\n{}</div>\n", list(rooms)));
        }
        body.push_str("</div>\n");
        body
    } else {
        list(top)
    };
    let first = &top[0];
    let take = first
        .percentage
        .map(|p| format!("{} holds {p:.0}% of your messages.", room_name(first)));
    section(out, "Top rooms", take, &body);
}

/// Every message type sent, largest first, with its share of all messages.
fn message_types(out: &mut String, stats: &Stats) {
    let Some(fun) = stats.fun.as_ref() else {
        return;
    };
    let mut types: Vec<(&str, i32)> = [
        ("Text", fun.text_sent),
        ("Images", fun.images_sent),
        ("Videos", fun.videos_sent),
        ("Audio", fun.audio_sent),
        ("Voice messages", fun.voice_sent),
        ("Stickers", fun.stickers_sent),
        ("Polls", fun.polls_started),
        ("Locations", fun.locations_sent),
        ("Files", fun.files_sent),
    ]
    .into_iter()
    .filter_map(|(label, n)| Some((label, n.filter(|n| *n > 0)?)))
    .collect();
    types.sort_by_key(|t| std::cmp::Reverse(t.1));
    let Some(&(top, top_n)) = types.first() else {
        return;
    };
    let sent = stats.summary.messages_sent;
    let rows: Vec<_> = types
        .iter()
        .map(|&(label, n)| {
            let value = match share(n, sent) {
                Some(s) => format!("{} ({s})", format_number(n)),
                None => format_number(n),
            };
            (esc(label), n, value)
        })
        .collect();
    let take =
        share(top_n, sent).map(|s| format!("{s} of your messages were {}.", top.to_lowercase()));
    section(out, "Message types", take, &ranked(&rows));
}

/// Longest and average message, replies and edits.
fn writing(out: &mut String, fun: &Fun, scope: ScopeKind) {
    let rows: Vec<_> = fun_facts(fun, &scope)
        .into_iter()
        .filter(|(_, label, _)| {
            matches!(
                *label,
                "Longest message" | "Average message" | "Replies" | "Edits"
            )
        })
        .map(|(_, label, value)| (label, value))
        .collect();
    if rows.is_empty() {
        return;
    }
    let take = match (fun.longest_message_chars, fun.average_message_chars) {
        (Some(longest), Some(average)) if average > 0 && longest >= 2 * average => Some(format!(
            "Your longest message was {} times your average.",
            format_number((f64::from(longest) / f64::from(average)).round() as i32)
        )),
        _ => None,
    };
    section(out, "How you write", take, &facts(&rows));
}

/// Detail 2: what card 2 draws for the window (calendar for a year, days for a month, years
/// for a life), with values on hover; peaks; hours and weekdays; streak, break and shares.
fn when(stats: &Stats) -> String {
    let mut out = String::new();
    let scope = stats.scope.kind;
    let activity = stats.activity.as_ref();
    let map =
        |f: fn(&Activity) -> &Option<HashMap<String, i32>>| activity.and_then(|a| nonzero(f(a)));
    // The busiest unit of the chart drawn here is its takeaway, not a peak.
    let mut charted = None;
    match scope {
        ScopeKind::Year => {
            // Detail 1 charts the months.
            charted = map(|a| &a.by_month).map(|_| ScopeKind::Month);
            if let (Some(by_date), Ok(year)) = (map(|a| &a.by_date), stats.scope.key.parse()) {
                section(
                    &mut out,
                    "Calendar",
                    most_active_month(by_date, year),
                    &calendar(by_date, year, scope),
                );
            }
        }
        ScopeKind::Month => {
            let month = NaiveDate::parse_from_str(&format!("{}-01", stats.scope.key), "%Y-%m-%d");
            if let (Some(by_day), Ok(month)) = (map(|a| &a.by_day), month) {
                let points: Vec<_> = (1..=month_days(month.year(), month.month()))
                    .map(|d| {
                        let n = bucket(by_day, &format!("{d:02}"));
                        (format!("{}-{d:02}", stats.scope.key), n)
                    })
                    .collect();
                // The stats' peak day, as on the card: the bars alone cannot break a tie.
                let peak = stats.summary.peaks.as_ref().and_then(|p| p.day.as_ref());
                let take = peak
                    .filter(|p| p.messages > 0)
                    .map(|p| {
                        format!(
                            "{} was your busiest day ({}).",
                            day_label(&p.day, scope),
                            count(p.messages, "message")
                        )
                    })
                    .or_else(|| busiest(&points, "day", scope));
                section(&mut out, "By day", take, &bars(&points, "message", scope));
                charted = Some(ScopeKind::Day);
            }
        }
        ScopeKind::Life => {
            if let Some(by_year) = map(|a| &a.by_year) {
                let mut points: Vec<_> = by_year.iter().map(|(k, n)| (k.clone(), *n)).collect();
                points.sort();
                section(
                    &mut out,
                    "By year",
                    busiest(&points, "year", scope),
                    &bars(&points, "message", scope),
                );
                charted = Some(ScopeKind::Year);
            }
        }
        ScopeKind::Week | ScopeKind::Day => {}
    }
    peaks(&mut out, stats, charted);
    if let Some(by_hour) = map(|a| &a.by_hour) {
        let points: Vec<_> = (0..24)
            .map(|h| {
                let key = format!("{h:02}");
                let n = bucket(by_hour, &key);
                (key, n)
            })
            .collect();
        section(
            &mut out,
            "By hour (local time)",
            time_of_day(&points),
            &bars(&points, "message", scope),
        );
    }
    if let Some(by_weekday) = map(|a| &a.by_weekday).filter(|_| scope != ScopeKind::Day) {
        let points: Vec<_> = WEEKDAYS
            .iter()
            .map(|d| (d.to_string(), bucket(by_weekday, d)))
            .collect();
        section(
            &mut out,
            "By weekday",
            busiest(&points, "weekday", scope),
            &bars(&points, "message", scope),
        );
    }
    if let Some(fun) = stats.fun.as_ref() {
        habits(
            &mut out,
            fun,
            scope,
            activity.and_then(|a| a.by_date.as_ref()),
        );
    }
    out
}

/// "Oct had the most active days: 23 of 31."
fn most_active_month(by_date: &HashMap<String, i32>, year: i32) -> Option<String> {
    let mut active = [0; 12];
    for (day, n) in by_date {
        if let Ok(day) = NaiveDate::parse_from_str(day, "%Y-%m-%d") {
            if *n > 0 && day.year() == year {
                active[day.month0() as usize] += 1;
            }
        }
    }
    let (m, days) = active.iter().enumerate().rev().max_by_key(|(_, n)| **n)?;
    (*days > 0).then(|| {
        format!(
            "{} had the most active days: {days} of {}.",
            MONTHS[m],
            month_days(year, m as u32 + 1)
        )
    })
}

/// One row per month, one cell per day; days with messages carry `data-period` and a title.
fn calendar(by_date: &HashMap<String, i32>, year: i32, scope: ScopeKind) -> String {
    let max = by_date.values().copied().max().unwrap_or(0).max(1);
    let cell = 300.0 / 31.0;
    let size = cell - 1.5;
    let mut out = format!(
        "<svg class=\"chart cal\" viewBox=\"0 0 320 {:.0}\">\n",
        12.0 * cell
    );
    for (m, name) in (1..=12).zip(MONTHS) {
        let y = f64::from(m - 1) * cell;
        out.push_str(&format!(
            "<text x=\"0\" y=\"{:.1}\" font-size=\"7\" fill=\"currentColor\" fill-opacity=\".6\">{name}</text>\n",
            y + cell * 0.7
        ));
        for d in 1..=month_days(year, m) {
            let key = format!("{year}-{m:02}-{d:02}");
            let x = 20.0 + f64::from(d - 1) * cell;
            let n = bucket(by_date, &key);
            if n > 0 {
                out.push_str(&format!(
                    "<rect data-period=\"{key}\" x=\"{x:.1}\" y=\"{y:.1}\" width=\"{size:.1}\" height=\"{size:.1}\" rx=\"1.5\" \
                     fill=\"{ACCENT}\" fill-opacity=\"{:.2}\"><title>{}: {}</title></rect>",
                    0.25 + 0.75 * f64::from(n) / f64::from(max),
                    esc(&period_label(&key, scope)),
                    count(n, "message")
                ));
            } else {
                out.push_str(&format!(
                    "<rect x=\"{x:.1}\" y=\"{y:.1}\" width=\"{size:.1}\" height=\"{size:.1}\" rx=\"1.5\" fill=\"currentColor\" fill-opacity=\".08\"/>"
                ));
            }
        }
        out.push('\n');
    }
    out.push_str("</svg>\n");
    out
}

/// Busiest year, month, week and day finer than the window, except the unit `charted` here.
fn peaks(out: &mut String, stats: &Stats, charted: Option<ScopeKind>) {
    let Some(peaks) = stats.summary.peaks.as_ref() else {
        return;
    };
    let scope = stats.scope.kind;
    let show = |unit: ScopeKind| finer(unit, &scope) && charted != Some(unit);
    let rows: Vec<_> = [
        (
            "Busiest year",
            ScopeKind::Year,
            peaks.year.as_ref().map(|p| (p.year.clone(), p.messages)),
        ),
        (
            "Busiest month",
            ScopeKind::Month,
            peaks.month.as_ref().map(|p| (p.month.clone(), p.messages)),
        ),
        (
            "Busiest week",
            ScopeKind::Week,
            peaks
                .week
                .as_ref()
                .map(|p| (week_label(&p.week, scope), p.messages)),
        ),
        (
            "Busiest day",
            ScopeKind::Day,
            peaks
                .day
                .as_ref()
                .map(|p| (day_label(&p.day, scope), p.messages)),
        ),
    ]
    .into_iter()
    .filter(|(_, unit, _)| show(*unit))
    .filter_map(|(label, _, peak)| {
        let (when, n) = peak.filter(|p| p.1 > 0)?;
        Some((label, format!("{when}, {}", count(n, "message"))))
    })
    .collect();
    if !rows.is_empty() {
        section(out, "Peaks", None, &facts(&rows));
    }
}

/// "Evenings (18:00-23:59) carry 45% of your messages." from 24 hourly points.
fn time_of_day(points: &[(String, i32)]) -> Option<String> {
    const PARTS: [&str; 4] = [
        "Nights (00:00-05:59)",
        "Mornings (06:00-11:59)",
        "Afternoons (12:00-17:59)",
        "Evenings (18:00-23:59)",
    ];
    let total: i32 = points.iter().map(|p| p.1).sum();
    let sums: Vec<i32> = points
        .chunks(6)
        .map(|c| c.iter().map(|p| p.1).sum())
        .collect();
    let (i, n) = sums.iter().enumerate().rev().max_by_key(|(_, n)| **n)?;
    let part = PARTS.get(i)?;
    Some(format!(
        "{part} carry {} of your messages.",
        share(*n, total)?
    ))
}

type Span = (i64, NaiveDate, NaiveDate);

/// Longest run of active days and longest gap between two active days in `by_date`, as
/// (days, first, last); the earliest wins a tie.
fn spans(by_date: &HashMap<String, i32>) -> (Option<Span>, Option<Span>) {
    let mut days: Vec<NaiveDate> = by_date
        .iter()
        .filter(|(_, n)| **n > 0)
        .filter_map(|(d, _)| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok())
        .collect();
    days.sort();
    let Some(&first) = days.first() else {
        return (None, None);
    };
    let (mut start, mut streak, mut gap) = (first, (1, first, first), None::<Span>);
    for pair in days.windows(2) {
        let (prev, day) = (pair[0], pair[1]);
        let apart = (day - prev).num_days();
        if apart > 1 {
            if gap.is_none_or(|g| apart - 1 > g.0) {
                if let (Some(from), Some(to)) = (prev.succ_opt(), day.pred_opt()) {
                    gap = Some((apart - 1, from, to));
                }
            }
            start = day;
        }
        let len = (day - start).num_days() + 1;
        if len > streak.0 {
            streak = (len, start, day);
        }
    }
    (Some(streak), gap)
}

/// Streak and break (with their dates when the calendar has them), weekend and night owl shares.
fn habits(out: &mut String, fun: &Fun, scope: ScopeKind, by_date: Option<&HashMap<String, i32>>) {
    // Streaks, breaks and weekends need more than one day.
    let apart = finer(ScopeKind::Day, &scope);
    let (streak, gap) = by_date.map(spans).unwrap_or_default();
    let span = |days: Option<i32>, span: Option<Span>| {
        let days = days.filter(|_| apart)?;
        let mut text = count(days, "day");
        if let Some((_, from, to)) = span.filter(|s| s.0 == i64::from(days)) {
            text.push_str(&format!(
                ", {} to {}",
                from.format("%-d %b"),
                to.format("%-d %b")
            ));
        }
        Some(text)
    };
    // The weekend share is the takeaway, not a row.
    let take = fun.weekend_share.filter(|_| apart).map(|s| {
        format!(
            "Weekends carry {} of your messages, {} than their 2 days in 7.",
            percent(s),
            if s > 2.0 / 7.0 { "more" } else { "less" }
        )
    });
    let rows: Vec<_> = [
        ("Longest streak", span(fun.longest_streak_days, streak)),
        ("Longest break", span(fun.longest_break_days, gap)),
        ("Night owl (00:00-05:59)", fun.night_owl_share.map(percent)),
    ]
    .into_iter()
    .filter_map(|(label, value)| Some((label, value?)))
    .collect();
    if rows.is_empty() && take.is_none() {
        return;
    }
    let body = if rows.is_empty() {
        String::new()
    } else {
        facts(&rows)
    };
    section(out, "Streaks and habits", take, &body);
}

/// (rule, your value, threshold) of one persona rule; no value when the stats lack it.
type Rule<'a> = (&'a str, Option<String>, String);

/// Detail 3: the persona, and every rule it is picked from with your value and its threshold.
fn who(stats: &Stats) -> String {
    let Some(p) = persona(stats) else {
        return String::new();
    };
    let messages = stats.summary.messages_sent;
    let sent = f64::from(messages);
    let fun = stats.fun.as_ref();
    let n = |f: fn(&Fun) -> Option<i32>| fun.and_then(f).unwrap_or(0);
    let or_more = |s: f64| format!("{} or more", percent(s));
    let of_messages = |part: i32, what: &str, s: f64| {
        format!(
            "{} of {} messages {what} ({})",
            format_number(part),
            format_number(messages),
            percent(s)
        )
    };
    let by_hour = stats.activity.as_ref().and_then(|a| a.by_hour.as_ref());
    let evening = &persona::EVENING_HOURS;
    let time: [Rule; 5] = [
        (
            "Night",
            fun.and_then(|f| f.night_owl_share)
                .map(|s| format!("{} of messages between 00:00 and 06:00", percent(s))),
            or_more(persona::NIGHT_SHARE),
        ),
        (
            "Early",
            by_hour
                .and_then(persona::early_share)
                .map(|s| format!("{} of messages between 05:00 and 09:00", percent(s))),
            or_more(persona::EARLY_SHARE),
        ),
        (
            "Weekend",
            fun.and_then(|f| f.weekend_share)
                .filter(|_| stats.scope.kind != ScopeKind::Day)
                .map(|s| format!("{} of messages on weekends", percent(s))),
            or_more(persona::WEEKEND_SHARE),
        ),
        (
            "Evening",
            by_hour
                .and_then(busiest_hour)
                .map(|h| format!("busiest hour {h:02}:00")),
            format!(
                "busiest hour {:02}:00 to {:02}:00",
                evening.start(),
                evening.end()
            ),
        ),
        ("Daytime", Some(String::new()), "no rule above met".into()),
    ];
    let replies = n(|f| f.replies_sent);
    let edits = n(|f| f.edits);
    let quiet = n(|f| f.lurking_rooms).saturating_add(n(|f| f.unopened_rooms));
    let active = stats.summary.active_rooms;
    let role: [Rule; 7] = [
        (
            "Thread Weaver",
            stats
                .threads
                .as_ref()
                .and_then(|t| t.share.map(|s| of_messages(t.messages, "in threads", s))),
            or_more(persona::THREAD_SHARE),
        ),
        (
            "Replier",
            Some(of_messages(
                replies,
                "are replies",
                f64::from(replies) / sent,
            )),
            or_more(persona::REPLY_SHARE),
        ),
        (
            "Reactor",
            Some(format!(
                "{} reactions given for {} messages",
                format_number(n(|f| f.reactions_given)),
                format_number(messages)
            )),
            "as many reactions as messages".into(),
        ),
        (
            "Caller",
            Some(format!(
                "{} on calls",
                duration(stats.calls.as_ref().map_or(0, |c| c.minutes))
            )),
            format!("{} or more", duration(persona::CALL_MINUTES)),
        ),
        (
            "Quiet Reader",
            Some(format!(
                "{} read silently or never opened, {} where you talked",
                count(quiet, "room"),
                format_number(active)
            )),
            format!(
                "{} or more",
                format_number(persona::QUIET_RATIO.saturating_mul(active).max(1))
            ),
        ),
        (
            "Editor",
            Some(format!(
                "{} edits for {} messages ({})",
                format_number(edits),
                format_number(messages),
                percent(f64::from(edits) / sent)
            )),
            or_more(persona::EDIT_SHARE),
        ),
        ("Talker", Some(String::new()), "no rule above met".into()),
    ];
    let body = format!(
        "{}{}",
        rules("Time", &time, p.time),
        rules("Role", &role, p.role)
    );
    let mut out = String::new();
    section(
        &mut out,
        &p.name,
        Some("Each part is the first rule met, top to bottom.".into()),
        &body,
    );
    out
}

/// A table of rules, the `hit` one marked; rules without a value are left out.
fn rules(part: &str, rows: &[Rule], hit: &str) -> String {
    let mut out =
        format!("<table class=\"rules\">\n<tr><th>{part}</th><th>You</th><th>Needs</th></tr>\n");
    for (rule, value, needs) in rows {
        let Some(value) = value else {
            continue;
        };
        out.push_str(&format!(
            "<tr{}><th>{rule}</th><td>{}</td><td>{}</td></tr>\n",
            if *rule == hit { " class=\"hit\"" } else { "" },
            esc(value),
            esc(needs)
        ));
    }
    out.push_str("</table>\n");
    out
}

/// Detail 4: messages by room type and encrypted share over time, rooms created by type, room
/// versions, and what the quiet-room and UTD counts mean.
fn how(stats: &Stats) -> String {
    let mut out = String::new();
    room_types(&mut out, stats);
    encryption(&mut out, stats);
    if let Some(created) = stats.created_rooms.as_ref() {
        let rows: Vec<_> = [
            ("DMs", created.dm_rooms),
            ("Private rooms", created.private_rooms),
            ("Public rooms", created.public_rooms),
        ]
        .into_iter()
        .filter_map(|(label, n)| Some((label, format_number(n.filter(|n| *n > 0)?))))
        .collect();
        if !rows.is_empty() {
            section(&mut out, "Rooms you created", None, &facts(&rows));
        }
    }
    room_versions(&mut out, stats);
    meanings(&mut out, stats);
    out
}

/// Messages by room type, stacked per period; takeaway: when DMs (else the next type) peaked.
fn room_types(out: &mut String, stats: &Stats) {
    let Some(by_period) = stats
        .rooms
        .as_ref()
        .and_then(|r| r.messages_by_room_type_by_period.as_ref())
    else {
        return;
    };
    let Some(periods) = timeline(stats, by_period.keys()) else {
        return;
    };
    let pick = |f: fn(&MessagesByRoomType) -> Option<i32>| -> Vec<i32> {
        periods
            .iter()
            .map(|p| by_period.get(p).and_then(f).unwrap_or(0))
            .collect()
    };
    let series = [
        ("DMs", SERIES[0], pick(|m| m.dm)),
        ("Private rooms", SERIES[1], pick(|m| m.private)),
        ("Public rooms", SERIES[2], pick(|m| m.public)),
    ];
    // The earliest period wins a tie.
    let take = series.iter().find_map(|(name, _, values)| {
        let (i, n) = values.iter().enumerate().rev().max_by_key(|(_, n)| **n)?;
        (*n > 0).then(|| {
            format!(
                "{name} peaked in {} ({}).",
                period_name(&periods[i]),
                format_number(*n)
            )
        })
    });
    if take.is_none() {
        return;
    }
    let scope = stats.scope.kind;
    section(
        out,
        &format!("Messages by room type, by {}", per(scope)),
        take,
        &stacked_bars(&periods, &series, scope),
    );
}

/// Share of encrypted messages per period with messages (`encrypted_by_period` over
/// `activity.by_month`, matched on the month, or `by_year` in a life window).
fn encryption(out: &mut String, stats: &Stats) {
    let scope = stats.scope.kind;
    let Some(encrypted) = stats
        .fun
        .as_ref()
        .and_then(|f| nonzero(&f.encrypted_by_period))
    else {
        return;
    };
    let totals = stats.activity.as_ref().and_then(|a| {
        if scope == ScopeKind::Life {
            a.by_year.as_ref()
        } else {
            a.by_month.as_ref()
        }
    });
    let (Some(totals), Some(periods)) = (totals, timeline(stats, encrypted.keys())) else {
        return;
    };
    let points: Vec<(String, i32)> = periods
        .into_iter()
        .filter_map(|p| {
            let key = if scope == ScopeKind::Life {
                p.as_str()
            } else {
                p.get(5..)?
            };
            let total = bucket(totals, key);
            (total > 0).then(|| {
                let s = f64::from(bucket(encrypted, &p)) / f64::from(total);
                (p, (100.0 * s).round().clamp(0.0, 100.0) as i32)
            })
        })
        .collect();
    // The earliest period wins a tie.
    let (Some(high), Some(low)) = (
        points.iter().rev().max_by_key(|p| p.1),
        points.iter().min_by_key(|p| p.1),
    ) else {
        return;
    };
    let take = if high.1 == low.1 {
        format!("{}% of your messages every {}.", high.1, per(scope))
    } else {
        format!(
            "Most encrypted in {} ({}%), least in {} ({}%).",
            period_name(&high.0),
            high.1,
            period_name(&low.0),
            low.1
        )
    };
    let (periods, shares): (Vec<String>, Vec<i32>) = points.into_iter().unzip();
    section(
        out,
        &format!("Encrypted share, by {}", per(scope)),
        Some(take),
        &lines(&periods, &[("encrypted", ACCENT, shares)], scope, true),
    );
}

/// Joined rooms by version, most common first, then by version.
fn room_versions(out: &mut String, stats: &Stats) {
    let Some(versions) = stats.room_versions.as_ref() else {
        return;
    };
    let mut versions: Vec<(&String, i32)> = versions
        .iter()
        .filter(|(_, n)| **n > 0)
        .map(|(v, n)| (v, *n))
        .collect();
    versions.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
    let Some((top, _)) = versions.first() else {
        return;
    };
    let rows: Vec<_> = versions
        .iter()
        .map(|(v, n)| (format!("Version {}", esc(v)), *n, count(*n, "room")))
        .collect();
    section(
        out,
        "Room versions",
        Some(format!("Most of your rooms run version {top}.")),
        &ranked(&rows),
    );
}

/// Detail 7: your spaces by your messages with their sub-spaces, rooms in a space, and spaces
/// joined over the window.
fn spaces_detail(stats: &Stats) -> String {
    let Some(spaces) = stats.spaces.as_ref().filter(|s| s.total > 0) else {
        return String::new();
    };
    let scope = stats.scope.kind;
    let mut out = String::new();

    let total = count(spaces.total, "space");
    // With one top-level space, "holds most" says nothing.
    let take = match spaces
        .top
        .first()
        .filter(|s| s.messages > 0 && spaces.top.len() > 1)
    {
        Some(top) => format!(
            "You are in {total}; {} holds most of your messages.",
            top.name
        ),
        None => format!("You are in {total}."),
    };
    let row = |s: &SpaceEntry, indent: &str| {
        let rooms = if s.rooms > 0 {
            count(s.rooms, "room")
        } else {
            "no rooms you're in".to_string()
        };
        (
            format!("{indent}{} <small>({rooms})</small>", esc(&s.name)),
            s.messages,
            count(s.messages, "message"),
        )
    };
    let rows: Vec<_> = spaces
        .top
        .iter()
        .flat_map(|s| std::iter::once(row(s, "")).chain(s.subs.iter().map(|c| row(c, "↳ "))))
        .collect();
    let body = if rows.is_empty() {
        String::new()
    } else {
        ranked(&rows)
    };
    section(&mut out, "Your spaces", Some(take), &body);

    if spaces.rooms > 0 {
        let mut rows = vec![
            ("In a space", format_number(spaces.rooms_in_space)),
            (
                "On their own",
                format_number(spaces.rooms.saturating_sub(spaces.rooms_in_space).max(0)),
            ),
        ];
        if let Some(n) = spaces.rooms_in_several {
            rows.push(("In several spaces", format_number(n)));
        }
        if let Some(s) = spaces
            .messages_in_space
            .and_then(|n| share(n, stats.summary.messages_sent))
        {
            rows.push(("Your messages in a space", s));
        }
        let take = format!(
            "{} of your {} are in a space.",
            format_number(spaces.rooms_in_space),
            count(spaces.rooms, "room")
        );
        section(&mut out, "Rooms in a space", Some(take), &facts(&rows));
    }

    let mut body = String::new();
    if let Some((by_period, periods)) = spaces
        .by_period
        .as_ref()
        .and_then(|b| Some((b, timeline(stats, b.keys())?)))
    {
        let points = points_of(&periods, Some(by_period));
        if points.iter().any(|p| p.1 > 0) {
            // From the window start; a life window from its first period.
            let start = spaces
                .joined
                .map(|joined| spaces.total.saturating_sub(joined))
                .or(points.first().map(|p| p.1))
                .unwrap_or(0);
            body.push_str(&since_bars(&points, start, |n| count(n, "space"), scope));
        }
    }
    let months: Vec<_> = spaces
        .joined_months
        .iter()
        .map(|j| (period_label(&j.month, scope), j.name.clone()))
        .collect();
    if !months.is_empty() {
        body.push_str(&facts(&months));
    }
    let take = spaces
        .joined
        .filter(|n| *n > 0)
        .map(|n| format!("You joined {}{}.", count(n, "space"), this(scope)));
    if take.is_some() || !body.is_empty() {
        section(&mut out, "Spaces joined", take, &body);
    }
    out.push_str(
        "<p class=\"none\">Rooms include DMs. A room listed by several spaces counts once. \
         Sub-spaces count as spaces. Spaces and rooms you have left are not counted.</p>\n",
    );
    out
}

/// Never opened, read silently and UTDs, each with what it means.
fn meanings(out: &mut String, stats: &Stats) {
    let fun = stats.fun.as_ref();
    let positive = |n: Option<i32>| n.filter(|n| *n > 0);
    // Past windows have no "never opened": their silent rooms include them.
    let opened_known = fun.is_some_and(|f| f.unopened_rooms.is_some());
    let mut rows = Vec::new();
    if let Some(n) = positive(fun.and_then(|f| f.unopened_rooms)) {
        rows.push((
            format!("{} never opened", count(n, "room")),
            "Rooms where others wrote and you neither wrote nor read: your read receipts and marker are older than their messages."
                .to_string(),
        ));
    }
    if let Some(n) = positive(fun.and_then(|f| f.lurking_rooms)) {
        rows.push(if opened_known {
            (
                format!("{} read silently", count(n, "room")),
                "Rooms you opened and read, where others wrote and you did not.".to_string(),
            )
        } else {
            (
                format!("{} silent {}", format_number(n), if n == 1 { "room" } else { "rooms" }),
                "Rooms where others wrote and you did not, whether you read them or not: what you opened is only known for periods that include today."
                    .to_string(),
            )
        });
    }
    if let Some(n) = positive(stats.coverage.undecrypted_events) {
        rows.push((
            count(n, "UTD"),
            "Events this device could not decrypt when it scanned (unable-to-decrypt). Their keys may still arrive: scanning again can lower this number."
                .to_string(),
        ));
    }
    if !rows.is_empty() {
        section(out, "What these numbers mean", None, &facts(&rows));
    }
}

/// Detail 5: reactions received and given, most reacted messages, threads.
fn with_whom(stats: &Stats) -> String {
    let mut out = String::new();
    if let Some(reactions) = stats.reactions.as_ref() {
        received(&mut out, reactions);
    }
    given(&mut out, stats);
    if let Some(top) = stats
        .reactions
        .as_ref()
        .and_then(|r| r.top_messages.as_deref())
        .filter(|t| !t.is_empty())
    {
        let rows: Vec<_> = top
            .iter()
            .enumerate()
            .map(|(i, m)| {
                (
                    link(&m.permalink, &format!("Message {}", i + 1)),
                    m.reaction_count,
                    count(m.reaction_count, "reaction"),
                )
            })
            .collect();
        section(&mut out, "Most reacted messages", None, &ranked(&rows));
    }
    if let Some(threads) = stats.threads.as_ref() {
        thread_facts(&mut out, threads);
    }
    out
}

/// The top 5 reactions on your messages; takeaway: the top one's share of them all.
fn received(out: &mut String, reactions: &Reactions) {
    let Some(top) = reactions.top_emojis.as_deref().filter(|t| !t.is_empty()) else {
        return;
    };
    let rows: Vec<_> = top
        .iter()
        .take(5)
        .map(|e| (esc(&e.emoji), e.count, format_number(e.count)))
        .collect();
    let take = reactions
        .total
        .and_then(|total| share(top[0].count, total))
        .map(|s| format!("{} is {s} of the reactions on your messages.", top[0].emoji));
    section(out, "Reactions on your messages", take, &ranked(&rows));
}

/// Your top 3 emojis over time, reactions given and favorite reaction.
fn given(out: &mut String, stats: &Stats) {
    let scope = stats.scope.kind;
    let mut body = String::new();
    let mut take = None;
    if let Some(by_emoji) = stats
        .reactions
        .as_ref()
        .and_then(|r| r.given_top_by_period.as_ref())
    {
        let mut emojis: Vec<(&String, &HashMap<String, i32>, i64)> = by_emoji
            .iter()
            .map(|(e, by_period)| {
                (
                    e,
                    by_period,
                    by_period.values().map(|n| i64::from(*n)).sum(),
                )
            })
            .filter(|e| e.2 > 0)
            .collect();
        emojis.sort_by(|a, b| b.2.cmp(&a.2).then(a.0.cmp(b.0)));
        emojis.truncate(3);
        let keys = emojis.iter().flat_map(|e| e.1.keys());
        if let Some(periods) = timeline(stats, keys).filter(|_| !emojis.is_empty()) {
            let series: Vec<(&str, &str, Vec<i32>)> = emojis
                .iter()
                .zip(SERIES)
                .map(|((emoji, by_period, _), colour)| {
                    let values = periods.iter().map(|p| bucket(by_period, p)).collect();
                    (emoji.as_str(), colour, values)
                })
                .collect();
            take = leader_change(&periods, &series, scope);
            body.push_str(&lines(&periods, &series, scope, false));
        }
    }
    let fun = stats.fun.as_ref();
    let rows: Vec<_> = [
        (
            "Reactions given",
            fun.and_then(|f| f.reactions_given)
                .filter(|n| *n > 0)
                .map(format_number),
        ),
        (
            "Favorite reaction",
            fun.and_then(|f| f.favorite_reaction.clone()),
        ),
    ]
    .into_iter()
    .filter_map(|(label, value)| Some((label, value?)))
    .collect();
    if !rows.is_empty() {
        body.push_str(&facts(&rows));
    }
    if !body.is_empty() {
        section(out, "Reactions you gave", take, &body);
    }
}

/// "👍 took over from 😂 in July." at the first period another series leads (a tie keeps the
/// leader), else "😂 led every month."; None without data.
fn leader_change(
    periods: &[String],
    series: &[(&str, &str, Vec<i32>)],
    scope: ScopeKind,
) -> Option<String> {
    let mut leader: Option<usize> = None;
    for (i, key) in periods.iter().enumerate() {
        let value = |s: usize| series.get(s).map_or(0, |s| at(&s.2, i));
        // The first series wins a tie.
        let best = (0..series.len())
            .rev()
            .max_by_key(|s| value(*s))
            .filter(|s| value(*s) > 0);
        match (leader, best) {
            (None, Some(best)) => leader = Some(best),
            (Some(old), Some(new)) if value(new) > value(old) => {
                return Some(format!(
                    "{} took over from {} in {}.",
                    series.get(new)?.0,
                    series.get(old)?.0,
                    period_name(key)
                ));
            }
            _ => {}
        }
    }
    Some(format!(
        "{} led every {}.",
        series.get(leader?)?.0,
        per(scope)
    ))
}

/// Busiest thread, replies to your threads, rooms with the most thread messages.
fn thread_facts(out: &mut String, threads: &Threads) {
    let mut body = String::new();
    if let Some(busiest) = threads.busiest_thread.as_ref().filter(|b| b.replies > 0) {
        let replies = format!(
            "{} {}",
            format_number(busiest.replies),
            if busiest.replies == 1 {
                "reply"
            } else {
                "replies"
            }
        );
        body.push_str(&format!(
            "<p>Busiest thread: {}</p>\n",
            link(&busiest.permalink, &replies)
        ));
    }
    if let Some(replies) = threads.replies_received.filter(|n| *n > 0) {
        let value = match threads.started.filter(|n| *n > 0) {
            Some(started) => format!(
                "{} on {} you started",
                format_number(replies),
                count(started, "thread")
            ),
            None => format_number(replies),
        };
        body.push_str(&facts(&[("Replies to your threads", value)]));
    }
    let top = threads.top_rooms.as_deref().filter(|t| !t.is_empty());
    if let Some(top) = top {
        let rows: Vec<_> = top
            .iter()
            .take(5)
            .map(|r| (room_link(r), r.messages, format_number(r.messages)))
            .collect();
        body.push_str("<p>Rooms with the most thread messages</p>\n");
        body.push_str(&ranked(&rows));
    }
    if body.is_empty() {
        return;
    }
    let take = top.and_then(|top| {
        let s = share(top[0].messages, threads.messages)?;
        Some(format!(
            "{} holds {s} of your thread messages.",
            room_name(&top[0])
        ))
    });
    section(out, "Threads", take, &body);
}

/// Detail 6: calls by kind, calls over time, and how long they lasted.
fn calls(stats: &Stats) -> String {
    let mut out = String::new();
    if let Some(calls) = stats.calls.as_ref() {
        call_details(&mut out, stats, calls);
        call_length(&mut out, calls);
    }
    out
}

/// Calls by kind with minutes, DM vs group, and calls over time.
fn call_details(out: &mut String, stats: &Stats, calls: &Calls) {
    let scope = stats.scope.kind;
    // The total is the card's headline; average and longest are in the Length section.
    let rows: Vec<_> = call_facts(calls)
        .into_iter()
        .filter(|(_, label, _)| !["Calls", "Average call", "Longest call"].contains(label))
        .map(|(_, label, value)| (label, value.replace(" · ", ", ")))
        .collect();
    let mut body = if rows.is_empty() {
        String::new()
    } else {
        facts(&rows)
    };
    let mut take = None;
    let by_period = calls.by_period.as_ref();
    if let Some((by_period, periods)) =
        by_period.and_then(|b| Some((b, timeline(stats, b.keys())?)))
    {
        let of = |f: fn(&CallPeriod) -> i32| -> Vec<(String, i32)> {
            periods
                .iter()
                .map(|p| (p.clone(), by_period.get(p).map_or(0, f)))
                .collect()
        };
        let points = of(|c| c.count);
        // The earliest period wins a tie.
        let most = |points: &[(String, i32)]| {
            let (p, n) = points.iter().rev().max_by_key(|p| p.1)?;
            (*n > 0).then(|| (period_name(p), *n))
        };
        // By minutes, like the card; by count when no call has a length (Jitsi).
        take = most(&of(|c| c.minutes))
            .map(|(p, n)| format!("{p} had the most time on calls ({}).", duration(n)))
            .or_else(|| {
                most(&points)
                    .map(|(p, n)| format!("{p} had the most calls ({}).", format_number(n)))
            });
        if points.iter().any(|p| p.1 > 0) {
            body.push_str(&bars(&points, "call", scope));
        }
    }
    if !body.is_empty() {
        section(out, "Calls", take, &body);
    }
}

/// Average (over the calls with a length: Element Call and legacy), longest and total minutes.
fn call_length(out: &mut String, calls: &Calls) {
    if calls.minutes <= 0 {
        return;
    }
    let average = average_call_minutes(calls);
    let rows: Vec<_> = [
        ("Average", average),
        ("Longest", calls.longest_minutes.filter(|n| *n > 0)),
        ("Total", Some(calls.minutes)),
    ]
    .into_iter()
    .filter_map(|(label, n)| Some((label, duration(n?))))
    .collect();
    let take = average.map(|n| format!("Your calls lasted {} on average.", duration(n)));
    section(out, "Length", take, &facts(&rows));
}

/// Detail 8: servers of the people in your rooms, people and servers over time, who wrote, and
/// how far your messages reached. Counted over the rooms joined today.
fn where_(stats: &Stats) -> String {
    let Some(fed) = stats.federation.as_ref() else {
        return String::new();
    };
    let own = stats
        .account
        .user_id
        .split_once(':')
        .map_or("", |(_, server)| server);
    let mut out = String::new();
    top_servers(&mut out, fed, own);
    people_and_servers(&mut out, stats, fed);
    who_wrote(&mut out, stats, fed);
    reach(&mut out, stats, fed, own);
    let mut note = "Counted over the rooms you are in today.".to_string();
    if let Some(n) = fed.approximate_rooms.filter(|n| *n > 0) {
        note.push_str(&format!(
            " {} with today's members at both ends.",
            if n == 1 {
                "1 room counts".to_string()
            } else {
                format!("{} rooms count", format_number(n))
            }
        ));
    }
    out.push_str(&format!("<p class=\"none\">{}</p>\n", esc(&note)));
    out
}

/// Top servers by people and by messages received; your own server marked.
fn top_servers(out: &mut String, fed: &Federation, own: &str) {
    let Some(top) = fed.top_servers.first() else {
        return;
    };
    let label = |s: &ServerEntry| {
        let yours = if s.server == own { " (yours)" } else { "" };
        format!("{}{yours}", esc(&s.server))
    };
    let by_people: Vec<_> = fed
        .top_servers
        .iter()
        .map(|s| (label(s), s.people, people(s.people)))
        .collect();
    let mut by_messages: Vec<&ServerEntry> = fed.top_servers.iter().collect();
    by_messages.sort_by_key(|s| std::cmp::Reverse(s.messages_received));
    let by_messages: Vec<_> = by_messages
        .into_iter()
        .map(|s| {
            let n = s.messages_received;
            (label(s), n, count(n, "message"))
        })
        .collect();
    let take = share(top.people, fed.people.end)
        .map(|s| format!("{s} of the people in your rooms are on {}.", top.server));
    section(
        out,
        "Servers",
        take,
        &tabs(
            "d6-srv",
            &[
                ("By people", ranked(&by_people)),
                ("By messages received", ranked(&by_messages)),
            ],
        ),
    );
}

/// "12 more servers", "1 fewer person", "the same number of servers".
fn more(delta: i32, one: &str, many: &str) -> String {
    if delta == 0 {
        return format!("the same number of {many}");
    }
    let n = delta.saturating_abs();
    format!(
        "{} {} {}",
        format_number(n),
        if delta < 0 { "fewer" } else { "more" },
        if n == 1 { one } else { many }
    )
}

/// `map` at each period, 0 when missing.
fn points_of(periods: &[String], map: Option<&HashMap<String, i32>>) -> Vec<(String, i32)> {
    periods
        .iter()
        .map(|p| (p.clone(), map.map_or(0, |m| bucket(m, p))))
        .collect()
}

/// People and servers at the end of each period (year, life), else at both ends of the window.
fn people_and_servers(out: &mut String, stats: &Stats, fed: &Federation) {
    let scope = stats.scope.kind;
    let by_period = fed.people_by_period.as_ref();
    let Some(periods) = by_period.and_then(|m| timeline(stats, m.keys())) else {
        let rows: Vec<_> = [
            ("People at the start", fed.people.start),
            ("People at the end", Some(fed.people.end)),
            ("Servers at the start", fed.servers.start),
            ("Servers at the end", Some(fed.servers.end)),
        ]
        .into_iter()
        .filter_map(|(label, n)| Some((label, format_number(n?))))
        .collect();
        section(out, "Start and end", None, &facts(&rows));
        return;
    };
    // A life window has no start: no change to tell.
    let take = match (fed.people.start, fed.servers.start) {
        (Some(people), Some(servers)) => Some(format!(
            "Since {}: {}, {}.",
            period_name(&periods[0]),
            more(fed.servers.end.saturating_sub(servers), "server", "servers"),
            more(fed.people.end.saturating_sub(people), "person", "people")
        )),
        _ => None,
    };
    // From the window start; a life window from its first period.
    let since = |points: Vec<(String, i32)>, start: Option<i32>, value: fn(i32) -> String| {
        let start = start.or(points.first().map(|p| p.1)).unwrap_or(0);
        since_bars(&points, start, value, scope)
    };
    let body = tabs(
        "d6-ps",
        &[
            (
                "People",
                since(points_of(&periods, by_period), fed.people.start, people),
            ),
            (
                "Servers",
                since(
                    points_of(&periods, fed.servers_by_period.as_ref()),
                    fed.servers.start,
                    servers,
                ),
            ),
        ],
    );
    section(out, "People and servers", take, &body);
}

/// People who wrote, of all the people in your rooms; running total per period.
fn who_wrote(out: &mut String, stats: &Stats, fed: &Federation) {
    let Some(wrote) = fed.people_wrote else {
        return;
    };
    let scope = stats.scope.kind;
    let when = this(scope);
    // Writers who left are not in `people.end`: no "of the" then.
    let take = if wrote <= fed.people.end {
        format!(
            "{} of the {} in your rooms wrote{when}.",
            format_number(wrote),
            people(fed.people.end)
        )
    } else {
        format!("{} wrote{when}.", people(wrote))
    };
    let by_period = fed.people_wrote_by_period.as_ref();
    let body = by_period
        .and_then(|m| timeline(stats, m.keys()))
        .map(|periods| {
            bars_of(
                &points_of(&periods, by_period),
                |n| format!("{} so far", people(n)),
                scope,
            )
        })
        .unwrap_or_default();
    section(out, "Who wrote", Some(take), &body);
}

/// People and servers your messages reached, running totals per period, and how many are on
/// your own server.
fn reach(out: &mut String, stats: &Stats, fed: &Federation, own: &str) {
    let Some(reach) = fed.reach.as_ref() else {
        return;
    };
    let scope = stats.scope.kind;
    let elsewhere = reach.people.saturating_sub(reach.own_server_people);
    let mut take = format!(
        "Your messages reached {} on {}",
        people(reach.people),
        servers(reach.servers)
    );
    if let Some(s) = share(elsewhere, reach.people) {
        take.push_str(&format!(", {s} outside {own}"));
    }
    take.push('.');
    let mut body = String::new();
    if let Some(by_period) = fed.reach_by_period.as_ref() {
        if let Some(periods) = timeline(stats, by_period.keys()) {
            let points = |f: fn(&ReachPeriod) -> i32| -> Vec<(String, i32)> {
                periods
                    .iter()
                    .map(|p| (p.clone(), by_period.get(p).map_or(0, f)))
                    .collect()
            };
            body.push_str(&tabs(
                "d6-reach",
                &[
                    (
                        "People",
                        bars_of(
                            &points(|r| r.people),
                            |n| format!("{} so far", people(n)),
                            scope,
                        ),
                    ),
                    (
                        "Servers",
                        bars_of(
                            &points(|r| r.servers),
                            |n| format!("{} so far", servers(n)),
                            scope,
                        ),
                    ),
                ],
            ));
        }
    }
    body.push_str(&facts(&[
        (format!("On {own}"), format_number(reach.own_server_people)),
        ("Elsewhere".to_string(), format_number(elsewhere)),
    ]));
    section(out, "Your reach", Some(take), &body);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn example(name: &str) -> Stats {
        Stats::from_json(&std::fs::read_to_string(format!("examples/stats/{name}")).unwrap())
            .unwrap()
    }

    fn html_of(stats: &Stats, slug: &str) -> String {
        render(stats)
            .unwrap()
            .into_iter()
            .find(|d| d.slug == slug)
            .unwrap_or_else(|| panic!("no detail {slug}"))
            .html
    }

    /// Minimal stats: no message, every optional section absent; `extra` is merged on top.
    fn minimal(kind: &str, key: &str, extra: serde_json::Value) -> Stats {
        let mut stats = json!({
            "schema_version": SCHEMA_VERSION,
            "scope": { "type": kind, "key": key },
            "generated_at": "2026-12-20",
            "account": { "user_id": "@a:example.org", "rooms_total": 0 },
            "coverage": { "from": "2026-01-01", "to": "2026-12-31" },
            "summary": { "messages_sent": 0, "active_rooms": 0 }
        });
        if let (Some(base), Some(extra)) = (stats.as_object_mut(), extra.as_object()) {
            base.extend(extra.clone());
        }
        serde_json::from_value(stats).unwrap()
    }

    /// Values of every `data-period` attribute.
    fn periods(html: &str) -> Vec<&str> {
        html.split("data-period=\"")
            .skip(1)
            .filter_map(|rest| rest.split('"').next())
            .collect()
    }

    #[test]
    fn detail_slugs_and_determinism() {
        let stats = example("example-stats.json");
        let details = render(&stats).unwrap();
        let slugs: Vec<_> = details.iter().map(|d| d.slug).collect();
        assert_eq!(
            slugs,
            [
                "1-what",
                "2-when",
                "3-who",
                "4-how",
                "5-with-whom",
                "6-calls",
                "7-spaces",
                "8-where"
            ]
        );
        let titles: Vec<_> = details.iter().map(|d| d.title).collect();
        assert_eq!(
            titles,
            [
                "What you sent",
                "When",
                "Who you are",
                "How",
                "With whom",
                "Your calls",
                "Your spaces",
                "Where your rooms live"
            ]
        );
        let again = render(&stats).unwrap();
        for (a, b) in details.iter().zip(&again) {
            assert_eq!(a.html, b.html);
        }
    }

    #[test]
    fn detail_empty_stats_renders_all_slugs() {
        for kind in ["year", "month", "week", "day", "life"] {
            let details = render(&minimal(kind, "2026", json!({}))).unwrap();
            assert_eq!(details.len(), 8);
            for d in details {
                assert!(
                    d.html.contains("class=\"none\"") || d.html.contains("class=\"dsec\""),
                    "{kind} {}: {}",
                    d.slug,
                    d.html
                );
            }
        }
    }

    #[test]
    fn detail_escapes_and_links_only_matrix_to() {
        let stats = minimal(
            "year",
            "2026",
            json!({
                "summary": { "messages_sent": 8, "active_rooms": 2 },
                "rooms": { "total": 2, "top": [
                    { "name": "<script>x</script>", "messages": 5, "permalink": "javascript:alert(1)" },
                    { "name": "Ok", "messages": 3, "permalink": "https://matrix.to/#/!r:x" }
                ] }
            }),
        );
        let html = html_of(&stats, "1-what");
        assert!(html.contains("&lt;script&gt;"), "{html}");
        assert!(!html.contains("<script"), "{html}");
        assert!(!html.contains("javascript:"), "{html}");
        assert_eq!(
            html.matches("<a href=\"https://matrix.to/#/!r:x\"").count(),
            1,
            "{html}"
        );
    }

    #[test]
    fn detail_5_escapes_and_links_only_matrix_to() {
        let stats = minimal(
            "year",
            "2026",
            json!({
                "reactions": {
                    "top_emojis": [{ "emoji": "<b>", "count": 2 }],
                    "top_messages": [
                        { "permalink": "javascript:alert(1)", "reaction_count": 3 },
                        { "permalink": "https://matrix.to/#/!r:x/$e", "reaction_count": 2 }
                    ],
                    "given_top_by_period": { "<i>": { "2026-02": 1 } }
                },
                "threads": { "messages": 1,
                    "busiest_thread": { "permalink": "javascript:alert(2)", "replies": 1 } }
            }),
        );
        let html = html_of(&stats, "5-with-whom");
        assert!(
            html.contains("&lt;b&gt;") && html.contains("&lt;i&gt;"),
            "{html}"
        );
        assert!(!html.contains("<b>") && !html.contains("<i>"), "{html}");
        assert!(!html.contains("javascript:"), "{html}");
        assert!(html.contains("Busiest thread: 1 reply</p>"), "{html}");
        assert_eq!(html.matches("<a href=").count(), 1, "{html}");
    }

    #[test]
    fn detail_unnamed_room_falls_back() {
        let stats = minimal(
            "year",
            "2026",
            json!({
                "summary": { "messages_sent": 8, "active_rooms": 2 },
                "rooms": { "total": 2, "top": [
                    { "messages": 5, "permalink": "https://matrix.to/#/!a:x" },
                    { "name": "", "messages": 3, "permalink": "https://matrix.to/#/!b:x" }
                ] }
            }),
        );
        let html = html_of(&stats, "1-what");
        assert_eq!(html.matches("(unnamed room)</a>").count(), 2, "{html}");
        assert!(!html.contains("\"></a>"), "{html}");
    }

    #[test]
    fn detail_month_window_has_no_period_charts() {
        let stats = example("example-stats-2026-03.json");
        for slug in ["1-what", "2-when"] {
            let html = html_of(&stats, slug);
            // A month key is `YYYY-MM`; day keys (`2026-03-15`) belong to the by-day chart.
            let month_key = |p: &&str| p.len() == 7 && p.as_bytes()[4] == b'-';
            assert!(!periods(&html).iter().any(month_key), "{slug}: {html}");
            assert!(!html.to_lowercase().contains("per month"), "{slug}: {html}");
        }
        assert!(html_of(&stats, "1-what").contains("class=\"rows\""));
        let when = html_of(&stats, "2-when");
        assert!(when.contains("class=\"facts\""), "{when}");
        assert!(periods(&when).contains(&"2026-03-21"), "{when}");
        assert!(
            when.contains("<p class=\"take\">Sat 21 Mar was your busiest day"),
            "{when}"
        );
    }

    #[test]
    fn detail_1_what_year() {
        let stats = example("example-stats.json");
        let html = html_of(&stats, "1-what");
        let months = periods(&html);
        assert_eq!(
            months.iter().filter(|p| p.starts_with("2026-")).count(),
            12,
            "{html}"
        );
        assert!(
            html.contains("<title>Mar 2026: 380 messages</title>"),
            "{html}"
        );
        for tab in ["All", "DMs", "Private", "Public"] {
            assert!(html.contains(&format!(">{tab}</label>")), "{tab}: {html}");
        }
        for label in [
            "Text",
            "Images",
            "Videos",
            "Audio",
            "Voice messages",
            "Stickers",
            "Polls",
            "Locations",
            "Files",
        ] {
            assert!(html.contains(&format!(">{label}<")), "{label}: {html}");
        }
        assert!(
            html.contains("<p class=\"take\">Oct 2026 was your busiest month"),
            "{html}"
        );
        assert!(html.contains("1,024 characters"), "{html}");
    }

    #[test]
    fn detail_1_what_hides_empty_type_tabs() {
        let stats = minimal(
            "year",
            "2026",
            json!({
                "summary": { "messages_sent": 8, "active_rooms": 1 },
                "rooms": { "total": 1,
                    "top": [{ "name": "A", "messages": 8, "permalink": "https://matrix.to/#/!a:x" }],
                    "top_by_type": { "dm": [{ "name": "A", "messages": 8, "permalink": "https://matrix.to/#/!a:x" }] } }
            }),
        );
        let html = html_of(&stats, "1-what");
        assert!(html.contains(">DMs</label>"), "{html}");
        assert!(!html.contains(">Private</label>") && !html.contains(">Public</label>"));
    }

    #[test]
    fn detail_2_when_year() {
        let stats = example("example-stats.json");
        let html = html_of(&stats, "2-when");
        let by_date = stats.activity.as_ref().unwrap().by_date.as_ref().unwrap();
        let days = periods(&html)
            .iter()
            .filter(|p| p.starts_with("2026-"))
            .count();
        assert_eq!(days, by_date.len(), "{html}");
        assert!(
            html.contains("<title>21 Oct: 45 messages</title>"),
            "{html}"
        );
        assert!(html.contains("15 days, 5 Oct to 19 Oct"), "{html}");
        assert!(html.contains("9 days, 10 Aug to 18 Aug"), "{html}");
        assert!(
            html.contains("Weekends carry 18% of your messages"),
            "{html}"
        );
        assert!(!html.contains("Weekend messages"), "{html}");
        assert!(html.contains("<dd>4%</dd>"), "{html}");
        assert!(html.contains("Wed 21 Oct, 45 messages"), "{html}");
        // Detail 1 charts the months.
        assert!(!html.contains("Busiest month"), "{html}");
        assert!(html.contains("Busiest week"), "{html}");
    }

    #[test]
    fn detail_2_when_life_and_day() {
        let life = html_of(&example("example-stats-life.json"), "2-when");
        assert!(periods(&life).contains(&"2023"), "{life}");
        assert!(
            life.contains("<title>2023: 5,200 messages</title>"),
            "{life}"
        );
        let day = html_of(&example("example-stats-2026-03-15.json"), "2-when");
        assert!(day.contains("<title>20:00: 10 messages</title>"), "{day}");
        assert!(!day.contains("Weekend"), "{day}");
    }

    #[test]
    fn detail_3_who_shows_rule_values() {
        let html = html_of(&example("example-stats.json"), "3-who");
        assert!(html.contains("<h3>The Evening Replier</h3>"), "{html}");
        assert_eq!(html.matches("class=\"hit\"").count(), 2, "{html}");
        assert!(
            html.contains("<tr class=\"hit\"><th>Evening</th>"),
            "{html}"
        );
        assert!(
            html.contains("<tr class=\"hit\"><th>Replier</th>"),
            "{html}"
        );
        for rule in [
            "Night",
            "Early",
            "Weekend",
            "Evening",
            "Daytime",
            "Thread Weaver",
            "Replier",
            "Reactor",
            "Caller",
            "Quiet Reader",
            "Editor",
            "Talker",
        ] {
            assert!(html.contains(&format!("<th>{rule}</th>")), "{rule}: {html}");
        }
        for text in [
            // Measured values.
            "4% of messages between 00:00 and 06:00",
            "5% of messages between 05:00 and 09:00",
            "18% of messages on weekends",
            "busiest hour 21:00",
            "140 of 4,832 messages in threads (3%)",
            "812 of 4,832 messages are replies (17%)",
            "430 reactions given for 4,832 messages",
            "6 h 20 min on calls",
            "21 rooms read silently or never opened, 12 where you talked",
            "386 edits for 4,832 messages (8%)",
            // Thresholds.
            "<td>20% or more</td>",
            "<td>25% or more</td>",
            "<td>40% or more</td>",
            "<td>busiest hour 18:00 to 23:00</td>",
            "<td>30% or more</td>",
            "<td>15% or more</td>",
            "<td>10 h or more</td>",
            "<td>24 or more</td>",
            "<td>10% or more</td>",
        ] {
            assert!(html.contains(text), "{text}: {html}");
        }
    }

    #[test]
    fn detail_4_how_year() {
        let html = html_of(&example("example-stats.json"), "4-how");
        for series in ["DMs", "Private rooms", "Public rooms"] {
            assert!(
                html.contains(&format!("</svg>{series}</span>")),
                "{series}: {html}"
            );
        }
        assert!(
            html.contains("<title>Oct 2026: 172 DMs, 244 Private rooms, 96 Public rooms</title>"),
            "{html}"
        );
        assert!(
            html.contains("<p class=\"take\">DMs peaked in October (172).</p>"),
            "{html}"
        );
        let months = periods(&html);
        // Room types and encrypted share, 12 months each.
        assert_eq!(
            months.iter().filter(|p| p.starts_with("2026-")).count(),
            24,
            "{html}"
        );
        // 218 encrypted of 320 messages in January.
        assert!(
            html.contains("<title>Jan 2026: 68% encrypted</title>"),
            "{html}"
        );
        assert!(html.contains("<dt>Private rooms</dt><dd>1</dd>"), "{html}");
        assert!(html.contains("<dt>Public rooms</dt><dd>1</dd>"), "{html}");
        assert!(!html.contains("<dt>DMs</dt>"), "{html}");
        for odd in ["6 rooms never opened", "15 rooms read silently", "17 UTDs"] {
            assert!(html.contains(&format!("<dt>{odd}</dt>")), "{odd}: {html}");
        }
    }

    #[test]
    fn detail_4_encrypted_share_scales_to_100() {
        let stats = minimal(
            "year",
            "2026",
            json!({
                "activity": { "by_month": { "01": 100, "02": 100 } },
                "fun": { "encrypted_by_period": { "2026-01": 50, "2026-02": 50 } }
            }),
        );
        let html = html_of(&stats, "4-how");
        assert!(
            html.contains("<title>Jan 2026: 50% encrypted</title>"),
            "{html}"
        );
        // 50% sits halfway up the 88-high plot (y 100 to 12), not at its top.
        assert_eq!(html.matches("cy=\"56.0\"").count(), 2, "{html}");
        assert!(!html.contains("cy=\"12.0\""), "{html}");
        assert!(html.contains(">50%</text>"), "{html}");
    }

    #[test]
    fn detail_4_how_past_window_rooms_are_silent() {
        let stats = minimal("year", "2026", json!({ "fun": { "lurking_rooms": 3 } }));
        let html = html_of(&stats, "4-how");
        assert!(html.contains("<dt>3 silent rooms</dt>"), "{html}");
        assert!(!html.contains("UTD"), "{html}");
    }

    #[test]
    fn detail_5_with_whom_year() {
        let html = html_of(&example("example-stats.json"), "5-with-whom");
        for (emoji, n) in [
            ("😂", "180"),
            ("👍", "140"),
            ("❤️", "120"),
            ("🙌", "110"),
            ("🤔", "95"),
        ] {
            assert!(
                html.contains(&format!(
                    "<span class=\"label\">{emoji}</span><span class=\"n\">{n}</span>"
                )),
                "{emoji}: {html}"
            );
        }
        assert!(
            html.contains("<p class=\"take\">👍 took over from 😂 in July.</p>"),
            "{html}"
        );
        assert!(
            // Series ordered by total given: 👍 150, 😂 120, ❤️ 90.
            html.contains("<title>Jul 2026: 14 👍, 8 😂, 7 ❤️</title>"),
            "{html}"
        );
        assert!(
            html.contains("<dt>Reactions given</dt><dd>430</dd>"),
            "{html}"
        );
        assert!(
            html.contains("<dt>Favorite reaction</dt><dd>👍</dd>"),
            "{html}"
        );
        for (i, room) in [(1, "abc"), (2, "abc"), (3, "def"), (4, "ghi"), (5, "ghi")] {
            assert!(
                html.contains(&format!(
                    "<a href=\"https://matrix.to/#/!{room}:example.org/$event{i}\" target=\"_blank\" rel=\"noopener noreferrer\">Message {i}</a>"
                )),
                "{i}: {html}"
            );
        }
        assert!(
            html.contains("<a href=\"https://matrix.to/#/!jkl012:example.org/$thread2\" target=\"_blank\" rel=\"noopener noreferrer\">42 replies</a>"),
            "{html}"
        );
        assert!(
            html.contains("<p class=\"take\">Project X holds 43% of your thread messages.</p>"),
            "{html}"
        );
        assert!(html.contains("96 on 12 threads you started"), "{html}");
        assert!(!html.contains("<h3>Calls</h3>"), "{html}");
    }

    #[test]
    fn detail_6_calls_year() {
        let html = html_of(&example("example-stats.json"), "6-calls");
        for text in [
            "<dd>9 calls, 4 h 20 min (5 DM, 4 group)</dd>",
            "<dd>4 calls, 2 h</dd>",
            "<title>Mar 2026: 2 calls</title>",
            // October and December both have 1 h: the earlier wins.
            "<p class=\"take\">October had the most time on calls (1 h).</p>",
            "<h3>Length</h3>",
            "<p class=\"take\">Your calls lasted 29 min on average.</p>",
            "<dt>Average</dt><dd>29 min</dd>",
            "<dt>Longest</dt><dd>45 min</dd>",
            "<dt>Total</dt><dd>6 h 20 min</dd>",
        ] {
            assert!(html.contains(text), "{text}: {html}");
        }
        assert_eq!(html.matches("<dt>Average").count(), 1, "{html}");
        assert_eq!(html.matches("<dt>Longest").count(), 1, "{html}");
    }

    #[test]
    fn detail_6_calls_jitsi_only_and_short_window() {
        let jitsi = minimal(
            "year",
            "2026",
            json!({ "calls": { "total": 3, "minutes": 0, "jitsi_started": 3,
                "by_period": { "2026-04": { "count": 1, "minutes": 0 }, "2026-05": { "count": 2, "minutes": 0 } } } }),
        );
        let html = html_of(&jitsi, "6-calls");
        assert!(
            html.contains("<p class=\"take\">May had the most calls (2).</p>"),
            "{html}"
        );
        assert!(!html.contains("Length"), "{html}");

        // No by_period in a month window: no take, no month claimed.
        let html = html_of(&example("example-stats-2026-03.json"), "6-calls");
        assert!(!html.contains("had the most"), "{html}");
        assert!(
            html.contains("<p class=\"take\">Your calls lasted 23 min on average.</p>"),
            "{html}"
        );

        // Life: no per-kind split, so no average.
        let html = html_of(&example("example-stats-life.json"), "6-calls");
        assert!(
            html.contains("<p class=\"take\">2024 had the most time on calls (3 h 50 min).</p>"),
            "{html}"
        );
        assert!(
            html.contains("<dt>Longest</dt><dd>1 h 30 min</dd>"),
            "{html}"
        );
        assert!(!html.contains("Average"), "{html}");
    }

    #[test]
    fn detail_5_one_emoji_led_every_month() {
        let stats = minimal(
            "year",
            "2026",
            json!({ "reactions": { "given_top_by_period": {
                "😂": { "2026-01": 3, "2026-05": 1 },
                "👍": { "2026-05": 1 }
            } } }),
        );
        let html = html_of(&stats, "5-with-whom");
        assert!(
            html.contains("<p class=\"take\">😂 led every month.</p>"),
            "{html}"
        );
    }

    #[test]
    fn detail_life_window_labels_years() {
        let stats = example("example-stats-life.json");
        for slug in ["4-how", "5-with-whom", "6-calls", "7-spaces"] {
            let html = html_of(&stats, slug);
            assert!(html.contains("<title>2024: "), "{slug}: {html}");
            let titles: Vec<_> = html
                .split("<title>")
                .skip(1)
                .filter_map(|t| t.split("</title>").next())
                .collect();
            assert!(!titles.is_empty(), "{slug}");
            for title in titles {
                assert!(!MONTHS.iter().any(|m| title.contains(m)), "{slug}: {title}");
            }
        }
        let how = html_of(&stats, "4-how");
        assert!(how.contains("<title>2020: 74% encrypted</title>"), "{how}");
        assert!(how.contains("DMs peaked in 2023 (1,977)."), "{how}");
        let with_whom = html_of(&stats, "5-with-whom");
        assert!(
            with_whom.contains("❤️ took over from 😂 in 2024."),
            "{with_whom}"
        );
    }

    #[test]
    fn detail_where_year() {
        let html = html_of(&example("example-stats.json"), "8-where");
        for text in [
            "<p class=\"take\">41% of the people in your rooms are on matrix.org.</p>",
            "<span class=\"label\">example.org (yours)</span><span class=\"n\">537 people</span>",
            "<span class=\"label\">matrix.org</span><span class=\"n\">1,688 messages</span>",
            "<p class=\"take\">Since January: 12 more servers, 307 more people.</p>",
            "<title>Mar 2026: 1,162 people (+57)</title>",
            "<title>Mar 2026: 48 servers (+2)</title>",
            "<p class=\"take\">312 of the 1,412 people in your rooms wrote this year.</p>",
            "<title>Mar 2026: 120 people so far</title>",
            "<p class=\"take\">Your messages reached 1,240 people on 51 servers, 61% outside example.org.</p>",
            "<title>Mar 2026: 39 servers so far</title>",
            "<dt>On example.org</dt><dd>486</dd>",
            "<dt>Elsewhere</dt><dd>754</dd>",
            "<p class=\"none\">Counted over the rooms you are in today. 3 rooms count",
        ] {
            assert!(html.contains(text), "{text}: {html}");
        }
        assert_eq!(html.matches("(yours)").count(), 2, "{html}");
        // By messages received, matrix.org then example.org then mozilla.org.
        let msgs = html.split("By messages received").nth(1).unwrap();
        assert!(msgs.find("1,688 messages") < msgs.find("1,504 messages"));
        // People and servers: two charts over the 12 months.
        let ps = html
            .split_once("name=\"d6-ps\"")
            .and_then(|(_, s)| s.split("</section>").next())
            .unwrap();
        let mut keys = periods(ps);
        assert_eq!(keys.len(), 24, "{ps}");
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), 12, "{ps}");
        for name in ["d6-srv", "d6-ps", "d6-reach"] {
            assert!(html.contains(&format!("name=\"{name}\"")), "{name}");
        }
    }

    #[test]
    fn detail_where_life() {
        let html = html_of(&example("example-stats-life.json"), "8-where");
        assert!(
            html.contains("<p class=\"take\">640 of the 2,860 people in your rooms wrote.</p>"),
            "{html}"
        );
        assert!(
            html.contains("<title>2024: 2,390 people (+1,980)</title>"),
            "{html}"
        );
        // No start in a life window: no take on the change.
        assert!(!html.contains("Since "), "{html}");
        assert!(
            html.contains("9 rooms count with today&#39;s members at both ends.</p>"),
            "{html}"
        );
    }

    #[test]
    fn detail_where_short_window_has_no_charts() {
        let html = html_of(&example("example-stats-2026-03.json"), "8-where");
        assert!(periods(&html).is_empty(), "{html}");
        assert!(html.contains("<h3>Start and end</h3>"), "{html}");
        for row in [
            "<dt>People at the start</dt><dd>1,162</dd>",
            "<dt>People at the end</dt><dd>1,170</dd>",
            "<dt>Servers at the start</dt><dd>47</dd>",
            "<dt>Servers at the end</dt><dd>48</dd>",
        ] {
            assert!(html.contains(row), "{row}: {html}");
        }
        assert!(
            html.contains("41 of the 1,170 people in your rooms wrote this month."),
            "{html}"
        );
    }

    #[test]
    fn detail_where_escapes_server_names() {
        let stats = minimal(
            "year",
            "2026",
            json!({ "federation": {
                "people": { "start": 1, "end": 2 },
                "servers": { "start": 1, "end": 1 },
                "own_server_people": 0,
                "top_servers": [{ "server": "<b>x", "people": 1, "messages_received": 1 }],
                "people_by_period": { "2026-12": 2 }
            } }),
        );
        let html = html_of(&stats, "8-where");
        assert!(html.contains("&lt;b&gt;x"), "{html}");
        assert!(!html.contains("<b>"), "{html}");
        assert!(html.contains("1 person</span>"), "{html}");
        assert!(
            html.contains("Since January: the same number of servers, 1 more person."),
            "{html}"
        );
    }

    #[test]
    fn detail_where_more_writers_than_members() {
        let stats = minimal(
            "year",
            "2026",
            json!({ "federation": {
                "people": { "start": 2, "end": 3 },
                "servers": { "start": 1, "end": 1 },
                "own_server_people": 0,
                "top_servers": [{ "server": "x.org", "people": 3, "messages_received": 9 }],
                "people_wrote": 5
            } }),
        );
        let html = html_of(&stats, "8-where");
        assert!(
            html.contains("<p class=\"take\">5 people wrote this year.</p>"),
            "{html}"
        );
        assert!(!html.contains("of the 3"), "{html}");
    }

    #[test]
    fn detail_where_zero_change_and_ones() {
        let stats = minimal(
            "year",
            "2026",
            json!({ "federation": {
                "people": { "start": 2, "end": 1 },
                "servers": { "start": 1, "end": 2 },
                "own_server_people": 0,
                "top_servers": [{ "server": "x.org", "people": 1, "messages_received": 1 }],
                "people_wrote": 1,
                "reach": { "people": 1, "servers": 1, "own_server_people": 0 },
                "people_by_period": { "2026-01": 1 },
                "servers_by_period": { "2026-01": 1 },
                "people_wrote_by_period": { "2026-01": 1 },
                "reach_by_period": { "2026-01": { "people": 1, "servers": 1 } },
                "approximate_rooms": 1
            } }),
        );
        let html = html_of(&stats, "8-where");
        for text in [
            "<p class=\"take\">Since January: 1 more server, 1 fewer person.</p>",
            "<span class=\"n\">1 person</span>",
            "<span class=\"n\">1 message</span>",
            "<title>Jan 2026: 1 person (-1)</title>",
            "<title>Jan 2026: 1 server (+0)</title>",
            "<title>Jan 2026: 1 person so far</title>",
            "<title>Jan 2026: 1 server so far</title>",
            "1 of the 1 person in your rooms wrote this year.",
            "Your messages reached 1 person on 1 server, 100% outside example.org.",
            "1 room counts with today&#39;s members at both ends.",
        ] {
            assert!(html.contains(text), "{text}: {html}");
        }
        for bad in [
            "1 people",
            "1 servers",
            "1 rooms",
            "1 messages",
            "0 more",
            "0 fewer",
        ] {
            assert!(!html.contains(&format!(">{bad}")), "{bad}: {html}");
            assert!(!html.contains(&format!(" {bad}")), "{bad}: {html}");
        }

        let same = minimal(
            "year",
            "2026",
            json!({ "federation": {
                "people": { "start": 5, "end": 5 },
                "servers": { "start": 2, "end": 2 },
                "own_server_people": 0,
                "top_servers": [],
                "people_by_period": { "2026-01": 5 }
            } }),
        );
        let html = html_of(&same, "8-where");
        assert!(
            html.contains("Since January: the same number of servers, the same number of people."),
            "{html}"
        );
    }

    #[test]
    fn detail_how_versions() {
        let html = html_of(&example("example-stats.json"), "4-how");
        for text in [
            "<p class=\"take\">Most of your rooms run version 10.</p>",
            "<span class=\"label\">Version 10</span><span class=\"n\">14 rooms</span>",
        ] {
            assert!(html.contains(text), "{text}: {html}");
        }
        assert!(!html.contains("Open Source Club"), "{html}");
        // Count desc, then version: 1 before 6 at 2 rooms each.
        let order: Vec<_> = [
            "Version 10<",
            "Version 11<",
            "Version 9<",
            "Version 1<",
            "Version 6<",
        ]
        .iter()
        .map(|v| html.find(v).unwrap())
        .collect();
        assert!(order.windows(2).all(|w| w[0] < w[1]), "{html}");
    }

    #[test]
    fn detail_spaces_year() {
        let html = html_of(&example("example-stats.json"), "7-spaces");
        for text in [
            "<p class=\"take\">You are in 7 spaces; Open Source Club holds most of your messages.</p>",
            "<span class=\"label\">Open Source Club <small>(5 rooms)</small></span><span class=\"n\">1,204 messages</span>",
            "<span class=\"label\">↳ Dev <small>(3 rooms)</small></span><span class=\"n\">980 messages</span>",
            "<span class=\"label\">Book club <small>(no rooms you're in)</small></span><span class=\"n\">0 messages</span>",
            "<p class=\"take\">9 of your 27 rooms are in a space.</p>",
            "<dt>In a space</dt><dd>9</dd>",
            "<dt>On their own</dt><dd>18</dd>",
            "<dt>In several spaces</dt><dd>1</dd>",
            "<dt>Your messages in a space</dt><dd>41%</dd>",
            "<p class=\"take\">You joined 2 spaces this year.</p>",
            "<title>Feb 2026: 6 spaces (+1)</title>",
            "<dt>Feb 2026</dt><dd>FOSDEM</dd>",
            "<dt>Sep 2026</dt><dd>Book club</dd>",
            "<p class=\"none\">Rooms include DMs. A room listed by several spaces counts once. Sub-spaces count as spaces. Spaces and rooms you have left are not counted.</p>",
        ] {
            assert!(html.contains(text), "{text}: {html}");
        }
        // Sub-spaces right under their space.
        let (osc, dev, family) = (
            html.find(">Open Source Club ").unwrap(),
            html.find(">↳ Dev ").unwrap(),
            html.find(">Family ").unwrap(),
        );
        assert!(osc < dev && dev < family, "{html}");
        assert!(html_of(&minimal("year", "2026", json!({})), "7-spaces").contains("class=\"none\""));
    }

    #[test]
    fn detail_spaces_escapes_names() {
        let quiet = minimal(
            "year",
            "2026",
            json!({ "spaces": { "total": 2, "rooms": 1, "rooms_in_space": 1,
                "joined_months": [{ "month": "2026-03", "name": "<b>J" }],
                "top": [{ "name": "<i>S", "rooms": 1, "messages": 0,
                    "subs": [{ "name": "<u>C", "rooms": 0, "messages": 0 }] }] } }),
        );
        let html = html_of(&quiet, "7-spaces");
        assert!(
            html.contains("<p class=\"take\">You are in 2 spaces.</p>"),
            "{html}"
        );
        for text in ["&lt;i&gt;S", "↳ &lt;u&gt;C", "<dd>&lt;b&gt;J</dd>"] {
            assert!(html.contains(text), "{text}: {html}");
        }
        for tag in ["<i>", "<u>", "<b>"] {
            assert!(!html.contains(tag), "{tag}: {html}");
        }
    }

    #[test]
    fn detail_what_removed() {
        let html = html_of(&example("example-stats.json"), "1-what");
        for text in [
            "<h3>Removed</h3>",
            "<p class=\"take\">You removed 23 messages.</p>",
            "<dt>Your own</dt><dd>19</dd>",
            "<dt>Others&#39; (as moderator)</dt><dd>4</dd>",
        ] {
            assert!(html.contains(text), "{text}: {html}");
        }
        let none = minimal(
            "year",
            "2026",
            json!({ "fun": { "messages_removed": { "own": 0, "others": 0 } } }),
        );
        assert!(!html_of(&none, "1-what").contains("Removed"));
    }

    #[test]
    fn detail_no_remote_or_inline_style() {
        for file in std::fs::read_dir("examples/stats").unwrap() {
            let path = file.unwrap().path();
            if path.extension().is_none_or(|e| e != "json") {
                continue;
            }
            let stats = Stats::load_from_file(&path).unwrap();
            for d in render(&stats).unwrap() {
                let html = &d.html;
                let at = format!("{} {}", path.display(), d.slug);
                assert!(!html.contains("http://"), "{at}");
                assert_eq!(
                    html.matches("https://").count(),
                    html.matches("https://matrix.to/#/").count(),
                    "{at}"
                );
                for bad in ["style=", "<script", " · ", "src="] {
                    assert!(!html.contains(bad), "{at}: {bad}");
                }
            }
        }
    }

    /// The `y` of the `<text>` holding exactly `label`.
    fn text_y(svg: &str, label: &str) -> f64 {
        let end = svg
            .find(&format!(">{label}</text>"))
            .unwrap_or_else(|| panic!("no label {label}: {svg}"));
        let open = svg[..end].rfind("<text").unwrap();
        let y = svg[open..end].split("y=\"").nth(1).unwrap();
        y.split('"').next().unwrap().parse().unwrap()
    }

    /// The `y1` of the first `<line>` whose attributes contain `marker`.
    fn line_y(svg: &str, marker: &str) -> f64 {
        let line = svg
            .split("<line")
            .skip(1)
            .find(|l| l.split('>').next().unwrap().contains(marker))
            .unwrap_or_else(|| panic!("no line {marker}: {svg}"));
        let y = line.split("y1=\"").nth(1).unwrap();
        y.split('"').next().unwrap().parse().unwrap()
    }

    #[test]
    fn charts_have_max_line() {
        let stats = example("example-stats.json");
        let mut charts = 0;
        for d in render(&stats).unwrap() {
            for chart in d.html.split("<svg class=\"chart\"").skip(1) {
                let chart = chart.split("</svg>").next().unwrap();
                charts += 1;
                assert_eq!(
                    chart.matches("stroke-dasharray=\"2 3\"").count(),
                    1,
                    "{}: {chart}",
                    d.slug
                );
            }
        }
        assert!(charts > 10, "{charts}");
        // A chart of zeros has no max line.
        let zeros = vec![("2026-01".to_string(), 0), ("2026-02".to_string(), 0)];
        assert!(!bars(&zeros, "message", ScopeKind::Year).contains("stroke-dasharray"));
    }

    #[test]
    fn since_bars_baseline() {
        let stats = example("example-stats.json");
        let fed = stats.federation.as_ref().unwrap();
        let periods = timeline(&stats, fed.people_by_period.as_ref().unwrap().keys()).unwrap();
        let points = points_of(&periods, fed.people_by_period.as_ref());
        let svg = since_bars(&points, 1105, people, ScopeKind::Year);
        let base = line_y(&svg, "stroke-opacity=\".35\"");
        let max = line_y(&svg, "stroke-dasharray");
        assert!(max < base, "{svg}");
        // Each label 3 above its line, or below the baseline (9) when the last bar rises.
        assert_eq!(text_y(&svg, "1,412"), max - 3.0, "{svg}");
        let start = text_y(&svg, "1,105");
        assert!(start == base - 3.0 || start == base + 9.0, "{svg}");
        assert!(
            svg.contains("<title>Apr 2026: 1,158 people (+53)</title>"),
            "{svg}"
        );
        // The where detail draws people and servers from their start.
        let html = html_of(&stats, "8-where");
        assert!(html.contains("Apr 2026: 1,158 people (+53)"), "{html}");
        assert!(html.contains("Dec 2026: 58 servers (+12)"), "{html}");
        // Spaces you're in, from total - joined.
        let html = html_of(&stats, "7-spaces");
        assert!(html.contains("Sep 2026: 7 spaces (+2)"), "{html}");
    }

    #[test]
    fn since_bars_drop() {
        let points = vec![
            ("2026-01".to_string(), 50),
            ("2026-02".to_string(), 40),
            ("2026-03".to_string(), 60),
        ];
        let svg = since_bars(&points, 50, people, ScopeKind::Year);
        let base = line_y(&svg, "stroke-opacity=\".35\"");
        // The Feb bar hangs below the baseline.
        let feb = svg.split("data-period=\"2026-02\"").nth(1).unwrap();
        let bar = feb.split("<rect").nth(2).unwrap();
        let y: f64 = bar
            .split("y=\"")
            .nth(1)
            .unwrap()
            .split('"')
            .next()
            .unwrap()
            .parse()
            .unwrap();
        let height: f64 = bar
            .split("height=\"")
            .nth(1)
            .unwrap()
            .split('"')
            .next()
            .unwrap()
            .parse()
            .unwrap();
        assert_eq!(y, base, "{svg}");
        assert!(height > 0.0, "{svg}");
        assert!(
            feb.contains("<title>Feb 2026: 40 people (-10)</title>"),
            "{svg}"
        );
        // The lowest value is labelled under the bars.
        assert!(text_y(&svg, "40") > y + height, "{svg}");
        assert!(
            svg.contains(">50</text>") && svg.contains(">60</text>"),
            "{svg}"
        );
    }
}
