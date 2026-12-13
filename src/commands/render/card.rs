use super::html::{busiest_hour, esc, MONTHS, WEEKDAYS};
use super::md::{
    average_call_minutes, duration, finer, format_number, people, percent, scope_label, servers,
};
use super::persona::{persona, Persona};
use crate::stats::*;
use anyhow::Result;
use chrono::{Datelike, NaiveDate};
use serde::Serialize;
use std::collections::HashMap;
use std::f64::consts::PI;

const FONT: &str = "system-ui,-apple-system,'Segoe UI',Roboto,'Helvetica Neue',sans-serif";
const MONO: &str = "ui-monospace,'SF Mono',Menlo,Consolas,monospace";
const LEFT: f64 = 72.0;
const WIDTH: f64 = 936.0;
const GAP: f64 = 24.0;

/// One card of the deck: a self-contained 1080×1920 SVG (story format).
#[derive(Serialize)]
pub struct Card {
    pub slug: &'static str,
    pub svg: String,
    /// Text alternative: the headline and the numbers drawn, for `<img alt>`.
    pub alt: String,
}

/// A dark base lit by two glows from opposite corners: (colour, x, y).
struct Theme {
    base: &'static str,
    glows: [(&'static str, u32, u32); 2],
}

const PURPLE: Theme = Theme {
    base: "#2a0b45",
    glows: [("#7b2ff7", 0, 0), ("#ff9a3c", 1080, 1920)],
};
const TEAL: Theme = Theme {
    base: "#062a2a",
    glows: [("#0a7d61", 0, 0), ("#35c7ff", 1080, 1920)],
};
const PINK: Theme = Theme {
    base: "#2b0a2a",
    glows: [("#f0388b", 1080, 0), ("#7b2ff7", 0, 1920)],
};
const BLUE: Theme = Theme {
    base: "#0a1434",
    glows: [("#2563eb", 0, 0), ("#0a7d61", 1080, 1920)],
};
const AMBER: Theme = Theme {
    base: "#3a1208",
    glows: [("#ff9a3c", 1080, 0), ("#f0388b", 0, 1920)],
};
const GREEN: Theme = Theme {
    base: "#06222b",
    glows: [("#0891b2", 1080, 0), ("#16a34a", 0, 1920)],
};
const LIME: Theme = Theme {
    base: "#141a05",
    glows: [("#84cc16", 1080, 0), ("#ca8a04", 0, 1920)],
};
const VIOLET: Theme = Theme {
    base: "#1c0b33",
    glows: [("#7c3aed", 1080, 0), ("#db2777", 0, 1920)],
};
const INK: Theme = Theme {
    base: "#14111a",
    glows: [("#2e2938", 0, 0), ("#14111a", 1080, 1920)],
};

/// (value, label, value font size) of a tile.
type Tile = (String, String, f64);

/// "4,832 messages" for each tile: the numbers a card draws, as text.
fn tile_facts(tiles: &[Tile]) -> Vec<String> {
    tiles.iter().map(|(v, l, _)| format!("{v} {l}")).collect()
}

/// Render the share deck: up to 10 self-contained 1080×1920 SVGs, in pillar order: messaging
/// `1-what`, `2-when`, `3-who`, `4-how`, `5-with-whom`; calls `6-calls`; community `7-spaces`,
/// `8-where`; summary `9-poster`, `9-terminal` (card 9 in two styles).
/// Cards that would be empty are left out, and so are tiles whose field is absent or zero.
///
/// Counts only, so every card is safe to post publicly: no room names, no DM partners, no server
/// names, no user ID, no display name, no links. `full` is ignored: cards show the same counts in both modes.
pub fn render(stats: &Stats, _full: bool) -> Result<Vec<Card>> {
    let persona = persona(stats);
    let cards = [
        Some(what(stats)),
        when(stats),
        persona.as_ref().map(|p| who(stats, p)),
        how(stats),
        with_whom(stats),
        calls_card(stats),
        spaces_card(stats),
        where_card(stats),
        Some(poster(stats, persona.as_ref())),
        Some(terminal(stats, persona.as_ref())),
    ];
    Ok(cards.into_iter().flatten().collect())
}

fn period(scope: &Scope) -> &'static str {
    match scope.kind {
        ScopeKind::Year => "year",
        ScopeKind::Month => "month",
        ScopeKind::Week => "week",
        ScopeKind::Day => "day",
        ScopeKind::Life => "life",
    }
}

/// "MATRIX 2026", "MATRIX MONTH 2026-03", "MATRIX LIFE-TO-DATE".
fn kicker(scope: &Scope) -> String {
    let label = match (&scope.label, scope.kind) {
        (None, ScopeKind::Year) => scope.key.clone(),
        _ => scope_label(scope),
    };
    format!("MATRIX {}", label.to_uppercase())
}

/// Day counts make no sense in a day report.
fn days_apart(stats: &Stats) -> bool {
    finer(ScopeKind::Day, &stats.scope.kind)
}

fn days(n: i32) -> String {
    format!("{} day{}", format_number(n), if n == 1 { "" } else { "s" })
}

fn positive(n: Option<i32>) -> Option<i32> {
    n.filter(|n| *n > 0)
}

/// ponytail: a reaction key can be any text or an mxc:// image; 8 chars keeps emoji (ZWJ
/// sequences too) and drops most text. Exact emoji detection needs a new crate.
fn emoji(e: Option<&String>) -> Option<String> {
    e.filter(|e| e.chars().count() <= 8).cloned()
}

fn top_reaction(stats: &Stats) -> Option<String> {
    emoji(
        stats
            .reactions
            .as_ref()
            .and_then(|r| r.top_emojis.as_ref()?.first())
            .map(|e| &e.emoji),
    )
}

fn favorite_reaction(stats: &Stats) -> Option<String> {
    emoji(
        stats
            .fun
            .as_ref()
            .and_then(|f| f.favorite_reaction.as_ref()),
    )
}

fn my_hour(stats: &Stats) -> Option<usize> {
    stats
        .activity
        .as_ref()
        .and_then(|a| a.by_hour.as_ref())
        .and_then(busiest_hour)
}

/// "Evening Replier" from "The Evening Replier".
fn short_name(p: &Persona) -> &str {
    p.name.strip_prefix("The ").unwrap_or(&p.name)
}

/// Font size at most `base` that fits `text` in `room` px (bold text, about 0.6 em a char).
fn fit(text: &str, base: f64, room: f64) -> f64 {
    base.min(room / (0.6 * text.chars().count().max(1) as f64))
        .floor()
}

/// Font size of a regular-weight label (about 0.5 em per character) so it fits `room`.
fn fit_label(text: &str, base: f64, room: f64) -> f64 {
    base.min(room / (0.5 * text.chars().count().max(1) as f64))
        .floor()
}

/// Wraps `body` in the card frame: background, kicker, heading (one or two lines), footer.
/// `title` is the SVG's accessible name and starts the text alternative, which then lists `facts`.
fn card(
    stats: &Stats,
    slug: &'static str,
    theme: &Theme,
    title: &str,
    heading: &[String],
    body: &str,
    facts: &[String],
) -> Card {
    let mut svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"1080\" height=\"1920\" viewBox=\"0 0 1080 1920\" \
         role=\"img\" font-family=\"{FONT}\" fill=\"#fff\">\n<title>{}</title>\n<defs>\n",
        esc(&format!("{}: {title}", kicker(&stats.scope)))
    );
    // Ids carry the slug: cards inlined in one page must not share gradients.
    for (i, (color, x, y)) in theme.glows.iter().enumerate() {
        svg.push_str(&format!(
            "<radialGradient id=\"g{slug}-{i}\" gradientUnits=\"userSpaceOnUse\" cx=\"{x}\" cy=\"{y}\" r=\"1150\">\
             <stop offset=\"0\" stop-color=\"{color}\"/><stop offset=\"1\" stop-color=\"{color}\" stop-opacity=\"0\"/></radialGradient>\n"
        ));
    }
    svg.push_str(&format!(
        "</defs>\n<rect width=\"1080\" height=\"1920\" fill=\"{}\"/>\n\
         <rect width=\"1080\" height=\"1920\" fill=\"url(#g{slug}-0)\"/>\n\
         <rect width=\"1080\" height=\"1920\" fill=\"url(#g{slug}-1)\"/>\n",
        theme.base
    ));
    // Escape after upper-casing, or "&amp;" would become "&AMP;".
    svg.push_str(&format!(
        "<text x=\"72\" y=\"150\" font-size=\"36\" font-weight=\"700\" letter-spacing=\"5\" fill-opacity=\".85\">{}</text>\n",
        esc(&kicker(&stats.scope))
    ));
    if !heading.is_empty() {
        let longest = heading.iter().map(|l| l.chars().count()).max().unwrap_or(1);
        // ponytail: 14 chars fit at 108 px; longer lines shrink in proportion.
        let size = (108.0f64).min(1512.0 / longest as f64).floor();
        svg.push_str(&format!(
            "<text font-size=\"{size}\" font-weight=\"800\" letter-spacing=\"-3\">"
        ));
        for (i, line) in heading.iter().enumerate() {
            svg.push_str(&format!(
                "<tspan x=\"72\" y=\"{}\">{}</tspan>",
                290 + i * 110,
                esc(line)
            ));
        }
        svg.push_str("</text>\n");
    }
    svg.push_str(body);
    svg.push_str(
        "<line x1=\"72\" y1=\"1790\" x2=\"1008\" y2=\"1790\" stroke=\"#fff\" stroke-opacity=\".16\" stroke-width=\"2\"/>\n\
         <text x=\"72\" y=\"1850\" font-size=\"30\" fill-opacity=\".75\">made with github.com/manuroe/matrix-year</text>\n</svg>\n",
    );
    let alt = if facts.is_empty() {
        title.to_string()
    } else {
        format!("{title} - {}.", facts.join(", "))
    };
    Card { slug, svg, alt }
}

/// Small caption above a section.
fn caption(out: &mut String, y: f64, text: &str) {
    out.push_str(&format!(
        "<text x=\"72\" y=\"{y:.0}\" font-size=\"40\" fill-opacity=\".85\">{}</text>\n",
        esc(text)
    ));
}

/// Tiles in `cols` columns from `y`, each `h` tall; returns the y below the last row.
fn grid(out: &mut String, y: f64, cols: usize, h: f64, tiles: &[Tile], center: bool) -> f64 {
    let w = (WIDTH - GAP * (cols as f64 - 1.0)) / cols as f64;
    for (i, (value, label, size)) in tiles.iter().enumerate() {
        let x = LEFT + (i % cols) as f64 * (w + GAP);
        let top = y + (i / cols) as f64 * (h + GAP);
        let (tx, anchor, room) = if center {
            (x + w / 2.0, "middle", w - 32.0)
        } else {
            (x + 40.0, "start", w - 80.0)
        };
        let label_size = fit_label(label, if h < 200.0 { 30.0 } else { 34.0 }, room);
        out.push_str(&format!(
            "<rect x=\"{x:.1}\" y=\"{top:.0}\" width=\"{w:.1}\" height=\"{h:.0}\" rx=\"32\" fill-opacity=\".1\"/>\
             <text x=\"{tx:.1}\" y=\"{:.0}\" font-size=\"{:.0}\" font-weight=\"800\" text-anchor=\"{anchor}\">{}</text>\
             <text x=\"{tx:.1}\" y=\"{:.0}\" font-size=\"{label_size:.0}\" fill-opacity=\".8\" text-anchor=\"{anchor}\">{}</text>\n",
            top + h * 0.56,
            fit(value, *size, room),
            esc(value),
            top + h * 0.83,
            esc(label)
        ));
    }
    let rows = tiles.len().div_ceil(cols) as f64;
    y + rows * (h + GAP) - GAP
}

