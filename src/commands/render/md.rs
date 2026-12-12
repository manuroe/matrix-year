use crate::stats::*;
use anyhow::Result;

/// Whether a breakdown by `unit` says something in a `scope` report: only units
/// finer than the scope do (a month report has one month, a day one weekday).
pub(super) fn finer(unit: ScopeKind, scope: &ScopeKind) -> bool {
    let rank = |k: &ScopeKind| match k {
        ScopeKind::Life => 0,
        ScopeKind::Year => 1,
        ScopeKind::Month => 2,
        ScopeKind::Week => 3,
        ScopeKind::Day => 4,
    };
    rank(&unit) > rank(scope)
}

/// Render stats to Markdown following md_report_layout.md.
/// `full` adds the extended stats (stats_spec §7, Render modes).
pub fn render(stats: &Stats, full: bool) -> Result<String> {
    let mut output = String::new();

    // 1. Title, metadata, and account details
    render_header(&mut output, stats);

    // 2. Summary (including active days from coverage)
    render_summary(
        &mut output,
        &stats.summary,
        stats.coverage.days_active,
        stats.coverage.undecrypted_events,
        &stats.scope,
        full,
    );

    // 3. Rooms
    if let Some(ref rooms) = stats.rooms {
        render_rooms(
            &mut output,
            rooms,
            stats.summary.messages_sent,
            &stats.scope,
            full,
        );
    }

    // 4. Created rooms (extended)
    if let Some(created_rooms) = stats.created_rooms.as_ref().filter(|_| full) {
        render_created_rooms(&mut output, created_rooms, &stats.scope);
    }

    // 5. Reactions
    if let Some(reactions) = stats.reactions.as_ref().filter(|r| has_received(r, full)) {
        render_reactions(&mut output, reactions, full);
    }

    // 6. Activity
    if let Some(ref activity) = stats.activity {
        render_activity(&mut output, activity, &stats.scope, &stats.summary);
    }

    // 7. Threads
    if let Some(ref threads) = stats.threads {
        render_threads(&mut output, threads);
    }

    // 8. Calls
    if let Some(ref calls) = stats.calls {
        render_calls(&mut output, calls);
    }

    // 8b. Spaces
    if let Some(ref spaces) = stats.spaces {
        render_spaces(&mut output, spaces, stats.summary.messages_sent);
    }

    // 9. Federation
    if let Some(ref federation) = stats.federation {
        render_federation(&mut output, federation, full);
    }

    // 10. Fun
    if let Some(ref fun) = stats.fun {
        render_fun(&mut output, fun, &stats.scope.kind);
    }

    Ok(output)
}

fn render_header(output: &mut String, stats: &Stats) {
    let account = &stats.account;
    let scope_label = scope_label(&stats.scope);

    // Title with display name if available
    if let Some(ref display_name) = account.display_name {
        output.push_str(&format!(
            "# 🎉 Your Matrix {} — {}\n",
            scope_label, display_name
        ));
    } else {
        output.push_str(&format!("# 🎉 Your Matrix {}\n", scope_label));
    }

    // Account details
    output.push_str("### 🧑 Account\n");
    let user_permalink = format!("https://matrix.to/#/{}", account.user_id);
    output.push_str(&format!(
        "- **User ID:** [{}]({})\n",
        account.user_id, user_permalink
    ));
    if let Some(ref name) = account.display_name {
        output.push_str(&format!("- **Display name:** {}\n", name));
    }
    if let Some(ref avatar) = account.avatar_url {
        // Convert mxc:// URL to HTTPS media endpoint
        let avatar_https = if avatar.starts_with("mxc://") {
            let mxc_parts: Vec<&str> = avatar.strip_prefix("mxc://").unwrap().split('/').collect();
            if mxc_parts.len() >= 2 {
                format!(
                    "https://matrix.org/_matrix/media/r0/download/{}/{}",
                    mxc_parts[0], mxc_parts[1]
                )
            } else {
                avatar.clone()
            }
        } else {
            avatar.clone()
        };
        output.push_str(&format!(
            "- **Avatar:** [{}]({})\n",
            avatar_https, avatar_https
        ));
    }
    output.push_str(&format!(
        "- **Total joined rooms:** {}\n",
        account.rooms_total
    ));
    output.push('\n');
}

// Coverage section intentionally removed from rendering; active days are shown in Summary.

