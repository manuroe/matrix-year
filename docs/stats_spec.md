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

Homeserver names (`federation.top_servers`) and space names (`spaces.top`) may appear in stats and in private reports (md, html, details); never on the shareable cards. User IDs of other people never appear.

Per-day counts (`activity.by_date`) are allowed: a count per local date is a coarse bucket, never a timestamp of one message.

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
  "days_active": 220,
  "undecrypted_events": 17
}
```

`undecrypted_events` (optional): in-window events, from anyone, that this device still could not decrypt when the crawl ran (UTDs). A snapshot: keys may arrive later and a re-crawl lowers it.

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
  "by_weekday": { "Mon": 780, "Tue": 790, "Wed": 800, "Thu": 810, "Fri": 782, "Sat": 480, "Sun": 390 },
  "by_day": { "01": 42, "02": 68 },
  "by_hour": { "00": 42, "21": 612, "22": 580 },
  "by_date": { "2026-10-21": 45, "2026-10-23": 38 }
}
```

`by_date`: `YYYY-MM-DD` to message count, local dates, zero days omitted. `year` scope only (the year calendar); not emitted for `life`.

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

`messages_by_room_type_by_period` (optional, year and life windows only):
- Same split as `messages_by_room_type`, keyed by `YYYY-MM` in a year window and by `YYYY` in a life window; absent in month, week and day windows
- Per type, the periods sum to `messages_by_room_type`
- Used by the web app only

`top_by_type` (optional, every window):
- `{ "dm": [...], "private": [...], "public": [...] }`, each a list of `top`-shaped entries for the rooms of that type, up to 5, sorted descending by `messages`
- `percentage` is the share of all messages sent in the window (`summary.messages_sent`), not of the room type
- Used by the web app only

Rules for `top`:
- Includes **DM**, **private**, and **public** rooms
- Sorted descending by `messages` (sent by the account)
- Limited to top N (default: 5)
- `permalink` is required (matrix.to URL)
- Room names may be omitted for privacy

---


Room versions are top-level `room_versions`, not `rooms.versions`: `rooms` is absent when the account sent nothing, while the joined rooms still have versions. See "Room versions" in §12.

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

`given_top_by_period` (optional, year and life windows only):
- Emoji to period to count of reactions the account gave, keyed by `YYYY-MM` in a year window and `YYYY` in a life window
- Holds the window's top 3 emojis the account reacted with (ties: higher count, then emoji ascending); periods with no reaction are omitted
- Used by the web app only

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
  "text_sent": 4714,
  "voice_sent": 9,
  "stickers_sent": 14,
  "polls_started": 2,
  "locations_sent": 1,
  "unopened_rooms": 6,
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
| `images_sent`, `videos_sent`, `audio_sent`, `files_sent` | Decrypted messages by `msgtype`; `audio_sent` excludes voice messages |
| `text_sent` | Decrypted messages with msgtype `m.text`, `m.notice` or `m.emote` |
| `voice_sent` | `m.audio` messages with the MSC3245 voice marker (`org.matrix.msc3245.voice`) |
| `stickers_sent` | `m.sticker` events |
| `polls_started` | `m.poll.start` and `org.matrix.msc3381.poll.start` events |
| `locations_sent` | Decrypted messages with msgtype `m.location` |
| `unopened_rooms` | Joined rooms where others posted in the window, the account posted nothing, and neither its read marker (`m.fully_read`) nor any of its read receipts (public or private, unthreaded or main thread) is dated at or after the oldest in-window message from others. A marker has no time of its own: the time of the event it points to is looked up in the local event cache only, and an unknown event does not count as opened. Only present when the window includes today (the store keeps only the latest receipt and marker per room), and omitted when 0 |
| `reactions_given` | `m.reaction` events sent |
| `favorite_reaction` | Emoji the user reacted with most; ties go to the smallest string |
| `lurking_rooms` | When `unopened_rooms` is present: rooms with messages from others and none from the user, minus the never-opened ones ("read, silent"). Otherwise (past windows): rooms with messages from others in the window but none from the user |
| `encrypted_share` | Share of the user's messages that were encrypted (0–1) |
| `messages_removed` | `{ "own", "others" }`: messages from the window (not reactions or edits) removed by the account (`own`) or removed by the account as moderator (`others`), read from the removed events themselves (a removed event keeps its type, sender and `redacted_because`). Absent when both are 0 |
| `encrypted_by_period` | Encrypted messages sent per period, keyed by `YYYY-MM` in a year window and `YYYY` in a life window; absent otherwise. Each value is at most the period's `activity` count. Used by the web app only |