/// Card 1: headline counts and what was sent, by type.
fn what(stats: &Stats) -> Card {
    let fun = stats.fun.as_ref();
    let field = |f: fn(&Fun) -> Option<i32>| positive(fun.and_then(f));
    let apart = days_apart(stats);
    let kpis: Vec<Tile> = [
        Some((format_number(stats.summary.messages_sent), "messages")),
        positive(stats.coverage.days_active)
            .filter(|_| apart)
            .map(|n| (format_number(n), "active days")),
        positive(Some(stats.summary.active_rooms)).map(|n| (format_number(n), "active rooms")),
        field(|f| f.longest_streak_days)
            .filter(|_| apart)
            .map(|n| (days(n), "longest streak")),
    ]
    .into_iter()
    .flatten()
    .map(|(v, l)| (v, l.to_string(), 80.0))
    .collect();
    let mut body = String::new();
    let y = grid(&mut body, 480.0, 2, 220.0, &kpis, false);

    let sent: Vec<Tile> = [
        ("text", field(|f| f.text_sent)),
        ("images", field(|f| f.images_sent)),
        ("voice", field(|f| f.voice_sent)),
        ("files", field(|f| f.files_sent)),
        ("videos", field(|f| f.videos_sent)),
        ("audio", field(|f| f.audio_sent)),
        ("stickers", field(|f| f.stickers_sent)),
        ("polls", field(|f| f.polls_started)),
    ]
    .into_iter()
    .filter_map(|(label, n)| Some((format_number(n?), label.to_string(), 54.0)))
    .collect();
    if !sent.is_empty() {
        caption(&mut body, y + 100.0, "What you sent");
        grid(&mut body, y + 140.0, 4, 170.0, &sent, true);
    }
    let heading = [
        format!("My {},", period(&stats.scope)),
        "wrapped.".to_string(),
    ];
    let facts = tile_facts(&[kpis, sent].concat());
    card(
        stats,
        "1-what",
        &PURPLE,
        &heading.join(" "),
        &heading,
        &body,
        &facts,
    )
}

/// Opacity of a calendar cell.
fn shade(n: i32, max: i32) -> f64 {
    if n > 0 {
        0.18 + 0.82 * f64::from(n) / f64::from(max.max(1))
    } else {
        0.07
    }
}

/// One row per month, one cell per day; returns the height used.
fn calendar(out: &mut String, y: f64, year: i32, by_date: &HashMap<String, i32>) -> f64 {
    let max = by_date.values().copied().max().unwrap_or(0);
    let cell = (WIDTH - 50.0) / 31.0;
    for (m, name) in (1..=12).zip(MONTHS) {
        let top = y + f64::from(m - 1) * cell;
        out.push_str(&format!(
            "<text x=\"72\" y=\"{:.1}\" font-size=\"24\" fill-opacity=\".7\">{}</text>\n",
            top + cell * 0.72,
            &name[..1]
        ));
        for d in (1..=31).filter(|d| NaiveDate::from_ymd_opt(year, m, *d).is_some()) {
            let n = by_date
                .get(&format!("{year}-{m:02}-{d:02}"))
                .copied()
                .unwrap_or(0);
            out.push_str(&format!(
                "<rect x=\"{:.1}\" y=\"{top:.1}\" width=\"{:.1}\" height=\"{:.1}\" rx=\"4\" fill-opacity=\"{:.2}\"/>\n",
                LEFT + 50.0 + f64::from(d - 1) * cell,
                cell - 4.0,
                cell - 4.0,
                shade(n, max)
            ));
        }
    }
    12.0 * cell
}

/// One cell per day of a month; returns the height used.
fn day_row(out: &mut String, y: f64, month: NaiveDate, by_day: &HashMap<String, i32>) -> f64 {
    let max = by_day.values().copied().max().unwrap_or(0);
    let slot = WIDTH / 31.0;
    let last = (28..=31)
        .rev()
        .find(|d| month.with_day(*d).is_some())
        .unwrap_or(28);
    for d in 1..=last {
        let n = by_day.get(&format!("{d:02}")).copied().unwrap_or(0);
        out.push_str(&format!(
            "<rect x=\"{:.1}\" y=\"{y:.0}\" width=\"{:.1}\" height=\"150\" rx=\"6\" fill-opacity=\"{:.2}\"/>\n",
            LEFT + f64::from(d - 1) * slot,
            slot - 6.0,
            shade(n, max)
        ));
    }
    for d in [1, last] {
        out.push_str(&format!(
            "<text x=\"{:.1}\" y=\"{:.0}\" font-size=\"28\" fill-opacity=\".8\" text-anchor=\"middle\">{d}</text>\n",
            LEFT + (f64::from(d) - 0.5) * slot - 3.0,
            y + 196.0
        ));
    }
    200.0
}

/// Column chart in the box (x, y, w, h), labels below; the tallest bars stay opaque.
fn bars(out: &mut String, (x, y, w, h): (f64, f64, f64, f64), items: &[(String, i32)]) {
    let max = items.iter().map(|i| i.1).max().unwrap_or(0);
    let slot = w / items.len().max(1) as f64;
    let width = slot * 0.7;
    let radius = (width / 2.0).min(10.0);
    for (i, (label, n)) in items.iter().enumerate() {
        let height = ((h - 4.0) * f64::from(*n) / f64::from(max.max(1))).max(4.0);
        let left = x + i as f64 * slot;
        out.push_str(&format!(
            "<rect x=\"{:.1}\" y=\"{:.1}\" width=\"{width:.1}\" height=\"{height:.1}\" rx=\"{radius:.1}\" fill-opacity=\"{}\"/>\
             <text x=\"{:.1}\" y=\"{:.0}\" font-size=\"28\" fill-opacity=\".8\" text-anchor=\"middle\">{}</text>\n",
            left + (slot - width) / 2.0,
            y + h - height,
            if *n == max { "1" } else { ".4" },
            left + slot / 2.0,
            y + h + 40.0,
            esc(label)
        ));
    }
}

/// 24-hour radial clock in the square (x, y, size); the busiest hour stays opaque.
fn clock(out: &mut String, x: f64, y: f64, size: f64, by_hour: &HashMap<String, i32>) {
    let (r0, r1, c) = (size * 0.2, size * 0.48, size / 2.0);
    let at = |h: usize| by_hour.get(&format!("{h:02}")).copied().unwrap_or(0);
    let max = (0..24).map(at).max().unwrap_or(0).max(1);
    let peak = busiest_hour(by_hour);
    let point = |h: usize, r: f64| {
        let a = h as f64 / 24.0 * 2.0 * PI - PI / 2.0;
        (x + c + r * a.cos(), y + c + r * a.sin())
    };
    for h in 0..24 {
        let (x1, y1) = point(h, r0);
        let (x2, y2) = point(h, r0 + (r1 - r0) * f64::from(at(h)) / f64::from(max));
        out.push_str(&format!(
            "<line x1=\"{x1:.1}\" y1=\"{y1:.1}\" x2=\"{x2:.1}\" y2=\"{y2:.1}\" stroke=\"#fff\" stroke-width=\"{:.1}\" \
             stroke-linecap=\"round\" stroke-opacity=\"{}\"/>\n",
            size / 34.0,
            if Some(h) == peak { "1" } else { ".45" }
        ));
    }
    for h in [0, 6, 12, 18] {
        let (lx, ly) = point(h, r0 - 26.0);
        out.push_str(&format!(
            "<text x=\"{lx:.1}\" y=\"{:.1}\" font-size=\"26\" fill-opacity=\".7\" text-anchor=\"middle\">{h}</text>\n",
            ly + 9.0
        ));
    }
}

/// "21 Oct", with the year in a life report.
fn short_date(day: &str, scope: &Scope) -> String {
    let format = if scope.kind == ScopeKind::Life {
        "%-d %b %Y"
    } else {
        "%-d %b"
    };
    NaiveDate::parse_from_str(day, "%Y-%m-%d")
        .map(|d| d.format(format).to_string())
        .unwrap_or_else(|_| day.to_string())
}

pub(super) fn nonzero(map: &Option<HashMap<String, i32>>) -> Option<&HashMap<String, i32>> {
    map.as_ref().filter(|m| m.values().any(|n| *n > 0))
}

/// Card 2: when messages went out, with the chart that fits the scope.
fn when(stats: &Stats) -> Option<Card> {
    let activity = stats.activity.as_ref()?;
    let mut body = String::new();
    let mut y = 480.0;
    match stats.scope.kind {
        ScopeKind::Year => {
            if let (Some(by_date), Ok(year)) = (nonzero(&activity.by_date), stats.scope.key.parse())
            {
                y += calendar(&mut body, y, year, by_date) + 70.0;
            }
        }
        ScopeKind::Month => {
            let month = NaiveDate::parse_from_str(&format!("{}-01", stats.scope.key), "%Y-%m-%d");
            if let (Some(by_day), Ok(month)) = (nonzero(&activity.by_day), month) {
                y += day_row(&mut body, y, month, by_day) + 70.0;
            }
        }
        ScopeKind::Life => {
            if let Some(by_year) = nonzero(&activity.by_year) {
                let mut years: Vec<_> = by_year.iter().map(|(k, n)| (k.clone(), *n)).collect();
                years.sort();
                bars(&mut body, (LEFT, y, WIDTH, 260.0), &years);
                y += 380.0;
            }
        }
        ScopeKind::Week | ScopeKind::Day => {}
    }

    let by_hour = nonzero(&activity.by_hour);
    let weekdays = nonzero(&activity.by_weekday)
        .filter(|_| stats.scope.kind != ScopeKind::Day)
        .map(|m| {
            WEEKDAYS
                .iter()
                .map(|d| (d.to_string(), m.get(*d).copied().unwrap_or(0)))
                .collect::<Vec<_>>()
        });
    match (&by_hour, &weekdays) {
        (Some(h), Some(w)) => {
            clock(&mut body, LEFT, y, 400.0, h);
            bars(&mut body, (530.0, y + 70.0, 478.0, 260.0), w);
        }
        (Some(h), None) => clock(&mut body, 310.0, y, 460.0, h),
        (None, Some(w)) => bars(&mut body, (LEFT, y, WIDTH, 300.0), w),
        (None, None) => {}
    }
    if body.is_empty() {
        return None;
    }
    if by_hour.is_some() || weekdays.is_some() {
        y += 480.0;
    }

    let mut facts = Vec::new();
    if days_apart(stats) {
        let fun = stats.fun.as_ref();
        let spans: Vec<_> = [
            positive(fun.and_then(|f| f.longest_streak_days))
                .map(|n| format!("longest streak {}", days(n))),
            positive(fun.and_then(|f| f.longest_break_days))
                .map(|n| format!("longest break {}", days(n))),
        ]
        .into_iter()
        .flatten()
        .collect();
        let busiest = stats
            .summary
            .peaks
            .as_ref()
            .and_then(|p| p.day.as_ref())
            .filter(|d| d.messages > 0)
            .map(|d| {
                format!(
                    "Busiest day: {}, {} messages.",
                    short_date(&d.day, &stats.scope),
                    format_number(d.messages)
                )
            });
        let spans = (!spans.is_empty()).then(|| {
            let line = spans.join(", ");
            format!("{}{}.", line[..1].to_uppercase(), &line[1..])
        });
        for (i, line) in spans.into_iter().chain(busiest).enumerate() {
            body.push_str(&format!(
                "<text x=\"72\" y=\"{:.0}\" font-size=\"36\" fill-opacity=\".9\">{}</text>\n",
                y + 40.0 + i as f64 * 54.0,
                esc(&line)
            ));
            facts.push(line.trim_end_matches('.').to_string());
        }
    }

    let first = if days_apart(stats) && positive(stats.coverage.days_active).is_some() {
        days(stats.coverage.days_active.unwrap_or(0))
    } else {
        format!("{} messages", format_number(stats.summary.messages_sent))
    };
    let heading = match my_hour(stats) {
        Some(h) => vec![format!("{first},"), format!("mostly {h:02}:00.")],
        None => vec![format!("{first}.")],
    };
    Some(card(
        stats,
        "2-when",
        &TEAL,
        &heading.join(" "),
        &heading,
        &body,
        &facts,
    ))
}