fn render_summary(
    output: &mut String,
    summary: &Summary,
    active_days: Option<i32>,
    utds: Option<i32>,
    scope: &Scope,
    full: bool,
) {
    output.push_str("### 📊 Summary\n");
    output.push_str(&format!(
        "- 💬 **Messages sent:** {}\n",
        format_number(summary.messages_sent)
    ));
    if let Some(days) = active_days {
        output.push_str(&format!("- 🔥 **Active days:** {}\n", days));
    }

    if let Some(text) = utds.and_then(utd_text) {
        output.push_str(&format!("- 🔒 **UTDs:** {text}\n"));
    }

    if let Some(dm_rooms) = summary.dm_rooms.filter(|_| full) {
        output.push_str(&format!("- 👥 **DM rooms:** {}\n", dm_rooms));
    }

    if let Some(public_rooms) = summary.public_rooms.filter(|_| full) {
        output.push_str(&format!("- 🌐 **Public rooms:** {}\n", public_rooms));
    }

    if let Some(private_rooms) = summary.private_rooms.filter(|_| full) {
        output.push_str(&format!("- 🔒 **Private rooms:** {}\n", private_rooms));
    }

    // Explicit note that the rest of the report refers to the given scope (skip for life)
    if !matches!(scope.kind, ScopeKind::Life) {
        output.push_str(&format!(
            "\n*All sections below refer to {}.*\n\n",
            scope_phrase(scope)
        ));
    } else {
        output.push('\n');
    }
}

fn render_peak_activity(output: &mut String, summary: &Summary, scope: &ScopeKind) {
    let mut lines: Vec<String> = Vec::new();

    if let Some(peaks) = summary.peaks.as_ref() {
        if let Some(year) = peaks
            .year
            .as_ref()
            .filter(|_| finer(ScopeKind::Year, scope))
        {
            lines.push(format!(
                "- 🗓️ **Peak year:** {} ({} messages)",
                year.year,
                format_number(year.messages)
            ));
        }

        if let Some(month) = peaks
            .month
            .as_ref()
            .filter(|_| finer(ScopeKind::Month, scope))
        {
            lines.push(format!(
                "- 📆 **Peak month:** {} ({} messages)",
                month.month,
                format_number(month.messages)
            ));
        }

        if let Some(week) = peaks
            .week
            .as_ref()
            .filter(|_| finer(ScopeKind::Week, scope))
        {
            lines.push(format!(
                "- 📅 **Peak week:** {} ({} messages)",
                week.week,
                format_number(week.messages)
            ));
        }

        if let Some(day) = peaks.day.as_ref().filter(|_| finer(ScopeKind::Day, scope)) {
            lines.push(format!(
                "- 📍 **Peak day:** {} ({} messages)",
                day.day,
                format_number(day.messages)
            ));
        }

        if let Some(ref hour) = peaks.hour {
            let when = if let Some(ref date) = hour.date {
                format!("{}:00 on {}", hour.hour, date)
            } else {
                format!("{}:00", hour.hour)
            };

            lines.push(format!(
                "- 🕐 **Peak hour:** {} ({} messages)",
                when,
                format_number(hour.messages)
            ));
        }
    }

    if lines.is_empty() {
        return;
    }

    output.push_str("#### 🚀 Peaks\n");
    for line in lines {
        output.push_str(&line);
        output.push('\n');
    }
    output.push('\n');
}