Rules:
- All fields are optional; counts of zero are omitted, shares are present whenever `messages_sent > 0`
- Shares are rounded to 2 decimals
- Content-based fields (`*_chars`, media counts, replies) only cover messages this device could decrypt
- Message lengths are aggregates: no body ever reaches the stats file

---

### 10. Calls

Optional. Counts and minutes only: no times, no participants.

```json
"calls": {
  "total": 14,
  "minutes": 380,
  "element_call": { "calls": 9, "minutes": 260, "dm": 5, "group": 4 },
  "legacy": { "calls": 4, "minutes": 120 },
  "jitsi_started": 1,
  "longest_minutes": 45,
  "minutes_by_bucket": { "2026-W06": 20, "2026-W47": 45 }
}
```

| Field | Meaning |
|---|---|
| `total`, `minutes` | Across `legacy` and `element_call` (`jitsi_started` has no duration, so it adds to `total` only) |
| `legacy` | 1:1 calls (`m.call.invite` / `answer` / `hangup`, decrypted in E2EE rooms) the account took part in: answered, by or to the account. Minutes run from answer to hangup |
| `element_call` | MatrixRTC memberships of the account, join to leave per call, split `dm` / `group` by room kind. Counts every format seen: per-user state events with a `memberships` array, per-device state events (`m.call.member`, `org.matrix.msc3401.call.member`) and MSC4354 sticky `m.rtc.member` events |
| `jitsi_started` | Jitsi widget state events (`im.vector.modular.widgets`) sent by the account. No duration |
| `longest_minutes` | The longest single call's whole minutes (legacy and Element Call, by the same duration rules; Jitsi has none). Omitted without a call with a duration |
| `minutes_by_bucket` | Bucket key to minutes, for the Calls card waveform: ISO week `YYYY-Www` in a year window, day `YYYY-MM-DD` in a month or week window, hour `HH` in a day window, month `YYYY-MM` in a life window; local time. A call counts in the bucket it started; minutes are whole minutes per bucket, so their sum may differ from `minutes` by rounding. Empty buckets omitted |
| `by_period` | `{ "count", "minutes" }` per period, keyed by `YYYY-MM` in a year window and `YYYY` in a life window; absent otherwise. A call counts in the period it started. Minutes are whole minutes per period, so their sum may differ from `minutes` by rounding. Used by the web app only |

Rules:
- An answered legacy call with no hangup ends 4 h after the answer. An Element Call membership with no leave ends at its `expires` (ms after the join; 4 h when absent). Either way it ends at the window end or now at the latest
- Several devices of the account in one call count once. A call started before the window start is not counted
- Counts of zero are omitted

---

### 11. Federation

Optional. How far the account's rooms reach across Matrix: people and homeservers, counts only. Server name = the part of a user ID after the first `:`; no user ID is stored.

```json
"federation": {
  "people": { "start": 1105, "end": 1412 },
  "servers": { "start": 46, "end": 58 },
  "own_server_people": 537,
  "top_servers": [
    { "server": "matrix.org", "people": 579, "messages_received": 1688 }
  ],
  "people_wrote": 312,
  "reach": { "people": 1240, "servers": 51, "own_server_people": 486 },
  "people_by_period": { "2026-01": 1105, "2026-12": 1412 },
  "servers_by_period": { "2026-01": 46, "2026-12": 58 },
  "people_wrote_by_period": { "2026-01": 41, "2026-12": 312 },
  "reach_by_period": { "2026-01": { "people": 610, "servers": 31 } },
  "approximate_rooms": 3
}
```

| Field | Meaning |
|---|---|
| `people` | Connected people: every member (joined, not the account) of the counted rooms, deduplicated across rooms. `start` is the level at the window start (absent for a life window), `end` at its end |
| `servers` | Servers of the connected people, `start` / `end` as above |
| `own_server_people` | Connected people (end) on the account's own server |
| `top_servers` | Up to 10 servers by connected people (end), ties by server name; `messages_received` counts messages from people on that server in the window. Rendered only in `full` mode (§7) |
| `people_wrote` | Distinct senders other than the account of messages in the window |
| `reach` | Today's members (not the account) of the rooms where the account sent at least one message during the window, each counted once: `people`, their `servers`, and how many are on the account's own server (`own_server_people`; the rest are elsewhere) |
| `people_by_period`, `servers_by_period` | Connected people / servers at the end of each period, keyed by `YYYY-MM` in a year window and `YYYY` in a life window; absent otherwise. Used by the web app only |
| `people_wrote_by_period` | People who wrote so far in the window (running total), same keys. Used by the web app only |
| `reach_by_period` | `{ "people", "servers" }` reached so far (running totals), same keys. Used by the web app only |
| `approximate_rooms` | Joined rooms counted with today's members at both ends because their membership could not be rewound (crawl did not reach the window start or end, room skipped or failed). Omitted when 0 |