/// Card 3: the persona and the facts behind it.
fn who(stats: &Stats, p: &Persona) -> Card {
    // "The Evening" / "Thread Weaver": time on the first line, role on the second.
    let words: Vec<&str> = p.name.splitn(3, ' ').collect();
    let heading = if words.len() == 3 {
        vec![words[..2].join(" "), words[2].to_string()]
    } else {
        vec![p.name.clone()]
    };
    let mut body = String::new();
    caption(&mut body, 520.0, "My Matrix type");
    for (i, reason) in p.reasons.iter().enumerate() {
        let y = 570.0 + i as f64 * 160.0;
        // Regular weight: about 0.5 em a char.
        let size = (40.0f64)
            .min((WIDTH - 80.0) / (0.5 * reason.chars().count().max(1) as f64))
            .floor();
        body.push_str(&format!(
            "<rect x=\"72\" y=\"{y:.0}\" width=\"936\" height=\"136\" rx=\"32\" fill-opacity=\".1\"/>\
             <text x=\"112\" y=\"{:.0}\" font-size=\"{size}\">{}</text>\n",
            y + 82.0,
            esc(reason)
        ));
    }
    // The heading splits the name over two lines; the title keeps it whole.
    card(stats, "3-who", &PINK, &p.name, &heading, &body, &p.reasons)
}

/// Encryption ring in the square (x, y, size).
fn ring(out: &mut String, x: f64, y: f64, size: f64, share: f64) {
    let (cx, cy) = (x + size / 2.0, y + size / 2.0);
    let r = size / 2.0 - 24.0;
    let circumference = 2.0 * PI * r;
    out.push_str(&format!(
        "<circle cx=\"{cx:.1}\" cy=\"{cy:.1}\" r=\"{r:.1}\" fill=\"none\" stroke=\"#fff\" stroke-opacity=\".15\" stroke-width=\"40\"/>\
         <circle cx=\"{cx:.1}\" cy=\"{cy:.1}\" r=\"{r:.1}\" fill=\"none\" stroke=\"#fff\" stroke-width=\"40\" stroke-linecap=\"round\" \
         stroke-dasharray=\"{:.1} {circumference:.1}\" transform=\"rotate(-90 {cx:.1} {cy:.1})\"/>\
         <text x=\"{cx:.1}\" y=\"{:.1}\" font-size=\"76\" font-weight=\"800\" text-anchor=\"middle\">{}</text>\n",
        circumference * share.clamp(0.0, 1.0),
        cy + 27.0,
        percent(share)
    ));
}

/// Card 4: encryption, room kinds and the rooms never spoken in.
fn how(stats: &Stats) -> Option<Card> {
    let fun = stats.fun.as_ref();
    let mut body = String::new();
    let mut y = 480.0;
    let share = fun.and_then(|f| f.encrypted_share).filter(|s| *s > 0.0);
    if let Some(share) = share {
        ring(&mut body, LEFT, y, 300.0, share);
        body.push_str(&format!(
            "<text x=\"420\" y=\"{:.0}\" font-size=\"44\" fill-opacity=\".9\">encrypted end to end</text>\n",
            y + 165.0
        ));
        y += 380.0;
    }

    let mix = stats
        .rooms
        .as_ref()
        .and_then(|r| r.messages_by_room_type.as_ref());
    let parts: Vec<_> = mix
        .map(|m| {
            [
                ("DMs", m.dm, 1.0),
                ("Private", m.private, 0.6),
                ("Public", m.public, 0.3),
            ]
            .into_iter()
            .filter_map(|(label, n, opacity)| Some((label, positive(n)?, opacity)))
            .collect()
        })
        .unwrap_or_default();
    let total: i32 = parts.iter().map(|p| p.1).sum();
    if total > 0 {
        caption(&mut body, y, "Messages by room kind");
        let mut x = LEFT;
        for (i, (label, n, opacity)) in parts.iter().enumerate() {
            let w = WIDTH * f64::from(*n) / f64::from(total);
            // Legend in three fixed columns under the bar: no label depends on its segment width.
            body.push_str(&format!(
                "<rect x=\"{x:.1}\" y=\"{:.0}\" width=\"{:.1}\" height=\"70\" rx=\"16\" fill-opacity=\"{opacity}\"/>\
                 <text x=\"{:.1}\" y=\"{:.0}\" font-size=\"34\">{label} {}</text>\n",
                y + 36.0,
                (w - 6.0).max(1.0),
                LEFT + WIDTH / 3.0 * i as f64,
                y + 152.0,
                percent(f64::from(*n) / f64::from(total))
            ));
            x += w;
        }
        y += 260.0;
    }

    let unopened = positive(fun.and_then(|f| f.unopened_rooms));
    // Past windows have no "never opened": lurking rooms then include them.
    let silent = if fun.is_some_and(|f| f.unopened_rooms.is_some()) {
        "read, silent"
    } else {
        "silent"
    };
    let rooms: Vec<Tile> = [
        (
            positive(stats.created_rooms.as_ref().map(|c| c.total)),
            "created",
        ),
        (positive(fun.and_then(|f| f.lurking_rooms)), silent),
        (unopened, "never opened"),
    ]
    .into_iter()
    .filter_map(|(n, label)| Some((format_number(n?), label.to_string(), 72.0)))
    .collect();
    if !rooms.is_empty() {
        let title = match stats.scope.kind {
            ScopeKind::Life => "Rooms so far".to_string(),
            _ => format!("Rooms this {}", period(&stats.scope)),
        };
        caption(&mut body, y, &title);
        grid(&mut body, y + 36.0, rooms.len(), 200.0, &rooms, false);
    }
    if body.is_empty() {
        return None;
    }
    let heading = match share {
        Some(s) if s >= 0.5 => ["Private,", "mostly."],
        Some(_) => ["Out in", "the open."],
        None => ["How I", "Matrix."],
    };
    let heading = heading.map(String::from);
    let mut facts: Vec<String> = share
        .map(|s| format!("{} encrypted end to end", percent(s)))
        .into_iter()
        .collect();
    facts.extend(
        parts
            .iter()
            .map(|(label, n, _)| format!("{label} {}", percent(f64::from(*n) / f64::from(total)))),
    );
    facts.extend(tile_facts(&rooms));
    Some(card(
        stats,
        "4-how",
        &BLUE,
        &heading.join(" "),
        &heading,
        &body,
        &facts,
    ))
}

/// Card 5: reactions and threads.
fn with_whom(stats: &Stats) -> Option<Card> {
    let threads = stats.threads.as_ref();
    let tiles: Vec<Tile> = [
        top_reaction(stats).map(|e| (e, "on your messages", 110.0)),
        favorite_reaction(stats).map(|e| (e, "your go-to", 110.0)),
        positive(threads.and_then(|t| t.started))
            .map(|n| (format_number(n), "threads started", 80.0)),
        positive(threads.and_then(|t| t.replies_received))
            .map(|n| (format_number(n), "thread replies", 80.0)),
    ]
    .into_iter()
    .flatten()
    .map(|(v, l, size)| (v, l.to_string(), size))
    .collect();
    if tiles.is_empty() {
        return None;
    }
    let mut body = String::new();
    grid(&mut body, 480.0, 2, 240.0, &tiles, false);
    let mut facts = tile_facts(&tiles);
    facts.extend(reaction_podium(&mut body, stats));

    let lines: Vec<_> = [
        count(stats.reactions.as_ref().and_then(|r| r.total), "reaction"),
        count(threads.and_then(|t| t.started), "thread"),
    ]
    .into_iter()
    .flatten()
    .collect();
    let heading = match lines.as_slice() {
        [a, b] => vec![format!("{a},"), format!("{b}.")],
        [a] => vec![format!("{a}.")],
        _ => vec!["With".to_string(), "others.".to_string()],
    };
    Some(card(
        stats,
        "5-with-whom",
        &AMBER,
        &heading.join(" "),
        &heading,
        &body,
        &facts,
    ))
}

/// Card 5's lower half: the top reactions on the account's messages as bars
/// from one baseline, emoji on top, count below. Needs two emojis or more.
/// Returns its alt-text fact.
fn reaction_podium(body: &mut String, stats: &Stats) -> Option<String> {
    let top: Vec<(String, i32)> = stats
        .reactions
        .as_ref()?
        .top_emojis
        .as_ref()?
        .iter()
        .filter_map(|e| Some((emoji(Some(&e.emoji))?, positive(Some(e.count))?)))
        .take(5)
        .collect();
    if top.len() < 2 {
        return None;
    }
    let max = top.iter().map(|e| e.1).max().unwrap_or(1);
    let (base, tallest) = (1700.0, 400.0);
    let w = (WIDTH - GAP * 4.0) / 5.0;
    // Centred when fewer than five.
    let left = LEFT + (WIDTH - (w + GAP) * top.len() as f64 + GAP) / 2.0;
    caption(body, 1090.0, "Reactions on your messages");
    for (i, (e, n)) in top.iter().enumerate() {
        let x = left + i as f64 * (w + GAP);
        let h = (tallest * f64::from(*n) / f64::from(max)).max(24.0);
        body.push_str(&format!(
            "<rect x=\"{x:.1}\" y=\"{:.0}\" width=\"{w:.1}\" height=\"{h:.0}\" rx=\"20\" fill-opacity=\".22\"/>\
             <text x=\"{:.1}\" y=\"{:.0}\" font-size=\"96\" text-anchor=\"middle\">{}</text>\
             <text x=\"{:.1}\" y=\"{:.0}\" font-size=\"40\" font-weight=\"800\" text-anchor=\"middle\">{}</text>\n",
            base - h,
            x + w / 2.0,
            base - h - 28.0,
            esc(e),
            x + w / 2.0,
            base + 56.0,
            format_number(*n)
        ));
    }
    let list: Vec<String> = top
        .iter()
        .map(|(e, n)| format!("{e} {}", format_number(*n)))
        .collect();
    Some(format!("top reactions {}", list.join(", ")))
}

/// "1,120 reactions", "1 thread"; none when zero.
fn count(n: Option<i32>, what: &str) -> Option<String> {
    positive(n).map(|n| {
        format!(
            "{} {what}{}",
            format_number(n),
            if n == 1 { "" } else { "s" }
        )
    })
}

/// Waveform slots of the window, with their labels as (slot, text). Year: ISO weeks (keys of
/// another ISO year go to the nearest end), month: days, week: 7 days, day: 24 hours,
/// life: months from the first key to the last.
fn call_slots(scope: &Scope, buckets: &HashMap<String, i32>) -> (Vec<i32>, Vec<(usize, String)>) {
    let mut slots = Vec::new();
    let mut labels = Vec::new();
    fn add(slots: &mut [i32], i: usize, n: i32) {
        if let Some(slot) = slots.get_mut(i) {
            *slot = slot.saturating_add(n);
        }
    }
    // `len` day slots from `start`.
    let days = |start: Option<NaiveDate>, len: usize| {
        let mut slots = vec![0; len];
        if let Some(start) = start {
            for (key, n) in buckets {
                if let Ok(day) = NaiveDate::parse_from_str(key, "%Y-%m-%d") {
                    if let Ok(i) = usize::try_from((day - start).num_days()) {
                        add(&mut slots, i, *n);
                    }
                }
            }
        }
        slots
    };
    match scope.kind {
        ScopeKind::Year => {
            let Ok(year) = scope.key.parse::<i32>() else {
                return (slots, labels);
            };
            let weeks = NaiveDate::from_ymd_opt(year, 12, 28).map_or(52, |d| d.iso_week().week());
            slots = vec![0; weeks as usize];
            for (key, n) in buckets {
                let Some((y, w)) = key.split_once("-W") else {
                    continue;
                };
                let (Ok(y), Ok(w)) = (y.parse::<i32>(), w.parse::<u32>()) else {
                    continue;
                };
                let i = match y.cmp(&year) {
                    std::cmp::Ordering::Less => 0,
                    std::cmp::Ordering::Equal => w.clamp(1, weeks) - 1,
                    std::cmp::Ordering::Greater => weeks - 1,
                };
                add(&mut slots, i as usize, *n);
            }
            for m in [1, 4, 7, 10] {
                if let Some(first) = NaiveDate::from_ymd_opt(year, m, 1) {
                    let week = first.iso_week();
                    let i = if week.year() == year {
                        week.week() - 1
                    } else {
                        0
                    };
                    labels.push((i as usize, MONTHS[m as usize - 1].to_string()));
                }
            }
        }
        ScopeKind::Month => {
            let start = NaiveDate::parse_from_str(&format!("{}-01", scope.key), "%Y-%m-%d").ok();
            let len = start.map_or(31, |s| {
                (28..=31)
                    .rev()
                    .find(|d| s.with_day(*d).is_some())
                    .unwrap_or(28)
            });
            slots = days(start, len as usize);
            labels = (1..=len)
                .step_by(7)
                .map(|d| (d as usize - 1, d.to_string()))
                .collect();
        }
        ScopeKind::Week => {
            let start = NaiveDate::parse_from_str(&format!("{}-1", scope.key), "%G-W%V-%u").ok();
            slots = days(start, 7);
            labels = [0, 3, 6].map(|i| (i, WEEKDAYS[i].to_string())).into();
        }
        ScopeKind::Day => {
            slots = vec![0; 24];
            for (key, n) in buckets {
                if let Ok(h) = key.parse::<usize>() {
                    add(&mut slots, h, *n);
                }
            }
            labels = [0, 6, 12, 18].map(|h| (h, format!("{h}h"))).into();
        }
        ScopeKind::Life => {
            let month = |key: &String| {
                let (y, m) = key.split_once('-')?;
                let y = y.parse::<i32>().ok().filter(|y| (0..=9999).contains(y))?;
                let m = m.parse::<i32>().ok().filter(|m| (1..=12).contains(m))?;
                Some(y * 12 + m - 1)
            };
            let months: Vec<i32> = buckets.keys().filter_map(month).collect();
            let (Some(first), Some(last)) = (months.iter().min(), months.iter().max()) else {
                return (slots, labels);
            };
            slots = vec![0; (last - first + 1) as usize];
            for (key, n) in buckets {
                if let Some(m) = month(key) {
                    add(&mut slots, (m - first) as usize, *n);
                }
            }
            labels = (*first..=*last)
                .filter(|m| m == first || m % 12 == 0)
                .map(|m| ((m - first) as usize, (m / 12).to_string()))
                .collect();
        }
    }
    (slots, labels)
}

