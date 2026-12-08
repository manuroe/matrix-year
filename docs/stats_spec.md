# Statistics Specification

This document specifies the **canonical statistics model** produced by `matrix-year` (`my`).

It defines:

- What statistics the tool computes
- Their meaning and constraints
- The **JSON schema** consumed by all renderers (Markdown, html, GIF, …)

This is a **normative specification** for AI agents and contributors.

---

## 1. Scope and Philosophy

The statistics layer sits **between crawling and rendering**.

```text
Crawl (Matrix events)
        ↓
Stats Engine (this spec)
        ↓
Renderers (MD, html, GIF, …)
```

Core principles:

- Stats are **derived**, never raw
- Stats are **renderer-agnostic**
- Stats are **stable across versions** when possible
- Stats are **privacy-preserving by design**

---

## 2. Privacy Constraints (Hard Rules)

The stats engine **must not** produce:

- Message bodies
- Media URLs
- Precise timestamps tied to single messages

Allowed data:

- Aggregated counts
- Rankings
- Buckets (per day, month, hour)
- Rounded or coarse-grained timestamps

Renderers **must not** attempt to reconstruct raw activity.

---

## 3. Temporal Scope

Statistics are computed **per account** for a specific **time window**.

- Supported scopes: `year`, `month`, `week`, `day`, `life` (since account creation)
- Scope is expressed via `scope.type` and `scope.key`
  - `year`: `scope.key = "2026"`
  - `month`: `scope.key = "2026-03"` (YYYY-MM)
  - `week`: `scope.key = "2026-W12"` (ISO week)
  - `day`: `scope.key = "2026-03-15"` (YYYY-MM-DD)
  - `life`: `scope.key = "life"`
- `scope.label` may be provided for rendering; otherwise renderers derive a friendly label from `type` and `key`.

Rules:

- Coverage (`coverage.from` / `coverage.to`) must match the window when applicable
- Partial coverage is allowed but must be explicit via coverage dates
- Renderers must not assume yearly context; they must use `scope`

---

Top-level fields `schema_version`, `scope`, `generated_at`, `account`, `coverage`, `summary` are required; the other sections are optional.

---

## 4. Generated Report Structure

This section defines the **canonical structure and semantic ordering** of the generated statistics report.

Renderers **must respect this logical order**, even if the visual layout differs.

The numbering below is **semantic** and part of the contract.

---

### 1. Account

Describes the Matrix account the statistics were generated for.

Provides **identity and context**, not activity.

```json
"account": {
  "user_id": "@alice:example.org",
  "display_name": "Alice",
  "avatar_url": "mxc://example.org/abcdef",
  "rooms_total": 27
}
```

Rules:
- `user_id` is required and authoritative
- `display_name` is optional and may be stale
- `avatar_url` must be an MXC URI or null
- `rooms_total` is the total number of joined rooms, including inactive ones

---

### 2. Coverage

Describes how complete the underlying data is.

```json
"coverage": {
  "from": "2026-01-02",
  "to": "2026-12-19",
  "days_active": 220
}
```

Rules:
- Dates are ISO-8601 (YYYY-MM-DD)
- Coverage must reflect crawled data, not assumptions

---

### 3. Summary

High-level overview suitable for quick rendering.

This section contains **core stats** (always rendered) and **extended stats** (rendered only in `full` mode).

```json
"summary": {
  "messages_sent": 4832,
  "active_rooms": 12,

  "dm_rooms": 5,
  "public_rooms": 4,
  "private_rooms": 3,

  "peaks": {
    "year": { "year": "2022", "messages": 5200 },
    "month": { "month": "October", "messages": 512 },
    "week": { "week": "2026-W12", "messages": 210 },
    "day": { "day": "2026-03-15", "messages": 42 },
    "hour": { "hour": "21", "messages": 36, "date": "2026-10-21" }
  }
}
```

Rules:
- `messages_sent` and `active_rooms` are core fields
- `dm_rooms`, `public_rooms`, `private_rooms` are **extended fields**
- Extended fields:
  - Must be present in stats if computable
  - Rendered only in `full` mode (see Render modes, §7)
- `peaks` groups the strongest activity per period; include only the granularities that make sense for the scope (e.g., `year`/`month`/`hour` for `life`, `week`/`day`/`hour` for `month` scope)
- `peaks.hour.date` is mandatory and must provide the calendar date of that hour (local time)
- Room counts must be consistent with `rooms.total`


---


### 4. Activity

Describes activity over time.