Definitions:
- **End of the window:** today's member lists for a window that includes today; for a past window, today's lists rewound through the membership events after the window end. **Start:** the end lists rewound through the membership events inside the window. **End of each period:** the end lists rewound to that period's end
- **Rooms counted:** today's joined rooms (rooms the account has left are not visible). At the start, only rooms where the account's own membership was `join`
- Zero values are omitted except the required `people`, `servers`, `own_server_people` and `top_servers`

Rules:
- `servers` never exceeds `people`; `own_server_people` never exceeds `people.end`
- Shareable cards show counts only, never server names

---

### 12. Spaces

Optional. Joined spaces and room versions, from room state. Counts and layout only on cards; space names only in details and md/html.

```json
"spaces": {
  "total": 7,
  "depth": 3,
  "rooms": 12,
  "rooms_in_space": 9,
  "rooms_in_several": 1,
  "messages_in_space": 1962,
  "joined": 2,
  "joined_months": [ { "month": "2026-02", "name": "FOSDEM" } ],
  "by_period": { "2026-01": 5, "2026-12": 7 },
  "tree": [ { "rooms": 2, "subs": [ { "rooms": 2, "subs": [ { "rooms": 1 } ] } ] } ],
  "top": [ { "name": "Open Source Club", "rooms": 5, "messages": 1204, "subs": [ { "name": "Dev", "rooms": 3, "messages": 980 } ] } ]
},
"room_versions": { "10": 14, "11": 6 }
```

| Field | Meaning |
|---|---|
| `spaces.total` | Spaces you're in: joined spaces, sub-spaces included |
| `spaces.depth` | Levels deep: the deepest level drawn in the visit-once tree (see Tree below), the top level counting as 1 |
| `spaces.rooms` | Joined rooms, DMs included, spaces excluded; equals `account.rooms_total` |
| `spaces.rooms_in_space` | Rooms listed by any joined space at any depth, each counted once. Rooms on their own = `rooms` - `rooms_in_space` |
| `spaces.rooms_in_several` | Rooms listed by two or more spaces. Omitted when 0 |
| `spaces.messages_in_space` | The account's messages in the window in rooms in a space, each room counted once. Omitted when 0 |
| `spaces.joined` | Spaces (sub-spaces included) whose own join falls in the window; absent in a life window |
| `spaces.joined_months` | `{ "month": "YYYY-MM", "name" }` of each join in the window, sorted by month then name. Names: details and md/html only |
| `spaces.by_period` | Spaces you're in at the end of each period, keyed by `YYYY-MM` in a year window and `YYYY` in a life window; absent otherwise. Rewound through the account's own joins and leaves in spaces: each space counts from its latest in-window own join, so a space left and rejoined within the window counts from the rejoin |
| `spaces.tree` | Anonymous nested layout for the card: `{ "rooms": n, "subs": [...] }`. `rooms` = the space's own rooms, not its sub-spaces'. Siblings sorted by distinct rooms in their subtree, descending; at most 3 levels (deeper spaces fold into their level-3 ancestor); each room counted once, in the first space listing it (depth-first) |
| `spaces.top` | Up to 8 top-level spaces by the account's messages in rooms in their whole subtree in the window (ties by name): `rooms` = distinct rooms in the subtree, `messages` as for `messages_in_space`, and up to 2 `subs` of the same shape (no further `subs`), the biggest sub-spaces. Names are shown in details and md/html only |
| `room_versions` | Room version to number of joined rooms: `room_version` of each room's create event, `1` when absent. Top level, not under `rooms` (see §5) |

Definitions:
- **Spaces are never rooms in the reports.** They show only in `spaces`, never in room counts, top or active rooms, room types, created rooms, room versions, federation members or `my status`
- **Tree:** a joined space's children are its `m.space.child` state keys with a non-empty `via`. A joined space child is a sub-space, a joined room child is one of its rooms, children not joined are ignored. Top-level spaces are joined spaces no other joined space lists. Each space is visited once, so cycles and a sub-space with two parents are safe
- Membership is today's: spaces and rooms the account has left are not visible, and a past window is not rewound for spaces
- A space whose timeline could not be crawled back to the window start counts as not joined in the window
- A display-name change in a space is not a join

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
  - `federation.top_servers`

Every other field is core. Summary, Rooms, Reactions and Created Rooms in §4 mark these fields; this list is authoritative.

The `card` renderer (shareable SVG cards) shows counts regardless of `--full`, including fields extended in md/html (`rooms.messages_by_room_type`, `created_rooms`), and never names, room names or user ID, so both modes give the same cards.

The `detail` renderer (web only: the per-card details of the web app's deck) takes no mode and always shows the extended fields, as the web app always renders full.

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