/// Widest waveform bar: few slots (a week) still read as a voice waveform, not pills.
const BAR: f64 = 28.0;

/// Voice waveform: one bar per slot, mirrored around y 770, as long as its minutes; an empty
/// slot is a dim mark, the tallest bars stay opaque. Labels too close to the previous are dropped.
fn waveform(out: &mut String, slots: &[i32], labels: &[(usize, String)]) {
    let (cy, half) = (770.0, 250.0);
    let max = slots.iter().copied().max().unwrap_or(0).max(1);
    let slot = WIDTH / slots.len().max(1) as f64;
    let w = (slot * 0.72).min(BAR);
    out.push_str(&format!(
        "<line x1=\"72\" y1=\"{cy}\" x2=\"1008\" y2=\"{cy}\" stroke=\"#fff\" stroke-opacity=\".25\" stroke-width=\"2\"/>\n"
    ));
    for (i, m) in slots.iter().enumerate() {
        let (h, opacity) = match *m {
            m if m <= 0 => (6.0, ".25"),
            m => (
                (half * f64::from(m) / f64::from(max)).max(14.0),
                if m == max { "1" } else { ".8" },
            ),
        };
        out.push_str(&format!(
            "<rect x=\"{:.1}\" y=\"{:.1}\" width=\"{w:.1}\" height=\"{:.1}\" rx=\"{:.1}\" fill-opacity=\"{opacity}\"/>",
            LEFT + i as f64 * slot + (slot - w) / 2.0,
            cy - h,
            2.0 * h,
            w / 2.0
        ));
    }
    out.push('\n');
    let mut last = f64::NEG_INFINITY;
    for (i, text) in labels {
        let x = LEFT + *i as f64 * slot;
        // ponytail: 70 px fits a 4-digit year at 28 px.
        if x - last >= 70.0 {
            out.push_str(&format!(
                "<text x=\"{x:.1}\" y=\"{:.0}\" font-size=\"28\" fill-opacity=\".6\">{}</text>",
                cy + half + 54.0,
                esc(text)
            ));
            last = x;
        }
    }
    out.push('\n');
}

/// The period (`by_period`) or else the bucket with the most call minutes, ties to the earlier:
/// "October", "2024", "4 Mar", "14h"; with its minutes.
fn busiest_calls(stats: &Stats, calls: &Calls) -> Option<(String, i32)> {
    let periods = calls
        .by_period
        .as_ref()
        .map(|p| p.iter().map(|(k, v)| (k, v.minutes)).collect::<Vec<_>>());
    let buckets = || {
        calls
            .minutes_by_bucket
            .as_ref()
            .map(|b| b.iter().map(|(k, n)| (k, *n)).collect::<Vec<_>>())
    };
    let (key, minutes) = periods
        .or_else(buckets)?
        .into_iter()
        .filter(|(_, n)| *n > 0)
        .min_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)))?;
    let label = match key.len() {
        2 => format!("{key}h"),
        7 => NaiveDate::parse_from_str(&format!("{key}-01"), "%Y-%m-%d")
            .map(|d| d.format("%B").to_string())
            .unwrap_or_else(|_| key.clone()),
        10 => short_date(key, &stats.scope),
        _ => key.clone(),
    };
    Some((label, minutes))
}

/// Card 6: calls, as a voice waveform of minutes over the window.
fn calls_card(stats: &Stats) -> Option<Card> {
    let calls = stats.calls.as_ref()?;
    let total = count(Some(calls.total), "call")?;
    let legacy = calls.legacy.as_ref();
    let ec = calls.element_call.as_ref();
    let average = average_call_minutes(calls);
    let plural = |n: i32, what: &str| format!("{what} call{}", if n == 1 { "" } else { "s" });
    let one_to_one = legacy
        .map_or(0, |c| c.calls)
        .saturating_add(ec.and_then(|c| c.dm).unwrap_or(0));
    let group = ec
        .and_then(|c| c.group)
        .unwrap_or(0)
        .saturating_add(calls.jitsi_started.unwrap_or(0));
    let tiles: Vec<Tile> = [
        average.map(|n| (duration(n), "average call".to_string())),
        positive(calls.longest_minutes).map(|n| (duration(n), "longest call".to_string())),
        positive(Some(one_to_one)).map(|n| (format_number(n), plural(n, "one-to-one"))),
        positive(Some(group)).map(|n| (format_number(n), plural(n, "group"))),
    ]
    .into_iter()
    .flatten()
    .map(|(v, l)| (v, l, 72.0))
    .collect();

    let mut body = String::new();
    if let Some(buckets) = nonzero(&calls.minutes_by_bucket) {
        let (slots, labels) = call_slots(&stats.scope, buckets);
        if slots.iter().any(|n| *n > 0) {
            waveform(&mut body, &slots, &labels);
        }
    }
    grid(&mut body, 1110.0, 2, 200.0, &tiles, false);
    let mut facts = tile_facts(&tiles);
    if let Some((when, minutes)) = busiest_calls(stats, calls) {
        body.push_str(&format!(
            "<text font-size=\"48\" font-weight=\"700\"><tspan x=\"72\" y=\"1630\">Most time on calls:</tspan>\
             <tspan x=\"72\" y=\"1692\">{}, {}.</tspan></text>\n",
            esc(&when),
            duration(minutes)
        ));
        facts.push(format!("Most time on calls: {when}, {}", duration(minutes)));
    }
    let heading = if calls.minutes > 0 {
        vec![
            format!("{total},"),
            format!("{} talking.", duration(calls.minutes)),
        ]
    } else {
        vec![format!("{total}.")]
    };
    Some(card(
        stats,
        "6-calls",
        &LIME,
        &heading.join(" "),
        &heading,
        &body,
        &facts,
    ))
}

/// "+307", "-12", "+0".
pub(super) fn signed(n: i32) -> String {
    if n < 0 {
        format_number(n)
    } else {
        format!("+{}", format_number(n))
    }
}

/// The federation section, when anyone else is in the account's rooms.
fn people_around(stats: &Stats) -> Option<&Federation> {
    stats.federation.as_ref().filter(|f| f.people.end > 0)
}

/// "since January", "since 1 Mar", "this week", "today"; none for life.
fn since_label(scope: &Scope) -> Option<String> {
    match scope.kind {
        ScopeKind::Year => Some("since January".to_string()),
        ScopeKind::Month => scope
            .key
            .get(5..7)
            .and_then(|m| m.parse::<usize>().ok())
            .and_then(|m| MONTHS.get(m.checked_sub(1)?))
            .map(|m| format!("since 1 {m}")),
        ScopeKind::Week => Some("this week".to_string()),
        ScopeKind::Day => Some("today".to_string()),
        ScopeKind::Life => None,
    }
}

/// Card 7: the share of rooms in a space, as boxes of room squares.
fn spaces_card(stats: &Stats) -> Option<Card> {
    let spaces = stats
        .spaces
        .as_ref()
        .filter(|s| s.total > 0 && s.rooms > 0)?;
    let plural = |n: i32, what: &str| format!("{what}{}", if n == 1 { "" } else { "s" });
    let loose = spaces.rooms.saturating_sub(spaces.rooms_in_space).max(0);
    let since = since_label(&stats.scope);
    let tiles: Vec<Tile> = [
        Some((
            format_number(spaces.total),
            format!("{} you're in", plural(spaces.total, "space")),
        )),
        spaces.joined.zip(since).map(|(n, since)| {
            (
                signed(n),
                format!("{} {since}", plural(n.saturating_abs(), "space")),
            )
        }),
        positive(Some(spaces.depth))
            .map(|n| (format_number(n), format!("{} deep", plural(n, "level")))),
        positive(Some(loose)).map(|n| {
            (
                format_number(n),
                format!("{} on their own", plural(n, "room")),
            )
        }),
    ]
    .into_iter()
    .flatten()
    .map(|(v, l)| (v, l, 72.0))
    .collect();

    let mut body = String::new();
    let scale = spaces_map(&mut body, spaces, loose);
    grid(&mut body, 1110.0, 2, 200.0, &tiles, false);
    let mut facts = tile_facts(&tiles);
    facts.extend(scale);
    let sent = stats.summary.messages_sent;
    if let Some(n) = positive(spaces.messages_in_space).filter(|_| sent > 0) {
        let share = percent(f64::from(n) / f64::from(sent));
        body.push_str(&format!(
            "<text font-size=\"48\" font-weight=\"700\"><tspan x=\"72\" y=\"1610\">{share} of your messages</tspan>\
             <tspan x=\"72\" y=\"1672\">were sent in a space.</tspan></text>\n"
        ));
        facts.push(format!("{share} of your messages were sent in a space"));
    }
    let share = f64::from(spaces.rooms_in_space.max(0)) / f64::from(spaces.rooms);
    let heading = [
        format!("{} of your rooms", percent(share)),
        "live in a space.".to_string(),
    ];
    Some(card(
        stats,
        "7-spaces",
        &VIOLET,
        &heading.join(" "),
        &heading,
        &body,
        &facts,
    ))
}

/// Room squares drawn at most, about: past it one square stands for several rooms.
const MAX_TILES: i64 = 220;
/// Levels of boxes drawn; deeper sub-spaces fold into their level-3 ancestor.
const MAX_DEPTH: u8 = 3;

#[derive(Clone, Copy, PartialEq)]
enum BlockKind {
    /// A space box at this depth (top level = 1).
    Space(u8),
    /// A space's own rooms, inside its box.
    Own,
    /// Rooms on their own.
    Loose,
}

/// A box of the spaces map: a space (its sub-spaces then its own rooms in `subs`) or a patch of
/// `tiles` room squares. `weight` counts squares (at least 1); `area` is the px² the box needs,
/// borders and padding included, set by `need`.
struct Block {
    kind: BlockKind,
    tiles: usize,
    subs: Vec<Block>,
    weight: usize,
    area: f64,
}

fn patch(kind: BlockKind, tiles: usize) -> Block {
    Block {
        kind,
        tiles,
        subs: Vec::new(),
        weight: tiles,
        area: 0.0,
    }
}