fn render_activity(output: &mut String, activity: &Activity, scope: &Scope, summary: &Summary) {
    output.push_str("### 📈 Activity\n");

    // Peaks come first inside Activity
    render_peak_activity(output, summary, &scope.kind);

    // By year (life scope)
    if let Some(by_year) = activity
        .by_year
        .as_ref()
        .filter(|_| finer(ScopeKind::Year, &scope.kind))
    {
        output.push_str("#### 📆 By year\n");
        output.push_str("| Year | Messages |\n");
        output.push_str("| ---- | -------- |\n");

        let mut years: Vec<_> = by_year.keys().cloned().collect();
        years.sort();
        for year in years {
            let count = by_year.get(&year).copied().unwrap_or(0);
            output.push_str(&format!("| {} | {} |\n", year, format_number(count)));
        }
        output.push('\n');
    }

    // By month - only when meaningful for the scope (year/life)
    if matches!(scope.kind, ScopeKind::Year | ScopeKind::Life) {
        if let Some(ref by_month) = activity.by_month {
            output.push_str("#### 📆 By month\n");

            // January to June
            output.push_str("| Jan | Feb | Mar | Apr | May | Jun |\n");
            output.push_str("| --- | --- | --- | --- | --- | --- |\n");
            output.push('|');
            for month in 1..=6 {
                let month_key = format!("{:02}", month);
                let count = by_month.get(&month_key).copied().unwrap_or(0);
                output.push_str(&format!(" {} |", format_number(count)));
            }
            output.push('\n');

            // July to December
            output.push_str("\n| Jul | Aug | Sep | Oct | Nov | Dec |\n");
            output.push_str("| --- | --- | --- | --- | --- | --- |\n");
            output.push('|');
            for month in 7..=12 {
                let month_key = format!("{:02}", month);
                let count = by_month.get(&month_key).copied().unwrap_or(0);
                output.push_str(&format!(" {} |", format_number(count)));
            }
            output.push_str("\n\n");
        }
    }

    // By week (year scope)
    if matches!(scope.kind, ScopeKind::Year) {
        if let Some(ref by_week) = activity.by_week {
            output.push_str("#### 📅 By week\n");
            output.push_str("| Week | Messages |\n");
            output.push_str("| ---- | -------- |\n");

            let mut weeks: Vec<_> = by_week.keys().cloned().collect();
            weeks.sort();
            for week in weeks {
                let count = by_week.get(&week).copied().unwrap_or(0);
                output.push_str(&format!("| {} | {} |\n", week, format_number(count)));
            }
            output.push('\n');
        }
    }

    // By day (month scope)
    if matches!(scope.kind, ScopeKind::Month) {
        if let Some(ref by_day) = activity.by_day {
            output.push_str("#### 📅 By day\n");
            output.push_str(
                "| 01 | 02 | 03 | 04 | 05 | 06 | 07 | 08 | 09 | 10 | 11 | 12 | 13 | 14 | 15 |",
            );
            output.push('\n');
            output.push_str(
                "| -- | -- | -- | -- | -- | -- | -- | -- | -- | -- | -- | -- | -- | -- | -- |",
            );
            output.push('\n');
            output.push('|');
            for day in 1..=15 {
                let key = format!("{:02}", day);
                let count = by_day.get(&key).copied().unwrap_or(0);
                output.push_str(&format!(" {} |", format_number(count)));
            }
            output.push('\n');

            output.push('\n');
            output.push_str(
                "| 16 | 17 | 18 | 19 | 20 | 21 | 22 | 23 | 24 | 25 | 26 | 27 | 28 | 29 | 30 | 31 |",
            );
            output.push('\n');
            output.push_str(
                "| -- | -- | -- | -- | -- | -- | -- | -- | -- | -- | -- | -- | -- | -- | -- | -- |",
            );
            output.push('\n');
            output.push('|');
            for day in 16..=31 {
                let key = format!("{:02}", day);
                let count = by_day.get(&key).copied().unwrap_or(0);
                output.push_str(&format!(" {} |", format_number(count)));
            }
            output.push_str("\n\n");
        }
    }

    // By weekday - horizontal display
    if let Some(by_weekday) = activity
        .by_weekday
        .as_ref()
        .filter(|_| finer(ScopeKind::Day, &scope.kind))
    {
        output.push_str("#### 📅 By weekday\n");
        output.push_str("| Mon | Tue | Wed | Thu | Fri | Sat | Sun |\n");
        output.push_str("| --- | --- | --- | --- | --- | --- | --- |\n");

        output.push('|');
        let weekdays = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
        for day in weekdays {
            let count = by_weekday.get(day).copied().unwrap_or(0);
            output.push_str(&format!(" {} |", format_number(count)));
        }
        output.push_str("\n\n");
    }

    // By hour - horizontal display in 2 tables (00-11 and 12-23)
    if let Some(ref by_hour) = activity.by_hour {
        output.push_str("#### 🕐 By hour (local time)\n");

        // Hours 00-11
        output.push_str("| 00 | 01 | 02 | 03 | 04 | 05 | 06 | 07 | 08 | 09 | 10 | 11 |\n");
        output.push_str("| -- | -- | -- | -- | -- | -- | -- | -- | -- | -- | -- | -- |\n");
        output.push('|');
        for hour in 0..12 {
            let hour_key = format!("{:02}", hour);
            let count = by_hour.get(&hour_key).copied().unwrap_or(0);
            output.push_str(&format!(" {} |", format_number(count)));
        }
        output.push('\n');

        // Hours 12-23
        output.push_str("\n| 12 | 13 | 14 | 15 | 16 | 17 | 18 | 19 | 20 | 21 | 22 | 23 |\n");
        output.push_str("| -- | -- | -- | -- | -- | -- | -- | -- | -- | -- | -- | -- |\n");
        output.push('|');
        for hour in 12..24 {
            let hour_key = format!("{:02}", hour);
            let count = by_hour.get(&hour_key).copied().unwrap_or(0);
            output.push_str(&format!(" {} |", format_number(count)));
        }
        output.push_str("\n\n");
    }
}