```json
"activity": {
  "by_year": { "2023": 1200, "2024": 3600 },
  "by_month": { "01": 320, "02": 410, "03": 380 },
  "by_week": { "2026-W12": 210, "2026-W13": 180 },
  "by_weekday": { "Mon": 620, "Tue": 700, "Wed": 690, "Thu": 810, "Fri": 650, "Sat": 400, "Sun": 362 },
  "by_day": { "01": 42, "02": 68 },
  "by_hour": { "00": 42, "21": 612, "22": 580 }
}
```

Rules:
- Missing buckets must be omitted or zeroed
- Hours are 00–23, local to the user
- Renderers should pick the buckets that best fit the scope:
  - `year` / `life`: favor `by_month`, `by_year`, `by_weekday`, `by_hour`
  - `month`: favor `by_day`, `by_weekday`, `by_hour`
  - `week`: favor `by_weekday`, `by_hour`
  - `day`: favor `by_hour`

---

### 5. Rooms

Ranks rooms by activity.

Public rooms are **included**. Crawl and computation only consider **messages sent by the account**, so cost and privacy remain bounded.

```json
"rooms": {
  "total": 12,
  "messages_by_room_type": {
    "dm": 1620,
    "private": 2310,
    "public": 902
  },
  "top": [
    {
      "name": "Friends",
      "messages": 900,
      "percentage": 18.7,
      "permalink": "https://matrix.to/#/!roomid:example.org"
    }
  ]
}
```

Rules for `messages_by_room_type` (recommended):
- Counts represent **messages sent by the account** in the window
- Keys: `dm`, `private`, `public` (integers ≥ 0)
- A room is a `dm` as Element X counts it: listed in the account's `m.direct` and with at most 2 active members (`DmRoomDefinition::TwoMembers`); otherwise `public` if its join rule is public, else `private`
- Sum must equal `summary.messages_sent`
- Rendered only in `full` mode (see Render modes, §7)

Rules for `top`:
- Includes **DM**, **private**, and **public** rooms
- Sorted descending by `messages` (sent by the account)
- Limited to top N (default: 5)
- `permalink` is required (matrix.to URL)
- Room names may be omitted for privacy

---


### 6. Reactions

Captures emoji-based interactions **and engagement with your messages**.

This section contains both **aggregate reaction stats** and **top reacted messages**.

```json
"reactions": {
  "total": 1120,

  "top_emojis": [
    { "emoji": "😂", "count": 180 },
    { "emoji": "👍", "count": 140 }
  ],

  "top_messages": [
    {
      "permalink": "https://matrix.to/#/!roomid:example.org/$eventid",
      "reaction_count": 42
    }
  ]
}
```

Rules:
- `top_emojis`:
  - Sorted descending by `count`
  - Limited to top N (default: 5)
- `top_messages`:
  - Sorted descending by `reaction_count`
  - Limited to top N (default: 5)
  - Must reference **messages sent by the account**
  - `permalink` must be a valid matrix.to URL
  - No message content, event IDs, or timestamps are exposed
- `top_messages` is rendered only in `full` mode (see Render modes, §7)

---


### 7. Created Rooms

Describes rooms **created by the account during the year**.

This section contains **counts only**. No room identifiers or names are ever included.

This section is rendered only in `full` mode (see Render modes, §7).

```json
"created_rooms": {
  "total": 2,
  "dm_rooms": 0,
  "public_rooms": 1,
  "private_rooms": 1
}
```

Rules:
- Only rooms created by the account during the year are counted
- No room IDs, names, or permalinks are allowed
- `dm_rooms`, `public_rooms`, and `private_rooms` are optional but recommended
- Counts must sum consistently with `total` when present

---


### 8. Threads

Describes the account's activity in threads (`m.thread` relations) during the window.

```json
"threads": {
  "messages": 140,
  "share": 0.03,
  "started": 12,
  "replied_in": 31,
  "replies_received": 96,
  "busiest_thread": {
    "permalink": "https://matrix.to/#/!roomid:example.org/$rootid",
    "replies": 42
  },
  "top_rooms": [
    {
      "name": "Project X",
      "messages": 60,
      "permalink": "https://matrix.to/#/!roomid:example.org"
    }
  ]
}
```

| Field | Meaning |
|---|---|
| `messages` | Messages sent by the account in threads |
| `share` | `messages` / `summary.messages_sent` (0–1, 2 decimals) |
| `started` | Messages sent by the account in the window that became a thread root with at least one reply in the window |
| `replied_in` | Threads the account sent at least one message in |
| `replies_received` | Messages from others in the threads counted in `started` |
| `busiest_thread` | Thread with the most replies (from anyone) among those counted in `started` or `replied_in`; ties go to the smallest permalink |
| `top_rooms` | Rooms ranked by the account's thread messages, descending, top 5; ties go to the smallest room ID |