/// x, y, width, height.
type Area = (f64, f64, f64, f64);

/// Squares for `rooms` rooms, `per` rooms a square: none for no room, else at least 1.
fn tiles_for(rooms: i32, per: i64) -> usize {
    if rooms <= 0 {
        0
    } else {
        ((f64::from(rooms) / per as f64).round() as usize).max(1)
    }
}

fn subtree_rooms(node: &SpaceNode) -> i32 {
    node.subs
        .iter()
        .fold(node.rooms.max(0), |n, s| n.saturating_add(subtree_rooms(s)))
}

fn space_block(node: &SpaceNode, depth: u8, per: i64) -> Block {
    let mut own = node.rooms.max(0);
    let mut subs = Vec::new();
    for sub in &node.subs {
        if depth < MAX_DEPTH {
            subs.push(space_block(sub, depth + 1, per));
        } else {
            own = own.saturating_add(subtree_rooms(sub));
        }
    }
    let tiles = tiles_for(own, per);
    if tiles > 0 {
        subs.push(patch(BlockKind::Own, tiles));
    }
    let weight = subs.iter().map(|s| s.weight).sum::<usize>().max(1);
    Block {
        kind: BlockKind::Space(depth),
        tiles: 0,
        subs,
        weight,
        area: 0.0,
    }
}

/// Gaps and padding shrink with the squares, so small squares don't drown in padding.
fn pad_scale(cell: f64) -> f64 {
    (cell / 48.0).clamp(0.25, 1.0)
}

/// Sets and returns the px² `block` needs with `cell` px squares: its squares (or children) as a
/// square, plus the insets `draw_block` takes on each side. Splitting by it keeps a box of one
/// room from getting a thin strip and a tiny square.
fn need(block: &mut Block, cell: f64) -> f64 {
    let k = pad_scale(cell);
    let side = |inner: f64, inset: f64| (inner + 2.0 * k * inset).powi(2);
    block.area = match block.kind {
        BlockKind::Own => side((block.tiles as f64).sqrt() * cell, 4.0),
        BlockKind::Loose => side((block.tiles as f64).sqrt() * cell, 11.0),
        BlockKind::Space(_) => {
            let inner: f64 = block.subs.iter_mut().map(|s| need(s, cell)).sum();
            side(inner.sqrt().max(cell), 17.0)
        }
    };
    block.area
}

/// Splits `area` between `items` by their `area`, halving the list each time (order kept). Each
/// half is at least as thick as its biggest item's side, room allowing: a box of one room beside a
/// big one gets a square, not a thin strip.
fn split<'a>(items: &[&'a Block], (x, y, w, h): Area, out: &mut Vec<(&'a Block, Area)>) {
    match items {
        [] => {}
        [one] => out.push((one, (x, y, w, h))),
        _ => {
            let total: f64 = items.iter().map(|b| b.area).sum();
            let (mut acc, mut k) = (0.0, 0);
            while k < items.len() - 1 && 2.0 * (acc + items[k].area) <= total {
                acc += items[k].area;
                k += 1;
            }
            if k == 0 {
                acc = items[0].area;
                k = 1;
            }
            let (a, b) = items.split_at(k);
            let side = |g: &[&Block]| g.iter().map(|b| b.area.sqrt()).fold(0.0, f64::max);
            let (min_a, min_b, len) = (side(a), side(b), w.max(h));
            let f = match acc / total {
                f if min_a + min_b <= len => f.clamp(min_a / len, 1.0 - min_b / len),
                _ if min_a + min_b > 0.0 => min_a / (min_a + min_b),
                f => f,
            };
            if w >= h {
                split(a, (x, y, w * f, h), out);
                split(b, (x + w * f, y, w * (1.0 - f), h), out);
            } else {
                split(a, (x, y, w, h * f), out);
                split(b, (x, y + h * f, w, h * (1.0 - f)), out);
            }
        }
    }
}