fn render_rooms(
    output: &mut String,
    rooms: &Rooms,
    messages_sent: i32,
    _scope: &Scope,
    full: bool,
) {
    output.push_str("### 🏘️ Rooms\n");
    output.push_str(&format!(
        "You sent {} messages in **{}** rooms.\n\n",
        format_number(messages_sent),
        rooms.total
    ));

    if let Some(ref top) = rooms.top {
        if !top.is_empty() {
            output.push_str("Your most active rooms:\n\n");
            output.push_str("| Rank | Name | Messages | % of total |\n");
            output.push_str("| ---- | ---- | -------- | ---------- |\n");

            for (i, room) in top.iter().take(5).enumerate() {
                let rank = i + 1;
                let name = room.name.as_deref().unwrap_or("(unnamed room)");
                let percentage_str = if let Some(pct) = room.percentage {
                    format!("{:.1}", pct)
                } else {
                    String::from("-")
                };

                // Clickable room name with permalink
                let name_display = format!("[{}]({})", name, room.permalink);

                output.push_str(&format!(
                    "| {} | {} | {} | {} |\n",
                    rank,
                    name_display,
                    format_number(room.messages),
                    percentage_str
                ));
            }
            output.push('\n');
        }
    }

    if let Some(split) = rooms.messages_by_room_type.as_ref().filter(|_| full) {
        let parts = [
            ("👥", "DMs", split.dm),
            ("🔒", "Private rooms", split.private),
            ("🌐", "Public rooms", split.public),
        ];
        let total: i32 = parts.iter().filter_map(|(_, _, n)| *n).sum();
        if total > 0 {
            output.push_str("Messages by room type:\n\n");
            for (emoji, label, n) in parts {
                if let Some(n) = n {
                    output.push_str(&format!(
                        "- {emoji} **{label}:** {} ({:.0}%)\n",
                        format_number(n),
                        n as f64 / total as f64 * 100.0
                    ));
                }
            }
            output.push('\n');
        }
    }
}

/// Whether the reactions section has anything to show: `given_top_by_period` alone feeds only the web details.
pub(super) fn has_received(reactions: &Reactions, full: bool) -> bool {
    reactions.total.is_some()
        || reactions.top_emojis.as_ref().is_some_and(|v| !v.is_empty())
        || (full
            && reactions
                .top_messages
                .as_ref()
                .is_some_and(|v| !v.is_empty()))
}

fn render_reactions(output: &mut String, reactions: &Reactions, full: bool) {
    output.push_str("### 😊 Reactions\n");

    if let Some(total) = reactions.total {
        output.push_str(&format!(
            "You made people smile with **{}** reactions on your messages!\n\n",
            format_number(total)
        ));
    }

    // Top emojis
    if let Some(ref top_emojis) = reactions.top_emojis {
        if !top_emojis.is_empty() {
            output.push_str("**Top reactions**\n\n");
            output.push_str("| Rank | Emoji | Count |\n");
            output.push_str("| ---- | ----- | ----- |\n");

            for (i, emoji_entry) in top_emojis.iter().take(5).enumerate() {
                let rank = i + 1;
                output.push_str(&format!(
                    "| {} | {} | {} |\n",
                    rank,
                    emoji_entry.emoji,
                    format_number(emoji_entry.count)
                ));
            }
            output.push('\n');
        }
    }

    // Top messages
    if let Some(top_messages) = reactions.top_messages.as_ref().filter(|_| full) {
        if !top_messages.is_empty() {
            output.push_str("**Most reacted messages**\n\n");
            output.push_str("| Rank | Link | Reactions |\n");
            output.push_str("| ---- | ---- | --------- |\n");

            for (i, msg_entry) in top_messages.iter().take(5).enumerate() {
                let rank = i + 1;
                output.push_str(&format!(
                    "| {} | [view]({}) | {} |\n",
                    rank,
                    msg_entry.permalink,
                    format_number(msg_entry.reaction_count)
                ));
            }
            output.push('\n');
        }
    }
}

fn render_created_rooms(output: &mut String, created_rooms: &CreatedRooms, scope: &Scope) {
    output.push_str("### 🏗️ Rooms You Created\n");

    // Add contextual sentence based on scope
    let scope_context = match scope.kind {
        ScopeKind::Year => "this year",
        ScopeKind::Month => "this month",
        ScopeKind::Week => "this week",
        ScopeKind::Day => "today",
        ScopeKind::Life => "in your lifetime",
    };
    output.push_str(&format!(
        "You created **{}** rooms {}.\n\n",
        format_number(created_rooms.total),
        scope_context
    ));

    if let Some(dm_rooms) = created_rooms.dm_rooms {
        output.push_str(&format!("- 👥 **DM rooms:** {}\n", format_number(dm_rooms)));
    }

    if let Some(public_rooms) = created_rooms.public_rooms {
        output.push_str(&format!(
            "- 🌐 **Public rooms:** {}\n",
            format_number(public_rooms)
        ));
    }

    if let Some(private_rooms) = created_rooms.private_rooms {
        output.push_str(&format!(
            "- 🔒 **Private rooms:** {}\n",
            format_number(private_rooms)
        ));
    }

    output.push('\n');
}