Rules:
- The section is omitted when `messages` and `started` are both zero; other counts of zero are omitted
- A thread reply is a message (as counted in `summary.messages_sent`) whose `m.relates_to` has `rel_type: m.thread`; edits and reactions inside threads are not replies
- Counts cover undecryptable messages too: the thread relation of an encrypted event stays in clear text
- `busiest_thread.permalink` points at the thread root, like `reactions.top_messages`: no content, no timestamp
- `top_rooms` entries follow `rooms.top` rules (room names may be omitted)

Limits (polite, incremental crawl: see AGENTS.md golden rules 1 and 5):
- Counted from the room timeline the crawl already paginates (`/messages` returns in-thread events). No `/threads` or `/relations` request, no thread subscription
- Only replies inside the window count: replies after the window end are not seen, and a root older than the window start is not known to be the account's, so it counts in `replied_in` but not in `started`
- Server-side thread summaries (`unsigned.m.relations.m.thread`) are not used: they count replies of all time and are frozen at fetch time in the local store
- Redacted thread messages lose their relation and are not counted

---


### 9. Fun

Optional, playful statistics about the user's own messages in the window.

```json
"fun": {
  "longest_streak_days": 15,
  "longest_break_days": 9,
  "favorite_weekday": "Thursday",
  "weekend_share": 0.18,
  "night_owl_share": 0.04,
  "longest_message_chars": 1024,
  "average_message_chars": 58,
  "replies_sent": 812,
  "edits": 96,
  "images_sent": 64,
  "videos_sent": 5,
  "audio_sent": 12,
  "files_sent": 20,
  "reactions_given": 430,
  "favorite_reaction": "👍",
  "lurking_rooms": 7,
  "encrypted_share": 0.82
}
```

| Field | Meaning |
|---|---|
| `longest_streak_days` | Most consecutive days with at least one message |
| `longest_break_days` | Most consecutive days without a message, between two active days |
| `favorite_weekday` | English weekday with the most messages; ties go to the earliest in the week (Monday first) |
| `weekend_share` | Share of messages sent on Saturday or Sunday (0–1) |
| `night_owl_share` | Share of messages sent between 00:00 and 05:59 local time (0–1) |
| `longest_message_chars` | Longest decrypted text, notice or emote body, in characters, reply fallback removed |
| `average_message_chars` | Average length of those bodies, rounded |
| `replies_sent` | Messages with an `m.in_reply_to` relation (outside threads) |
| `edits` | `m.replace` events sent, including undecryptable ones |
| `images_sent`, `videos_sent`, `audio_sent`, `files_sent` | Decrypted messages by `msgtype` |
| `reactions_given` | `m.reaction` events sent |
| `favorite_reaction` | Emoji the user reacted with most; ties go to the smallest string |
| `lurking_rooms` | Rooms with messages from others in the window but none from the user |
| `encrypted_share` | Share of the user's messages that were encrypted (0–1) |

Rules:
- All fields are optional; counts of zero are omitted, shares are present whenever `messages_sent > 0`
- Shares are rounded to 2 decimals
- Content-based fields (`*_chars`, media counts, replies) only cover messages this device could decrypt
- Message lengths are aggregates: no body ever reaches the stats file

---

## 5. Extensibility

- `schema_version` must be incremented for any schema changes
- **No backward compatibility guarantee:** stats JSON and renderers are regenerated on each change
- New fields may be added or modified without compatibility concerns
- Renderers must ignore unknown fields for forward compatibility


---


## 6. Determinism & Stability

Given the same event set:

- Stats output must be deterministic
- Ordering of arrays must be stable
- Floating-point values must be rounded consistently

---

## 7. Renderer Contract

Renderers:

- Consume only the stats object defined here
- Must not require raw events
- Must gracefully handle missing sections

### Render modes

Renderers support two modes. The stats file is the same in both; the mode only changes what is shown.

- **Minimal** (default): core stats only.
- **`full`** (`--full`): core stats plus the extended stats:
  - `summary.dm_rooms`, `summary.public_rooms`, `summary.private_rooms`
  - `rooms.messages_by_room_type`
  - `reactions.top_messages`
  - the whole `created_rooms` section

Every other field is core. Summary, Rooms, Reactions and Created Rooms in §4 mark these fields; this list is authoritative.

The `card` renderer (a shareable summary SVG) shows a few core counts only and no names, room names or user ID, so both modes give the same card.

---

## 8. Agent Guidelines

When generating or modifying stats code:

- Follow this spec exactly
- Prefer adding fields over changing semantics
- Treat this file as the source of truth


---

## Appendix A — JSON Schema

The machine-readable JSON Schema (Draft-07) is available in [stats_schema.json](stats_schema.json).

This schema can be used for:
- Runtime validation in code
- Code generation (schema → types)
- IDE autocomplete and validation
- Testing fixture validation