/// Room squares to draw: count, area, fill opacity.
type Patch = (usize, Area, &'static str);

/// Columns and cell size of the biggest grid of `n` cells that fits `area`, at most 72 px.
fn cells(n: usize, (_, _, w, h): Area) -> Option<(usize, f64)> {
    if n == 0 || w <= 0.0 || h <= 0.0 {
        return None;
    }
    let fit = |cols: usize| (w / cols as f64).min(h / n.div_ceil(cols) as f64);
    let mut cols = ((n as f64 * w / h).sqrt().ceil() as usize).max(1);
    let mut size = fit(cols);
    while cols > 1 && fit(cols - 1) > size {
        cols -= 1;
        size = fit(cols);
    }
    Some((cols, size.min(72.0)))
}

/// A patch's squares, row by row from the top left, cells at most `cap` px.
fn squares(out: &mut String, (n, area, opacity): Patch, cap: f64) {
    let Some((cols, size)) = cells(n, area) else {
        return;
    };
    let (x, y, ..) = area;
    let size = size.min(cap);
    let sq = size * 0.78;
    let rx = (sq / 4.0).min(4.0);
    for i in 0..n {
        out.push_str(&format!(
            "<rect x=\"{:.1}\" y=\"{:.1}\" width=\"{sq:.1}\" height=\"{sq:.1}\" rx=\"{rx:.1}\" fill-opacity=\"{opacity}\"/>",
            x + (i % cols) as f64 * size,
            y + (i / cols) as f64 * size
        ));
    }
    out.push('\n');
}

/// A space box (solid at the top level, dashed below) holding its sub-space boxes and its own
/// rooms, or a patch of room squares (dim for rooms on their own), which goes to `patches`.
/// Insets are scaled by `k` (`pad_scale`).
fn draw_block(
    out: &mut String,
    patches: &mut Vec<Patch>,
    block: &Block,
    (x, y, w, h): Area,
    k: f64,
) {
    let inset =
        |(x, y, w, h): Area, by: f64| (x + k * by, y + k * by, w - 2.0 * k * by, h - 2.0 * k * by);
    let (x, y, w, h) = inset((x, y, w, h), 5.0);
    let depth = match block.kind {
        BlockKind::Space(depth) => depth,
        BlockKind::Loose => {
            return patches.push((block.tiles, inset((x, y, w, h), 6.0), ".4"));
        }
        BlockKind::Own => {
            return patches.push((block.tiles, inset((x, y, w, h), -1.0), ".95"));
        }
    };
    let (rx, fill, stroke, width, dash) = if depth == 1 {
        (18, ".07", ".55", 3, "")
    } else {
        (12, ".06", ".4", 2, " stroke-dasharray=\"8 6\"")
    };
    out.push_str(&format!(
        "<rect x=\"{x:.1}\" y=\"{y:.1}\" width=\"{w:.1}\" height=\"{h:.1}\" rx=\"{rx}\" fill-opacity=\"{fill}\" \
         stroke=\"#fff\" stroke-opacity=\"{stroke}\" stroke-width=\"{width}\"{dash}/>\n"
    ));
    let inner: Vec<&Block> = block.subs.iter().collect();
    let mut laid = Vec::new();
    split(&inner, inset((x, y, w, h), 12.0), &mut laid);
    for (b, area) in laid {
        draw_block(out, patches, b, area, k);
    }
}

/// Spaces as a treemap of boxes from `spaces.tree`, rooms as squares, rooms on their own in a dim
/// patch beside them, in x 72-1008, y 470-1050. Few rooms get a smaller map centred on (540, 760).
/// Boxes get the area their squares and padding need at the biggest square size that fits.
/// Returns the scale note when one square stands for several rooms.
fn spaces_map(out: &mut String, spaces: &Spaces, loose: i32) -> Option<String> {
    let drawn = spaces
        .tree
        .iter()
        .fold(loose, |n, s| n.saturating_add(subtree_rooms(s)));
    let per = (i64::from(spaces.rooms.max(drawn)) + MAX_TILES - 1) / MAX_TILES;
    let per = per.max(1);
    let mut blocks: Vec<Block> = spaces.tree.iter().map(|s| space_block(s, 1, per)).collect();
    let tops = blocks.len();
    if loose > 0 {
        blocks.push(patch(BlockKind::Loose, tiles_for(loose, per)));
    }
    let total = blocks.iter().map(|b| b.weight).sum::<usize>() + 3 * tops;
    let f = (total as f64 * 56.0 * 56.0 * 2.4 / (936.0 * 580.0))
        .clamp(0.3, 1.0)
        .sqrt();
    let (w, h) = (936.0 * f, 580.0 * f);
    // Biggest square size whose needs fit the map, by bisection. ponytail: 0.6 leaves slack for
    // boxes that come out longer than square; tuned on a 2,400-room, 90-space tree.
    let (mut lo, mut hi) = (0.0, 72.0);
    for _ in 0..30 {
        let cell = (lo + hi) / 2.0;
        if blocks.iter_mut().map(|b| need(b, cell)).sum::<f64>() <= w * h * 0.6 {
            lo = cell;
        } else {
            hi = cell;
        }
    }
    for b in &mut blocks {
        need(b, lo);
    }
    // Spaces biggest first, rooms on their own last.
    blocks[..tops].sort_by(|a, b| b.area.total_cmp(&a.area));
    let mut laid = Vec::new();
    let items: Vec<&Block> = blocks.iter().collect();
    split(&items, (540.0 - w / 2.0, 760.0 - h / 2.0, w, h), &mut laid);
    out.push_str("<g>\n");
    let mut patches = Vec::new();
    for (block, area) in laid {
        draw_block(out, &mut patches, block, area, pad_scale(lo));
    }
    // One scale: no square more than twice the smallest.
    let smallest = patches
        .iter()
        .filter_map(|(n, area, _)| Some(cells(*n, *area)?.1))
        .fold(72.0, f64::min);
    for patch in patches {
        squares(out, patch, 2.0 * smallest);
    }
    out.push_str("</g>\n");
    if per == 1 {
        return None;
    }
    let note = format!("each square ≈ {} rooms", format_number(per as i32));
    out.push_str(&format!(
        "<text x=\"1008\" y=\"1080\" font-size=\"26\" fill-opacity=\".6\" text-anchor=\"end\">{note}</text>\n"
    ));
    Some(note)
}

/// Card 8: the servers of the people in your rooms.
fn where_card(stats: &Stats) -> Option<Card> {
    let fed = people_around(stats)?;
    let since = since_label(&stats.scope);
    let delta = |n: &StartEnd, what: &str| {
        Some((
            signed(n.end.saturating_sub(n.start?)),
            format!("{what} {}", since.as_ref()?),
            72.0,
        ))
    };
    let outside = (fed.people.end > 0).then(|| {
        let outside = fed.people.end.saturating_sub(fed.own_server_people);
        if outside <= 0 {
            return ("100%".to_string(), "on your server".to_string(), 72.0);
        }
        let share = f64::from(outside) / f64::from(fed.people.end);
        (percent(share), "outside your server".to_string(), 72.0)
    });
    let tiles: Vec<Tile> = [
        Some((
            format_number(fed.people.end),
            "people in your rooms".to_string(),
            72.0,
        )),
        delta(&fed.people, "people"),
        outside,
        delta(&fed.servers, "servers"),
    ]
    .into_iter()
    .flatten()
    .collect();

    let mut body = String::new();
    server_map(&mut body, &server_people(stats, fed));
    grid(&mut body, 1090.0, 2, 200.0, &tiles, false);
    let mut facts = tile_facts(&tiles);
    if let Some(reach) = &fed.reach {
        let reached = format!("{} on {}", people(reach.people), servers(reach.servers));
        body.push_str(&format!(
            "<text font-size=\"48\" font-weight=\"700\"><tspan x=\"72\" y=\"1610\">Your messages reached</tspan>\
             <tspan x=\"72\" y=\"1672\">{}.</tspan></text>\n",
            esc(&reached)
        ));
        facts.push(format!("Your messages reached {reached}"));
    }
    let heading = [
        "Your Matrix spans".to_string(),
        format!("{}.", servers(fed.servers.end)),
    ];
    Some(card(
        stats,
        "8-where",
        &GREEN,
        &heading.join(" "),
        &heading,
        &body,
        &facts,
    ))
}

/// People on each server drawn, your own first, then the others biggest first: the top servers,
/// then the remaining servers sharing the remaining people evenly (at least 1 each). At most 80.
fn server_people(stats: &Stats, fed: &Federation) -> Vec<i32> {
    let own = stats.account.user_id.split_once(':').map(|(_, s)| s);
    let top: Vec<i32> = fed
        .top_servers
        .iter()
        .filter(|s| Some(s.server.as_str()) != own)
        .map(|s| s.people)
        .collect();
    let shown = top.len() as i32 + i32::from(fed.own_server_people > 0);
    let rest = fed.servers.end.saturating_sub(shown).max(0);
    let left = top.iter().fold(
        fed.people.end.saturating_sub(fed.own_server_people),
        |left, n| left.saturating_sub(*n),
    );
    let each = if rest > 0 { (left / rest).max(1) } else { 1 };
    std::iter::once(fed.own_server_people)
        .chain(top)
        .chain(std::iter::repeat_n(each, rest as usize))
        .take(80)
        .collect()
}

/// Golden angle, in radians: successive points of a spiral never line up.
const TURN: f64 = 2.39996;

/// Dots drawn for a server's people: about one per few people, 1 to 30.
fn dots(people: i32) -> usize {
    (f64::from(people).sqrt() * 1.1).round().clamp(1.0, 30.0) as usize
}

fn radius(dots: usize) -> f64 {
    10.0 + 11.0 * (dots as f64).sqrt()
}

/// Each server a bubble of people dots: your own (`people[0]`) in the middle with you as the
/// bright dot, lines to the others. Bubbles go biggest first on a golden-angle spiral, skipping
/// spots that overlap or leave the area x 80-1000, y 530-1060; those that find no spot are left out.
fn server_map(out: &mut String, people: &[i32]) {
    let (cx, cy) = (540.0, 800.0);
    let Some((own, others)) = people.split_first() else {
        return;
    };
    // (x, y, radius, dots)
    let mut placed = vec![(cx, cy, radius(dots(*own) + 1), dots(*own) + 1)];
    let mut t = 0;
    for &p in others {
        let n = dots(p);
        let r = radius(n);
        while t < 4000 {
            let k = (f64::from(t) / 900.0).sqrt();
            let angle = f64::from(t) * TURN;
            let (x, y) = (cx + angle.cos() * 470.0 * k, cy + angle.sin() * 260.0 * k);
            let inside = x - r >= 80.0 && x + r <= 1000.0 && y - r >= 530.0 && y + r <= 1060.0;
            if inside
                && placed
                    .iter()
                    .all(|&(qx, qy, qr, _)| (qx - x).hypot(qy - y) >= qr + r + 10.0)
            {
                placed.push((x, y, r, n));
                break;
            }
            t += 1;
        }
    }
    for &(x, y, ..) in &placed[1..] {
        out.push_str(&format!(
            "<line x1=\"{cx}\" y1=\"{cy}\" x2=\"{x:.1}\" y2=\"{y:.1}\" stroke=\"#fff\" stroke-opacity=\".12\" stroke-width=\"2\"/>\n"
        ));
    }
    for &(x, y, r, n) in &placed[1..] {
        bubble(out, (x, y, r), n, false);
    }
    let (x, y, r, n) = placed[0];
    bubble(out, (x, y, r), n, true);
}

/// A circle of `n` dots spread on a golden-angle spiral; `you` lights the first one.
fn bubble(out: &mut String, (x, y, r): (f64, f64, f64), n: usize, you: bool) {
    out.push_str(&format!(
        "<circle cx=\"{x:.1}\" cy=\"{y:.1}\" r=\"{r:.1}\" fill-opacity=\".07\" stroke=\"#fff\" stroke-opacity=\".3\" stroke-width=\"2\"/>"
    ));
    for j in 0..n {
        let rr = if n == 1 {
            0.0
        } else {
            (r - 10.0) * ((j as f64 + 0.5) / n as f64).sqrt()
        };
        let angle = j as f64 * TURN;
        let (size, opacity) = if you && j == 0 {
            ("11", "1")
        } else {
            ("5.5", "0.7")
        };
        out.push_str(&format!(
            "<circle cx=\"{:.1}\" cy=\"{:.1}\" r=\"{size}\" fill-opacity=\"{opacity}\"/>",
            x + angle.cos() * rr,
            y + angle.sin() * rr
        ));
    }
    out.push('\n');
}

/// Card 9, poster style: eight headline tiles, then the servers.
fn poster(stats: &Stats, persona: Option<&Persona>) -> Card {
    let fun = stats.fun.as_ref();
    let tiles: Vec<Tile> = [
        Some((format_number(stats.summary.messages_sent), "messages", 80.0)),
        positive(stats.coverage.days_active)
            .filter(|_| days_apart(stats))
            .map(|n| (format_number(n), "active days", 80.0)),
        my_hour(stats).map(|h| (format!("{h:02}:00"), "my hour", 80.0)),
        fun.and_then(|f| f.encrypted_share)
            .filter(|s| *s > 0.0)
            .map(|s| (percent(s), "encrypted", 80.0)),
        top_reaction(stats).map(|e| (e, "top reaction", 110.0)),
        persona.map(|p| (short_name(p).to_string(), "my type", 80.0)),
        positive(stats.calls.as_ref().map(|c| c.total)).map(|n| (format_number(n), "calls", 80.0)),
        positive(stats.coverage.undecrypted_events).map(|n| (format_number(n), "UTDs", 80.0)),
    ]
    .into_iter()
    .flatten()
    .map(|(v, l, size)| (v, l.to_string(), size))
    .collect();
    let mut body = String::new();
    let y = grid(&mut body, 480.0, 2, 220.0, &tiles, false);
    let mut facts = tile_facts(&tiles);
    if let Some(fed) = people_around(stats) {
        let tile = (
            format_number(fed.servers.end),
            "servers in my rooms".to_string(),
            80.0,
        );
        grid(
            &mut body,
            y + GAP,
            1,
            220.0,
            std::slice::from_ref(&tile),
            false,
        );
        facts.extend(tile_facts(&[tile]));
    }
    let heading = [
        "That was".to_string(),
        format!("my {}.", period(&stats.scope)),
    ];
    card(
        stats,
        "9-poster",
        &PURPLE,
        &heading.join(" "),
        &heading,
        &body,
        &facts,
    )
}

/// Card 9, terminal style: `$ my 2026` and every number.
fn terminal(stats: &Stats, persona: Option<&Persona>) -> Card {
    let fun = stats.fun.as_ref();
    let field = |f: fn(&Fun) -> Option<i32>| positive(fun.and_then(f));
    let number = |n: Option<i32>| n.map(format_number);
    let apart = |n: Option<String>| n.filter(|_| days_apart(stats));
    let reactions = stats.reactions.as_ref();
    let threads = stats.threads.as_ref();
    let calls = stats.calls.as_ref().filter(|c| c.total > 0);
    let chars = |n: Option<i32>| n.map(|n| format!("{} chars", format_number(n)));
    let rows: Vec<(&str, String)> = [
        ("messages", Some(format_number(stats.summary.messages_sent))),
        (
            "active days",
            apart(number(positive(stats.coverage.days_active))),
        ),
        (
            "active rooms",
            number(positive(Some(stats.summary.active_rooms))),
        ),
        (
            "servers",
            people_around(stats).map(|f| format_number(f.servers.end)),
        ),
        (
            "longest streak",
            apart(field(|f| f.longest_streak_days).map(days)),
        ),
        (
            "longest break",
            apart(field(|f| f.longest_break_days).map(days)),
        ),
        ("busiest hour", my_hour(stats).map(|h| format!("{h:02}:00"))),
        (
            "top weekday",
            apart(fun.and_then(|f| f.favorite_weekday.clone())),
        ),
        (
            "encrypted",
            fun.and_then(|f| f.encrypted_share)
                .filter(|s| *s > 0.0)
                .map(percent),
        ),
        ("replies", number(field(|f| f.replies_sent))),
        ("edits", number(field(|f| f.edits))),
        ("text", number(field(|f| f.text_sent))),
        ("images", number(field(|f| f.images_sent))),
        ("voice", number(field(|f| f.voice_sent))),
        ("files", number(field(|f| f.files_sent))),
        ("videos", number(field(|f| f.videos_sent))),
        ("audio", number(field(|f| f.audio_sent))),
        ("stickers", number(field(|f| f.stickers_sent))),
        ("polls", number(field(|f| f.polls_started))),
        ("locations", number(field(|f| f.locations_sent))),
        (
            "reactions in",
            number(positive(reactions.and_then(|r| r.total))),
        ),
        ("top reaction", top_reaction(stats)),
        ("reactions out", number(field(|f| f.reactions_given))),
        ("go-to reaction", favorite_reaction(stats)),
        (
            "threads started",
            number(positive(threads.and_then(|t| t.started))),
        ),
        (
            "thread replies",
            number(positive(threads.and_then(|t| t.replies_received))),
        ),
        (
            "calls",
            calls.map(|c| match c.minutes {
                0 => format_number(c.total),
                m => format!("{} ({})", format_number(c.total), duration(m)),
            }),
        ),
        (
            "rooms created",
            number(positive(stats.created_rooms.as_ref().map(|c| c.total))),
        ),
        ("silent rooms", number(field(|f| f.lurking_rooms))),
        ("never opened", number(field(|f| f.unopened_rooms))),
        ("UTDs", number(positive(stats.coverage.undecrypted_events))),
        ("avg length", chars(field(|f| f.average_message_chars))),
        ("longest message", chars(field(|f| f.longest_message_chars))),
        ("type", persona.map(|p| short_name(p).to_string())),
    ]
    .into_iter()
    .filter_map(|(label, value)| Some((label, value?)))
    .collect();

    let step = (48.0f64).min(1340.0 / rows.len() as f64);
    let size = (32.0f64).min(step * 0.76).floor();
    let mut body = format!(
        "<rect x=\"72\" y=\"200\" width=\"936\" height=\"1540\" rx=\"16\" fill=\"#0d1210\"/>\n\
         <g font-family=\"{MONO}\" fill=\"#c9f5dc\" font-size=\"{size}\">\n\
         <text x=\"112\" y=\"272\" font-size=\"36\" font-weight=\"700\">$ my {}</text>\n\
         <line x1=\"112\" y1=\"304\" x2=\"968\" y2=\"304\" stroke=\"#3a5a48\" stroke-width=\"2\" stroke-dasharray=\"10 8\"/>\n",
        esc(&stats.scope.key)
    );
    for (i, (label, value)) in rows.iter().enumerate() {
        let y = 370.0 + i as f64 * step;
        body.push_str(&format!(
            "<text x=\"112\" y=\"{y:.0}\">{label}</text><text x=\"968\" y=\"{y:.0}\" text-anchor=\"end\">{}</text>\n",
            esc(value)
        ));
    }
    body.push_str("</g>\n");
    let title = format!("$ my {}", stats.scope.key);
    let facts: Vec<_> = rows.iter().map(|(l, v)| format!("{l} {v}")).collect();
    card(stats, "9-terminal", &INK, &title, &[], &body, &facts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn load(name: &str) -> Stats {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("examples/stats")
            .join(name);
        Stats::load_from_file(&path).unwrap()
    }

    fn example() -> Stats {
        load("example-stats.json")
    }

    fn card<'a>(deck: &'a [Card], slug: &str) -> &'a str {
        &deck.iter().find(|c| c.slug == slug).unwrap().svg
    }

    /// `font-size` of the `<text>` element holding `>{value}</text>`.
    fn font_size(svg: &str, value: &str) -> f64 {
        let end = svg.find(&format!(">{value}</text>")).unwrap();
        let start = svg[..end].rfind("<text").unwrap();
        let attr = &svg[start..end];
        let size = &attr[attr.find("font-size=\"").unwrap() + 11..];
        size[..size.find('"').unwrap()].parse().unwrap()
    }

    #[test]
    fn long_tile_label_fits_the_tile() {
        let label = "1,204 Element Call - 112 legacy 1:1 - 13 Jitsi started";
        let tile = ("1,329 calls".to_string(), label.to_string(), 72.0);
        let mut out = String::new();
        grid(&mut out, 0.0, 1, 220.0, &[tile], false);
        let size = font_size(&out, label);
        assert!(size < 34.0);
        assert!(size * 0.5 * label.chars().count() as f64 <= WIDTH - 80.0);
    }

    #[test]
    fn deck_is_deterministic_and_self_contained() {
        // Each load gets its own HashMap seeds, so equal output means no iteration-order leak.
        let deck = render(&example(), true).unwrap();
        let slugs: Vec<_> = deck.iter().map(|c| c.slug).collect();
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
                "8-where",
                "9-poster",
                "9-terminal"
            ]
        );
        let again = render(&example(), false).unwrap();
        for (a, b) in deck.iter().zip(&again) {
            assert_eq!(a.svg, b.svg, "{} differs", a.slug);
        }
        for c in &deck {
            assert!(
                c.svg.starts_with(
                    "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"1080\" height=\"1920\""
                ),
                "{}",
                c.slug
            );
            assert!(c.svg.ends_with("</svg>\n"));
            assert!(c.svg.contains("made with github.com/manuroe/matrix-year"));
            for banned in [
                "<script", "<image", "href", "https://", "@import", "·", "receipt",
            ] {
                assert!(!c.svg.contains(banned), "{} has {banned}", c.slug);
            }
        }
    }

    #[test]
    fn deck_holds_no_names_or_ids() {
        let stats = example();
        let deck = render(&stats, true).unwrap();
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
        let federation = stats.federation.as_ref().unwrap();
        private.extend(federation.top_servers.iter().map(|s| s.server.clone()));
        private.push(stats.account.user_id.split_once(':').unwrap().1.to_string());
        let spaces = &stats.spaces.as_ref().unwrap().top;
        private.extend(spaces.iter().map(|s| s.name.clone()));
        assert!(private.len() > 10);
        for c in &deck {
            for text in &private {
                assert!(!c.svg.contains(text), "{} leaks {text}", c.slug);
            }
        }
    }

    #[test]
    fn cards_escape_strings_from_stats() {
        let stats: Stats = serde_json::from_value(serde_json::json!({
            "schema_version": 4,
            "scope": { "type": "year", "key": "2026", "label": "<b>a&b</b>" },
            "generated_at": "2026-12-20",
            "account": { "user_id": "@a:example.org", "rooms_total": 1 },
            "coverage": { "from": "2026-01-01", "to": "2026-12-31" },
            "summary": { "messages_sent": 3, "active_rooms": 1 },
            "reactions": { "top_emojis": [{ "emoji": "<i>&", "count": 1 }] }
        }))
        .unwrap();
        let deck = render(&stats, false).unwrap();
        for c in &deck {
            assert!(
                !c.svg.contains("<b>") && !c.svg.contains("<i>"),
                "{}",
                c.slug
            );
        }
        assert!(card(&deck, "1-what").contains("MATRIX &lt;B&gt;A&amp;B&lt;/B&gt;"));
        assert!(card(&deck, "5-with-whom").contains(">&lt;i&gt;&amp;</text>"));

        // Text reactions and mxc:// images stay off the cards.
        let mut stats = stats;
        stats
            .reactions
            .as_mut()
            .unwrap()
            .top_emojis
            .as_mut()
            .unwrap()[0]
            .emoji = "mxc://example.org/abc".to_string();
        stats.fun = Some(Fun {
            favorite_reaction: Some("a long text reaction".to_string()),
            ..Fun::default()
        });
        for c in render(&stats, false).unwrap() {
            assert!(!c.svg.contains("mxc"), "{}", c.slug);
            assert!(!c.svg.contains("a long text reaction"), "{}", c.slug);
        }
    }

    #[test]
    fn room_kind_legend_stays_in_margins_for_skewed_mix() {
        let mut stats = example();
        stats
            .rooms
            .as_mut()
            .unwrap()
            .messages_by_room_type
            .as_mut()
            .map(|m| {
                m.dm = Some(8500);
                m.private = Some(1200);
                m.public = Some(300);
            })
            .unwrap();
        let deck = render(&stats, false).unwrap();
        let svg = card(&deck, "4-how");
        // Estimated text width: 34 px font, ~0.6 em per char.
        let mut spans = vec![];
        for label in ["DMs 85%", "Private 12%", "Public 3%"] {
            let end = svg.find(&format!(">{label}</text>")).unwrap();
            let tag = &svg[svg[..end].rfind("<text").unwrap()..end];
            let x: f64 = tag[tag.find("x=\"").unwrap() + 3..]
                .split('"')
                .next()
                .unwrap()
                .parse()
                .unwrap();
            assert!(!tag.contains("text-anchor"), "{label}");
            spans.push((x, x + label.len() as f64 * 34.0 * 0.6));
        }
        assert!(spans[0].0 >= LEFT);
        assert!(spans[2].1 <= LEFT + WIDTH, "{spans:?}");
        for w in spans.windows(2) {
            assert!(w[0].1 < w[1].0, "{spans:?}");
        }
    }

    #[test]
    fn card_alt_summarises_without_names() {
        let stats = example();
        let deck = render(&stats, false).unwrap();
        let mut private = vec![stats.account.user_id.clone()];
        private.extend(stats.account.display_name.clone());
        let rooms = stats.rooms.as_ref().unwrap();
        let by_type = rooms.top_by_type.as_ref().unwrap();
        let lists = [&rooms.top, &by_type.dm, &by_type.private, &by_type.public];
        private.extend(
            lists
                .into_iter()
                .flatten()
                .flatten()
                .filter_map(|r| r.name.clone()),
        );
        let federation = stats.federation.as_ref().unwrap();
        private.extend(federation.top_servers.iter().map(|s| s.server.clone()));
        private.push(stats.account.user_id.split_once(':').unwrap().1.to_string());
        let spaces = &stats.spaces.as_ref().unwrap().top;
        private.extend(spaces.iter().map(|s| s.name.clone()));
        assert!(private.len() > 3);
        for c in &deck {
            assert!(!c.alt.is_empty() && c.alt.len() > 20, "{}", c.slug);
            assert!(!c.alt.contains('·'), "{}", c.slug);
            for name in &private {
                assert!(!c.alt.contains(name.as_str()), "{} leaks {name}", c.slug);
            }
        }
        let alt = |slug: &str| deck.iter().find(|c| c.slug == slug).unwrap().alt.as_str();
        assert!(alt("1-what").starts_with("My year, wrapped. - "));
        assert!(alt("1-what").contains("4,832 messages"));
        assert!(alt("3-who").starts_with("The Evening Replier - "));
        assert!(alt("9-terminal").starts_with("$ my 2026 - "));
        assert!(alt("9-poster").contains("4,832 messages"));
        assert!(alt("8-where").starts_with("Your Matrix spans 58 servers. - "));
        assert!(alt("8-where").contains("Your messages reached 1,240 people on 51 servers"));
    }

    #[test]
    fn example_values_reach_their_cards() {
        let deck = render(&example(), false).unwrap();
        assert!(card(&deck, "1-what").contains(">4,832</text>"));
        for slug in ["9-terminal", "9-poster"] {
            assert!(card(&deck, slug).contains(">UTDs</text>"), "{slug}");
            assert!(card(&deck, slug).contains(">17</text>"), "{slug}");
        }
        assert!(card(&deck, "3-who").contains("The Evening Replier"));
        let how = card(&deck, "4-how");
        assert!(how.contains(">read, silent</text>") && how.contains(">never opened</text>"));
        assert!(card(&deck, "9-terminal").contains(">$ my 2026</text>"));
        let place = card(&deck, "8-where");
        assert!(place.contains("58 servers."));
        assert!(place.contains("1,240 people on 51 servers."));
        assert!(place.contains(">1,412</text>") && place.contains(">+307</text>"));
        assert!(place.contains(">62%</text>") && place.contains(">+12</text>"));
        assert!(place.contains("people since January"));
        assert!(card(&deck, "9-poster").contains(">servers in my rooms</text>"));
        assert!(card(&deck, "9-terminal").contains(">servers</text>"));
    }

    #[test]
    fn where_card_life_has_two_tiles() {
        let deck = render(&load("example-stats-life.json"), false).unwrap();
        let place = card(&deck, "8-where");
        assert!(!place.contains("since"));
        assert_eq!(place.matches("rx=\"32\"").count(), 2);
        let month = render(&load("example-stats-2026-03.json"), false).unwrap();
        assert!(card(&month, "8-where").contains("people since 1 Mar"));
    }

    #[test]
    fn where_card_absent_without_federation() {
        let stats: Stats = serde_json::from_value(serde_json::json!({
            "schema_version": 4,
            "scope": { "type": "year", "key": "2026" },
            "generated_at": "2026-12-20",
            "account": { "user_id": "@a:example.org", "rooms_total": 0 },
            "coverage": { "from": "2026-01-01", "to": "2026-12-31" },
            "summary": { "messages_sent": 0, "active_rooms": 0 }
        }))
        .unwrap();
        let deck = render(&stats, false).unwrap();
        assert!(deck.iter().all(|c| c.slug != "8-where"));
        assert!(!card(&deck, "9-poster").contains("servers"));
        assert!(!card(&deck, "9-terminal").contains(">servers<"));
    }

    #[test]
    fn where_card_absent_when_alone() {
        let mut stats = example();
        stats.federation.as_mut().unwrap().people.end = 0;
        let deck = render(&stats, false).unwrap();
        assert!(deck.iter().all(|c| c.slug != "8-where"));
        assert!(!card(&deck, "9-poster").contains("servers"));
        assert!(!card(&deck, "9-terminal").contains(">servers<"));
    }

    #[test]
    fn where_card_survives_extreme_counts() {
        let mut stats = example();
        let fed = stats.federation.as_mut().unwrap();
        fed.people.start = Some(i32::MIN);
        fed.people.end = i32::MAX;
        fed.own_server_people = i32::MIN;
        fed.servers.start = Some(i32::MAX);
        fed.servers.end = i32::MIN;
        for s in &mut fed.top_servers {
            s.people = i32::MAX;
        }
        let deck = render(&stats, false).unwrap();
        assert!(deck.iter().any(|c| c.slug == "8-where"));
    }

    #[test]
    fn past_window_labels_lurking_rooms_silent() {
        let mut stats = example();
        stats.fun.as_mut().unwrap().unopened_rooms = None;
        let deck = render(&stats, false).unwrap();
        let how = card(&deck, "4-how");
        assert!(how.contains(">silent</text>"));
        assert!(!how.contains("never opened") && !how.contains("read, silent"));
    }

    #[test]
    fn minimal_stats_render_without_panic() {
        let stats: Stats = serde_json::from_value(serde_json::json!({
            "schema_version": 4,
            "scope": { "type": "year", "key": "2026" },
            "generated_at": "2026-12-20",
            "account": { "user_id": "@a:example.org", "rooms_total": 0 },
            "coverage": { "from": "2026-01-01", "to": "2026-12-31" },
            "summary": { "messages_sent": 0, "active_rooms": 0 }
        }))
        .unwrap();
        let deck = render(&stats, false).unwrap();
        assert!(deck.iter().all(|c| c.slug != "3-who"));
        for c in &deck {
            assert!(
                !c.svg.contains("NaN") && !c.svg.contains("inf"),
                "{}",
                c.slug
            );
        }
    }

    #[test]
    fn every_example_scope_renders() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/stats");
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|e| e == "json") {
                let deck = render(&Stats::load_from_file(&path).unwrap(), false).unwrap();
                for c in &deck {
                    assert!(!c.svg.contains("NaN"), "{} {}", path.display(), c.slug);
                }
            }
        }
        let day = render(&load("example-stats-2026-03-15.json"), false).unwrap();
        assert!(!card(&day, "2-when").contains("streak"));
        let life = render(&load("example-stats-life.json"), false).unwrap();
        let when = card(&life, "2-when");
        assert!(when.contains(">2020</text>") && when.contains(">2026</text>"));
    }

    #[test]
    fn huge_counts_shrink() {
        let normal = render(&example(), false).unwrap();
        let mut stats = example();
        stats.summary.messages_sent = 1_234_567;
        let huge = render(&stats, false).unwrap();
        assert!(
            font_size(card(&huge, "1-what"), "1,234,567")
                < font_size(card(&normal, "1-what"), "4,832")
        );
    }

    #[test]
    fn calls_card_year() {
        let deck = render(&example(), false).unwrap();
        let calls = card(&deck, "6-calls");
        assert!(calls.contains(">14 calls,</tspan>"));
        assert!(calls.contains(">6 h 20 min talking.</tspan>"));
        let alt = &deck.iter().find(|c| c.slug == "6-calls").unwrap().alt;
        for fact in [
            "29 min average call",
            "45 min longest call",
            "9 one-to-one calls",
            "5 group calls",
        ] {
            assert!(alt.contains(fact), "{alt}");
        }
        assert!(calls.contains(">Most time on calls:</tspan>"));
        assert!(calls.contains(">October, 1 h.</tspan>"));
        assert!(alt.contains("Most time on calls: October, 1 h"), "{alt}");
        // 2026 has 53 ISO weeks: 3 background rects, 53 bars, 4 tiles.
        assert_eq!(calls.matches("<rect").count(), 3 + 53 + 4);
        for label in ["Jan", "Apr", "Jul", "Oct"] {
            assert!(calls.contains(&format!(">{label}</text>")), "{label}");
        }
    }

    #[test]
    fn waveform_bars_stay_narrow_on_short_windows() {
        let deck = render(&load("example-stats-2026-W12.json"), false).unwrap();
        let calls = card(&deck, "6-calls");
        // Waveform bars: every rect but the 3 backgrounds (no x) and the tiles (rx 32).
        let widths: Vec<f64> = calls
            .split("<rect x=")
            .skip(1)
            .filter(|r| !r.contains("rx=\"32\""))
            .map(|r| {
                let w = &r[r.find("width=\"").unwrap() + 7..];
                w[..w.find('"').unwrap()].parse().unwrap()
            })
            .collect();
        assert_eq!(widths.len(), 7);
        assert!(widths.iter().all(|w| *w <= BAR), "{widths:?}");
    }

    #[test]
    fn calls_card_other_scopes() {
        // (file, waveform bars, a label, bottom line)
        for (file, bars, label, best) in [
            (
                "example-stats-2026-03.json",
                31,
                ">8</text>",
                ">4 Mar, 25 min.<",
            ),
            (
                "example-stats-2026-W12.json",
                7,
                ">Thu</text>",
                ">17 Mar, 20 min.<",
            ),
            (
                "example-stats-2026-03-15.json",
                24,
                ">18h</text>",
                ">14h, 20 min.<",
            ),
            (
                "example-stats-life.json",
                68,
                ">2024</text>",
                ">2024, 3 h 50 min.<",
            ),
        ] {
            let deck = render(&load(file), false).unwrap();
            let calls = card(&deck, "6-calls");
            let tiles = calls.matches("rx=\"32\"").count();
            assert_eq!(calls.matches("<rect").count(), 3 + bars + tiles, "{file}");
            assert!(calls.contains(label), "{file}");
            assert!(calls.contains(best), "{file}");
        }
    }

    #[test]
    fn calls_card_saturates_huge_counts() {
        let mut stats = example();
        let calls = stats.calls.as_mut().unwrap();
        calls.legacy.as_mut().unwrap().calls = i32::MAX;
        calls.element_call.as_mut().unwrap().dm = Some(i32::MAX);
        calls.element_call.as_mut().unwrap().group = Some(i32::MAX);
        calls.jitsi_started = Some(i32::MAX);
        let deck = render(&stats, false).unwrap();
        assert!(deck.iter().any(|c| c.slug == "6-calls"));
    }

    #[test]
    fn calls_card_jitsi_only() {
        let mut stats = example();
        stats.calls = Some(Calls {
            total: 1,
            minutes: 0,
            legacy: None,
            element_call: None,
            jitsi_started: Some(1),
            longest_minutes: None,
            minutes_by_bucket: None,
            by_period: None,
        });
        let deck = render(&stats, false).unwrap();
        let calls = card(&deck, "6-calls");
        assert!(calls.contains(">1 call.</tspan>"));
        for absent in [
            "average call",
            "longest call",
            "talking",
            "Most time",
            "NaN",
        ] {
            assert!(!calls.contains(absent), "{absent}");
        }
        assert!(calls.contains(">group call</text>"));

        stats.calls.as_mut().unwrap().total = 0;
        let deck = render(&stats, false).unwrap();
        assert!(deck.iter().all(|c| c.slug != "6-calls"));
        stats.calls = None;
        let deck = render(&stats, false).unwrap();
        assert!(deck.iter().all(|c| c.slug != "6-calls"));
    }

    #[test]
    fn with_whom_without_calls() {
        let deck = render(&example(), false).unwrap();
        let with_whom = deck.iter().find(|c| c.slug == "5-with-whom").unwrap();
        assert!(!with_whom.svg.to_lowercase().contains("call"));
        assert!(!with_whom.alt.to_lowercase().contains("call"));
        assert!(with_whom.svg.contains(">1,120 reactions,</tspan>"));
        assert!(with_whom.svg.contains(">12 threads.</tspan>"));
        // Podium: five bars, the tallest for the most used reaction.
        assert!(with_whom.svg.contains("Reactions on your messages"));
        assert!(with_whom.svg.contains("height=\"400\" rx=\"20\""));
        assert_eq!(
            with_whom
                .svg
                .matches("rx=\"20\" fill-opacity=\".22\"")
                .count(),
            5
        );
        assert!(with_whom.alt.contains("top reactions"));

        let mut stats = example();
        stats.reactions = None;
        stats.fun.as_mut().unwrap().favorite_reaction = None;
        stats.threads.as_mut().unwrap().started = Some(1);
        let deck = render(&stats, false).unwrap();
        assert!(card(&deck, "5-with-whom").contains(">1 thread.</tspan>"));

        stats.threads = None;
        let deck = render(&stats, false).unwrap();
        assert!(deck.iter().all(|c| c.slug != "5-with-whom"));
    }

    /// The spaces card's room tiles: rects without a stroke inside the map group.
    fn room_tiles(svg: &str) -> usize {
        square_widths(svg).len()
    }

    /// Widths of the spaces card's room tiles.
    fn square_widths(svg: &str) -> Vec<f64> {
        let start = svg.find("<g>").unwrap();
        let end = start + svg[start..].find("</g>").unwrap();
        svg[start..end]
            .split("<rect")
            .skip(1)
            .map(|r| &r[..r.find("/>").unwrap()])
            .filter(|r| !r.contains("stroke"))
            .map(|r| {
                let w = &r[r.find("width=\"").unwrap() + 7..];
                w[..w.find('"').unwrap()].parse().unwrap()
            })
            .collect()
    }

    /// No room square under half the largest: the squares read as one scale. Returns the smallest.
    fn assert_one_scale(svg: &str) -> f64 {
        let widths = square_widths(svg);
        let max = widths.iter().copied().fold(0.0, f64::max);
        let min = widths.iter().copied().fold(f64::MAX, f64::min);
        assert!(min >= max / 2.0, "{min} < {max} / 2");
        min
    }

    #[test]
    fn spaces_card_year() {
        let stats = example();
        let deck = render(&stats, false).unwrap();
        let spaces = deck.iter().find(|c| c.slug == "7-spaces").unwrap();
        let svg = &spaces.svg;
        assert!(svg.contains(">33% of your rooms</tspan>"));
        assert!(svg.contains(">live in a space.</tspan>"));
        for (value, label) in [
            ("7", "spaces you're in"),
            ("+2", "spaces since January"),
            ("3", "levels deep"),
            ("18", "rooms on their own"),
        ] {
            assert!(
                svg.contains(&format!(">{value}</text>"))
                    && svg.contains(&format!(">{}</text>", esc(label))),
                "{value} {label}"
            );
            assert!(
                spaces.alt.contains(&format!("{value} {label}")),
                "{}",
                spaces.alt
            );
        }
        assert!(svg.contains(">41% of your messages</tspan>"));
        assert!(svg.contains(">were sent in a space.</tspan>"));
        assert!(svg.contains("stroke-dasharray=\"8 6\""));
        // 9 rooms in spaces, 18 on their own: one square each, no scale note.
        assert_eq!(room_tiles(svg), 27);
        assert!(assert_one_scale(svg) > 30.0);
        assert!(!svg.contains("each square"));
        let s = stats.spaces.as_ref().unwrap();
        let names = s
            .top
            .iter()
            .flat_map(|t| std::iter::once(&t.name).chain(t.subs.iter().map(|s| &s.name)));
        for name in names.chain(s.joined_months.iter().map(|j| &j.name)) {
            assert!(
                !svg.contains(name.as_str()) && !spaces.alt.contains(name.as_str()),
                "{name}"
            );
        }
        let life = render(&load("example-stats-life.json"), false).unwrap();
        assert!(!card(&life, "7-spaces").contains("since"));
    }

    #[test]
    fn spaces_card_hides_zero_rooms_on_their_own() {
        let mut stats = example();
        let s = stats.spaces.as_mut().unwrap();
        s.rooms = s.rooms_in_space;
        let deck = render(&stats, false).unwrap();
        let svg = card(&deck, "7-spaces");
        assert!(!svg.contains("on their own"));
        assert_eq!(svg.matches("rx=\"32\"").count(), 3);
    }

    #[test]
    fn where_card_everyone_on_your_server() {
        let mut stats = example();
        let fed = stats.federation.as_mut().unwrap();
        fed.own_server_people = fed.people.end;
        let deck = render(&stats, false).unwrap();
        let place = card(&deck, "8-where");
        assert!(!place.contains("outside your server"));
        assert!(place.contains(">100%</text>") && place.contains(">on your server</text>"));
    }

    #[test]
    fn spaces_card_scales_and_skips_empty() {
        // 22 chains of 4 levels (the 4th folds into the 3rd) and 2 lone spaces: 90 spaces.
        let mut i = 0;
        let mut node = |subs: Vec<SpaceNode>| {
            i += 1;
            SpaceNode {
                rooms: 1 + (i * 37 % 51),
                subs,
            }
        };
        let mut tree = Vec::new();
        for _ in 0..22 {
            let leaf = node(vec![]);
            let third = node(vec![leaf]);
            let second = node(vec![third]);
            tree.push(node(vec![second]));
        }
        tree.push(node(vec![]));
        tree.push(node(vec![]));
        fn sum(n: &SpaceNode) -> i32 {
            n.rooms + n.subs.iter().map(sum).sum::<i32>()
        }
        let in_space: i32 = tree.iter().map(sum).sum();
        assert!(in_space < 2400);
        let mut stats = example();
        let s = stats.spaces.as_mut().unwrap();
        s.total = 90;
        s.depth = 4;
        s.rooms = 2400;
        s.rooms_in_space = in_space;
        s.tree = tree;
        let deck = render(&stats, false).unwrap();
        let svg = card(&deck, "7-spaces");
        let tiles = room_tiles(svg);
        assert!((150..=240).contains(&tiles), "{tiles}");
        assert!(svg.contains(">each square ≈ 11 rooms</text>"));
        let alt = &deck.iter().find(|c| c.slug == "7-spaces").unwrap().alt;
        assert!(alt.contains("each square ≈ 11 rooms"), "{alt}");
        // Nested boxes still leave squares big enough to see.
        assert!(assert_one_scale(svg) >= 10.0);
        assert!(!svg.contains("NaN"));

        stats.spaces.as_mut().unwrap().rooms = 0;
        let deck = render(&stats, false).unwrap();
        assert!(deck.iter().all(|c| c.slug != "7-spaces"));
        let s = stats.spaces.as_mut().unwrap();
        s.rooms = 2400;
        s.total = 0;
        let deck = render(&stats, false).unwrap();
        assert!(deck.iter().all(|c| c.slug != "7-spaces"));
        stats.spaces = None;
        let deck = render(&stats, false).unwrap();
        assert!(deck.iter().all(|c| c.slug != "7-spaces"));
    }
}