fn render_threads(output: &mut String, threads: &Threads) {
    output.push_str("### 🧵 Threads\n");
    let share = threads
        .share
        .map(|f| format!(" ({:.0}% of your messages)", f * 100.0))
        .unwrap_or_default();
    output.push_str(&format!(
        "- 💬 **Thread messages:** {}{share}\n",
        format_number(threads.messages)
    ));
    let lines = [
        ("🌱", "Threads started", threads.started),
        ("🙋", "Threads replied in", threads.replied_in),
        ("📨", "Replies to your threads", threads.replies_received),
    ];
    for (emoji, label, value) in lines {
        if let Some(n) = value {
            output.push_str(&format!("- {emoji} **{label}:** {}\n", format_number(n)));
        }
    }
    if let Some(ref busiest) = threads.busiest_thread {
        output.push_str(&format!(
            "- 🔥 **Busiest thread:** [{} replies]({})\n",
            format_number(busiest.replies),
            busiest.permalink
        ));
    }
    output.push('\n');

    if let Some(ref top) = threads.top_rooms {
        output.push_str("Your most threaded rooms:\n\n");
        output.push_str("| Rank | Name | Thread messages |\n");
        output.push_str("| ---- | ---- | --------------- |\n");
        for (i, room) in top.iter().enumerate() {
            let name = room.name.as_deref().unwrap_or("(unnamed room)");
            output.push_str(&format!(
                "| {} | [{}]({}) | {} |\n",
                i + 1,
                name,
                room.permalink,
                format_number(room.messages)
            ));
        }
        output.push('\n');
    }
}

/// Fun facts present in `fun`, as (emoji, label, value). Shared with the html renderer.
pub(super) fn fun_facts(fun: &Fun, scope: &ScopeKind) -> Vec<(&'static str, &'static str, String)> {
    let count = |n: Option<i32>, what: &str| n.map(|n| format!("{} {what}", format_number(n)));
    let percent = |f: Option<f64>| f.map(percent);
    let days = |n: Option<i32>| {
        n.map(|n| format!("{} day{}", format_number(n), if n == 1 { "" } else { "s" }))
    };
    // Streaks, breaks and weekdays need more than one day.
    let days_apart = finer(ScopeKind::Day, scope);
    let lines = [
        (
            "🔥",
            "Longest streak",
            days(fun.longest_streak_days).filter(|_| days_apart),
        ),
        (
            "🏝️",
            "Longest break",
            days(fun.longest_break_days).filter(|_| days_apart),
        ),
        (
            "📅",
            "Favorite weekday",
            fun.favorite_weekday.clone().filter(|_| days_apart),
        ),
        (
            "🛋️",
            "Weekend messages",
            percent(fun.weekend_share).filter(|_| days_apart),
        ),
        (
            "🦉",
            "Night owl (00:00–05:59)",
            percent(fun.night_owl_share),
        ),
        (
            "📝",
            "Longest message",
            count(fun.longest_message_chars, "characters"),
        ),
        (
            "📏",
            "Average message",
            count(fun.average_message_chars, "characters"),
        ),
        ("↩️", "Replies", count(fun.replies_sent, "sent")),
        ("✏️", "Edits", count(fun.edits, "made")),
        ("💬", "Text messages", count(fun.text_sent, "sent")),
        ("🖼️", "Images", count(fun.images_sent, "sent")),
        ("🎬", "Videos", count(fun.videos_sent, "sent")),
        ("🎙️", "Audio", count(fun.audio_sent, "sent")),
        ("🎤", "Voice messages", count(fun.voice_sent, "sent")),
        ("🏷️", "Stickers", count(fun.stickers_sent, "sent")),
        ("📊", "Polls", count(fun.polls_started, "started")),
        ("📍", "Locations", count(fun.locations_sent, "sent")),
        ("📎", "Files", count(fun.files_sent, "sent")),
        ("😊", "Reactions given", count(fun.reactions_given, "sent")),
        ("💖", "Favorite reaction", fun.favorite_reaction.clone()),
        (
            "👀",
            "Rooms you only read",
            fun.lurking_rooms.map(format_number),
        ),
        (
            "📪",
            "Rooms never opened",
            fun.unopened_rooms.map(format_number),
        ),
        ("🔐", "Encrypted messages", percent(fun.encrypted_share)),
    ];
    lines
        .into_iter()
        .filter_map(|(emoji, label, value)| value.map(|v| (emoji, label, v)))
        .collect()
}

/// "17 events could not be decrypted ..."; None when there are none. Shared with the html renderer.
pub(super) fn utd_text(n: i32) -> Option<String> {
    (n > 0).then(|| {
        format!(
            "{} event{} could not be decrypted (unable-to-decrypt)",
            format_number(n),
            if n == 1 { "" } else { "s" }
        )
    })
}

/// "45%" from a 0-1 share.
pub(super) fn percent(share: f64) -> String {
    format!("{}%", (share * 100.0).round())
}

/// "6 h 20 min", "10,000 h", "45 min".
pub(super) fn duration(minutes: i32) -> String {
    match (minutes / 60, minutes % 60) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{} h", format_number(h)),
        (h, m) => format!("{} h {m} min", format_number(h)),
    }
}

/// Average length of the calls that have one (Element Call and legacy; Jitsi has no minutes),
/// in whole minutes; None when there is no such call or it rounds to 0.
pub(super) fn average_call_minutes(calls: &Calls) -> Option<i32> {
    let timed = calls
        .legacy
        .as_ref()
        .map_or(0, |c| c.calls)
        .saturating_add(calls.element_call.as_ref().map_or(0, |c| c.calls));
    (timed > 0)
        .then(|| (f64::from(calls.minutes) / f64::from(timed)).round() as i32)
        .filter(|n| *n > 0)
}

/// Call rows as (emoji, label, value): the total, then the per-kind split. Shared with the html renderer.
pub(super) fn call_facts(calls: &Calls) -> Vec<(&'static str, &'static str, String)> {
    let plural = |n: i32| if n == 1 { "call" } else { "calls" };
    let kind = |n: i32, minutes: i32| {
        let calls = format!("{} {}", format_number(n), plural(n));
        // Jitsi-only totals have no minutes.
        if minutes > 0 {
            format!("{calls} · {}", duration(minutes))
        } else {
            calls
        }
    };
    let mut rows = Vec::new();
    if calls.total > 0 {
        rows.push(("📞", "Calls", kind(calls.total, calls.minutes)));
    }
    if let Some(ec) = calls.element_call.as_ref().filter(|c| c.calls > 0) {
        let mut value = kind(ec.calls, ec.minutes);
        let rooms: Vec<_> = [("DM", ec.dm), ("group", ec.group)]
            .into_iter()
            .filter_map(|(l, n)| n.filter(|n| *n > 0).map(|n| format!("{n} {l}")))
            .collect();
        if !rooms.is_empty() {
            value.push_str(&format!(" ({})", rooms.join(", ")));
        }
        rows.push(("🎥", "Element Call", value));
    }
    if let Some(legacy) = calls.legacy.as_ref().filter(|c| c.calls > 0) {
        rows.push(("☎️", "Legacy calls", kind(legacy.calls, legacy.minutes)));
    }
    if let Some(n) = calls.jitsi_started.filter(|n| *n > 0) {
        rows.push(("🎦", "Jitsi started", format_number(n)));
    }
    if let Some(n) = average_call_minutes(calls) {
        rows.push(("⏱️", "Average call", duration(n)));
    }
    if let Some(n) = calls.longest_minutes.filter(|n| *n > 0) {
        rows.push(("🏁", "Longest call", duration(n)));
    }
    rows
}

/// Space rows as (emoji, label, value); `sent` is the messages sent, for the share in a space.
/// Shared with the html renderer.
pub(super) fn space_facts(spaces: &Spaces, sent: i32) -> Vec<(&'static str, &'static str, String)> {
    let mut rows = vec![(
        "🗂️",
        "Spaces",
        format!(
            "{} · {} deep",
            format_number(spaces.total),
            if spaces.depth == 1 {
                "1 level".to_string()
            } else {
                format!("{} levels", spaces.depth)
            }
        ),
    )];
    if spaces.rooms > 0 {
        let share = f64::from(spaces.rooms_in_space) / f64::from(spaces.rooms);
        rows.push((
            "🏠",
            "Rooms in a space",
            format!(
                "{} of {} ({})",
                format_number(spaces.rooms_in_space),
                format_number(spaces.rooms),
                percent(share)
            ),
        ));
        rows.push((
            "🧍",
            "On their own",
            format_number(spaces.rooms.saturating_sub(spaces.rooms_in_space).max(0)),
        ));
    }
    if let Some(n) = spaces.rooms_in_several {
        rows.push(("🔀", "In several spaces", format_number(n)));
    }
    if let Some(n) = spaces.messages_in_space.filter(|_| sent > 0) {
        rows.push((
            "💬",
            "Messages in a space",
            percent(f64::from(n) / f64::from(sent)),
        ));
    }
    if let Some(n) = spaces.joined {
        rows.push(("🚪", "Joined this period", format_number(n)));
    }
    rows
}

/// Top spaces as (indent, name, "5 rooms · 1,204 messages"); sub-spaces follow their parent
/// with indent true. Shared with the html renderer.
pub(super) fn space_top(spaces: &Spaces) -> Vec<(bool, String, String)> {
    let line = |s: &SpaceEntry| {
        format!(
            "{} · {}",
            plural_count(s.rooms, "room"),
            plural_count(s.messages, "message")
        )
    };
    spaces
        .top
        .iter()
        .flat_map(|s| {
            std::iter::once((false, s.name.clone(), line(s))).chain(
                s.subs
                    .iter()
                    .map(|c| (true, format!("↳ {}", c.name), line(c))),
            )
        })
        .collect()
}

fn plural_count(n: i32, what: &str) -> String {
    format!(
        "{} {what}{}",
        format_number(n),
        if n == 1 { "" } else { "s" }
    )
}

fn render_spaces(output: &mut String, spaces: &Spaces, sent: i32) {
    if spaces.total <= 0 {
        return;
    }
    output.push_str("### 🗂️ Spaces\n");
    for (emoji, label, value) in space_facts(spaces, sent) {
        output.push_str(&format!("- {emoji} **{label}:** {value}\n"));
    }
    for (sub, name, value) in space_top(spaces) {
        let indent = if sub { "  " } else { "" };
        output.push_str(&format!("{indent}- **{name}:** {value}\n"));
    }
    output.push('\n');
}

fn render_calls(output: &mut String, calls: &Calls) {
    let rows = call_facts(calls);
    if rows.is_empty() {
        return;
    }
    output.push_str("### 📞 Calls\n");
    for (emoji, label, value) in rows {
        output.push_str(&format!("- {emoji} **{label}:** {value}\n"));
    }
    output.push('\n');
}

/// (label, value) rows of the Federation section; top servers only in `full` mode.
pub(super) fn federation_facts(fed: &Federation, full: bool) -> Vec<(&'static str, String)> {
    let mut rows = vec![(
        "People in your rooms",
        format!("{} on {}", people(fed.people.end), servers(fed.servers.end)),
    )];
    if fed.people.end > 0 {
        let outside = f64::from(fed.people.end.saturating_sub(fed.own_server_people));
        rows.push((
            "Outside your server",
            percent(outside / f64::from(fed.people.end)),
        ));
    }
    if let Some(ref reach) = fed.reach {
        rows.push((
            "Your messages reached",
            format!("{} on {}", people(reach.people), servers(reach.servers)),
        ));
    }
    if let Some(n) = fed.people_wrote {
        rows.push(("People who wrote", format_number(n)));
    }
    if full && !fed.top_servers.is_empty() {
        let top: Vec<String> = fed
            .top_servers
            .iter()
            .map(|s| format!("{} ({})", s.server, format_number(s.people)))
            .collect();
        rows.push(("Top servers", top.join(", ")));
    }
    rows
}

fn render_federation(output: &mut String, fed: &Federation, full: bool) {
    output.push_str("### 🌐 Federation\n");
    for (label, value) in federation_facts(fed, full) {
        output.push_str(&format!("- **{label}:** {value}\n"));
    }
    output.push('\n');
}

fn render_fun(output: &mut String, fun: &Fun, scope: &ScopeKind) {
    let facts = fun_facts(fun, scope);
    if facts.is_empty() {
        return;
    }

    output.push_str("### 🎪 Fun Facts\n");
    for (emoji, label, value) in facts {
        output.push_str(&format!("- {emoji} **{label}:** {value}\n"));
    }
    output.push('\n');
}

pub(super) fn scope_label(scope: &Scope) -> String {
    if let Some(label) = &scope.label {
        return label.clone();
    }

    match scope.kind {
        ScopeKind::Year => format!("Year {}", scope.key),
        ScopeKind::Month => format!("Month {}", scope.key),
        ScopeKind::Week => format!("Week {}", scope.key),
        ScopeKind::Day => format!("Day {}", scope.key),
        ScopeKind::Life => "Life-to-date".to_string(),
    }
}

pub(super) fn scope_phrase(scope: &Scope) -> String {
    if let Some(label) = &scope.label {
        return label.clone();
    }

    match scope.kind {
        ScopeKind::Year => format!("the year {}", scope.key),
        ScopeKind::Month => format!("the month {}", scope.key),
        ScopeKind::Week => format!("the week {}", scope.key),
        ScopeKind::Day => format!("the day {}", scope.key),
        ScopeKind::Life => "your life on Matrix so far".to_string(),
    }
}

/// Format a number with thousand separators (raw integers, no abbreviation)
pub(super) fn format_number(n: i32) -> String {
    let is_negative = n < 0;
    // Work with absolute value as i64 to safely handle i32::MIN
    let abs_str = (n as i64).abs().to_string();
    let mut grouped_rev = String::new();

    // Insert commas every three digits, starting from the right
    for (count, ch) in abs_str.chars().rev().enumerate() {
        if count > 0 && count.is_multiple_of(3) {
            grouped_rev.push(',');
        }
        grouped_rev.push(ch);
    }

    // Reverse back to normal order
    let mut formatted: String = grouped_rev.chars().rev().collect();
    if is_negative {
        formatted.insert(0, '-');
    }
    formatted
}

/// "58 servers", "1 server".
pub(super) fn servers(n: i32) -> String {
    format!(
        "{} server{}",
        format_number(n),
        if n == 1 { "" } else { "s" }
    )
}

/// "1,240 people", "1 person".
pub(super) fn people(n: i32) -> String {
    format!(
        "{} {}",
        format_number(n),
        if n == 1 { "person" } else { "people" }
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_reactions_section_when_only_given() {
        let stats: Stats = serde_json::from_value(serde_json::json!({
            "schema_version": 4,
            "scope": { "type": "year", "key": "2026" },
            "generated_at": "2026-12-20",
            "account": { "user_id": "@a:example.org", "rooms_total": 1 },
            "coverage": { "from": "2026-01-01", "to": "2026-12-31" },
            "summary": { "messages_sent": 3, "active_rooms": 1 },
            "reactions": { "given_top_by_period": { "👍": { "2026-01": 2 } } }
        }))
        .unwrap();
        assert!(!render(&stats, true).unwrap().contains("Reactions"));
    }

    #[test]
    fn outside_share_rounds_like_the_card() {
        // 23 / 40 is 57.49999… in f64: the card shows 57%.
        let fed = Federation {
            people: StartEnd {
                start: None,
                end: 40,
            },
            own_server_people: 17,
            ..Default::default()
        };
        let facts = federation_facts(&fed, false);
        assert!(facts.contains(&("Outside your server", "57%".to_string())));
    }

    #[test]
    fn render_fun_skips_missing_fields() {
        let mut output = String::new();
        render_fun(&mut output, &Fun::default(), &ScopeKind::Year);
        assert_eq!(output, "");

        let fun = Fun {
            longest_streak_days: Some(1),
            weekend_share: Some(0.25),
            ..Default::default()
        };
        render_fun(&mut output, &fun, &ScopeKind::Year);
        assert_eq!(
            output,
            "### 🎪 Fun Facts\n- 🔥 **Longest streak:** 1 day\n- 🛋️ **Weekend messages:** 25%\n\n"
        );
    }

    #[test]
    fn render_threads_skips_missing_fields() {
        let mut output = String::new();
        render_threads(
            &mut output,
            &Threads {
                messages: 1200,
                share: Some(0.034),
                started: None,
                replied_in: Some(3),
                replies_received: None,
                busiest_thread: Some(BusiestThread {
                    permalink: "https://matrix.to/#/!a:example.org/$t".to_string(),
                    replies: 42,
                }),
                top_rooms: None,
            },
        );
        assert_eq!(
            output,
            "### 🧵 Threads\n\
             - 💬 **Thread messages:** 1,200 (3% of your messages)\n\
             - 🙋 **Threads replied in:** 3\n\
             - 🔥 **Busiest thread:** [42 replies](https://matrix.to/#/!a:example.org/$t)\n\n"
        );
    }

    #[test]
    fn md_shows_calls_types_and_utds() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("examples/stats/example-stats.json");
        let stats = Stats::load_from_file(&path).unwrap();
        let md = render(&stats, false).unwrap();
        for text in [
            "Calls",
            "Element Call",
            "Text messages",
            "Voice messages",
            "Stickers",
            "Polls",
            "Locations",
            "Rooms never opened",
            "UTDs",
        ] {
            assert!(md.contains(text), "md lacks {text}");
        }
        assert!(md.contains("**Calls:** 14 calls · 6 h 20 min"));
        assert!(md.contains("(5 DM, 4 group)"));
        assert!(md.contains("**Average call:** 29 min"));
        assert!(md.contains("**Longest call:** 45 min"));
        assert_eq!(utd_text(0), None);
    }

    #[test]
    fn md_shows_spaces() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("examples/stats/example-stats.json");
        let stats = Stats::load_from_file(&path).unwrap();
        for full in [false, true] {
            let md = render(&stats, full).unwrap();
            for text in [
                "### 🗂️ Spaces\n",
                "**Spaces:** 7 · 3 levels deep",
                "**Rooms in a space:** 9 of 27 (33%)",
                "**On their own:** 18",
                "**In several spaces:** 1",
                "**Messages in a space:** 41%",
                "**Joined this period:** 2",
                "- **Open Source Club:** 5 rooms · 1,204 messages\n  - **↳ Dev:** 3 rooms · 980 messages",
            ] {
                assert!(md.contains(text), "md lacks {text}");
            }
        }
    }

    #[test]
    fn extended_stats_only_in_full_mode() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("examples/stats/example-stats.json");
        let stats = Stats::load_from_file(&path).unwrap();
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
