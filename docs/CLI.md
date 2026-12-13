# CLI Documentation

This document describes the command-line interface for `my` (matrix-year).

## Commands

### `login` / `logout`

Authenticate a Matrix account and securely store credentials.

**Usage:**
```bash
my login [--user-id <@alice:example.org>]
my logout [--user-id <@alice:example.org>]
```

**Login Behavior:**
- Displays existing logged-in accounts for reference (if any).
- Prompts for homeserver, username and password to add a new account. The homeserver can be left empty when the user ID is complete (`@alice:example.org`).
- Stores credentials locally in `.my/accounts/<account>/meta/credentials.json` with restricted permissions (owner read/write only on Unix).
- Persists session metadata to `.my/accounts/<account>/meta/session.json` and restores sessions automatically on subsequent runs.
- If cross-signing is enabled and the new device is unverified, offers emoji verification (the request goes to all your other devices, like Element), the recovery key, or skipping.
- Supports multiple accounts: run `my login` again to add another.

**Logout Behavior:**
- `--user-id` is optional. If omitted, uses the only account or prompts to select from existing accounts.
- Asks for user confirmation displaying the user ID(s) before proceeding.
- Removes stored credentials and deletes local account data from `.my/accounts/<account>/`.

**Examples:**
```bash
my login --user-id @alice:example.org
my logout --user-id @alice:example.org
```

### Window Command (Shorthand)

Crawl and render a time window for a single account in one command. This is a convenient shorthand for running `my crawl <window>` followed by `my render --stats <stats_file>`.

**Usage:**
```bash
my <window> [--user-id <@alice:example.org>] [--formats <list>] [--output <dir>] [--full]
```

**Arguments:**
- `<window>` — Temporal scope (e.g., `2026`, `2026-03`, `2026-W12`, `2026-03-15`, `life`).

**Options:**
- `--user-id <@alice:example.org>` — (Optional) Target a specific account. If omitted, prompts for selection.
- `--formats <list>` — Comma-separated list of formats: `md` (default), `html` and `card`. Unknown formats are skipped with a warning.
- `--output <dir>` — Output directory for generated reports. Defaults to current directory.
- `--full` — Also render extended stats (see [Render modes](#render-modes)). Off by default.

**Behavior:**
1. **Selects a single account** via interactive prompt (if multiple exist) or `--user-id` flag.
2. **Crawls** the specified window for that account.
3. **Generates stats** file at `{account_dir}/stats-{window}.json`.
4. **Renders** in specified formats to the output directory.

**Examples:**

Crawl and render year 2026:
```bash
my 2026
```

Crawl and render for specific account:
```bash
my 2026 --user-id @alice:example.org
```

Crawl, render, and specify output directory:
```bash
my 2026 --output reports
my 2026 --user-id @alice:example.org --output reports
```

Crawl and render specific formats:
```bash
my 2026 --formats md,html
my 2026 --formats md --output reports
```

Include extended stats:
```bash
my 2026 --full
```

Other windows:
```bash
my 2026-03        # Month
my 2026-W12       # Week  
my 2026-03-15     # Day
my life           # Entire history
```

**Note:** Unlike `my crawl`, the window command only processes **one account** per invocation to ensure a clear crawl→render workflow.

### `status`

Show local state for logged-in Matrix accounts: which credential files are present, cross-signing state, and crawl progress.

**Usage:**
```bash
my status [--list] [--user-id <@alice:example.org>]
```

**Options:**
- `--list` — Show detailed room listing with crawl status for each room.
- `--user-id <@alice:example.org>` — (Optional) Target a specific account. If omitted, uses the only account or prompts to select from existing accounts.

**Behavior:**

Without `--list`, for each selected account (printed to stdout):
- User ID and account directory
- `✓ Session and credentials`, or `✗ Missing: …` naming what is missing
- Whether this device is verified (restores the SDK client); an unverified device gets a hint: `my logout`, then `my login`
- Number of crawled rooms, and how many were crawled back to their creation
- Crawled history: oldest to newest crawled event

With `--list`:
- Shows all rooms with their crawl metadata.
- Each room displays:
  - Status symbol (`○` virgin, `✓` success, `⠧` in progress, `✗` error)
  - Room name (truncated to 40 display columns)
  - Event counts (total and user-sent)
  - Oldest event timestamp
  - `💯` indicator for fully crawled rooms (reached room creation)
- Rooms are sorted by status priority: virgin → success (fully crawled first) → in-progress → error
- Proper Unicode-aware alignment for room names with emoji or multi-byte characters

**Examples:**
```bash
my status
my status --list
my status --list --user-id @alice:example.org
```

### `crawl`

Download Matrix messages from your joined rooms into the local SDK database. The crawl command uses **sliding sync** for efficient room discovery and paginated timeline access to incrementally fetch historical messages.

**Usage:**
```bash
my crawl <window> [--user-id <@alice:example.org>]
```

**Arguments:**
- `<window>` — (Mandatory) Temporal scope for crawling. Accepts:
  - `2026` — Calendar year (e.g., all of 2026)
  - `2026-03` — Month (e.g., March 2026)
  - `2026-W12` — ISO week (e.g., week 12 of 2026)
  - `2026-03-15` — Specific day
  - `life` — All messages from epoch onward (entire message history)
- `--user-id <@alice:example.org>` — (Optional) Crawl a specific logged-in account. If omitted, uses the only account or prompts to select one or more.

**Behavior:**
- **Stage 1:** Discovers rooms via sliding sync (growing mode, batch size 50, 1 event per room to capture latest).
- **Stage 1b:** Reads the member list of every joined room that has none saved ("Reading room members", a bar on a terminal): one read-only `GET /joined_members` per room, 8 at a time. On a first crawl that is every room. Lists are kept encrypted in the SDK state store (`my reset` clears them).
- **Stage 2:** Paginates backward through historical events for rooms that need data within the window (batches of 100, parallel with 8 concurrent rooms). A room with no new event since the last crawl of the same window is not read again: its counts come from the room cache, kept encrypted in the SDK state store (`my reset` clears it).
- **Stage 3:** Reads the joined spaces ("Reading spaces…") with the same pagination and room cache as rooms, to find when the account joined each one in the window. Spaces never count as rooms. Then updates the member lists of the joined rooms ("Reading room members" again) from the membership events pagination read. A list is read again only when the room changed and this crawl's events do not reach back to the last list.
- **Stage 4:** Builds account-level statistics from crawled events and saves to `.my/accounts/<account>/stats-<window>.json`.
- Shows live progress: an overall bar, then one spinner per room being crawled with its event count and how far back it has fetched, then a summary line. Rooms taken from the room cache count as done.
- Progress goes to stderr; the stats and report paths go to stdout.
- Stores all events in the SDK's encrypted SQLite database automatically.
- Generates comprehensive statistics (temporal activity, room rankings, reactions, etc.) saved as JSON.

**Sync Lifecycle:**
- A single sliding sync session runs during crawl execution to discover rooms and capture latest events; behavior is the same for current and historical windows.

**Examples:**

Crawl a year:
```bash
my crawl 2026
```

Crawl a specific month:
```bash
my crawl 2026-03
```

Crawl a specific week:
```bash
my crawl 2026-W12
```

Crawl a specific day:
```bash
my crawl 2026-03-15
```

Crawl entire message history:
```bash
my crawl life
```

Crawl a specific account (if multiple are logged in):
```bash
my crawl 2026 --user-id @alice:example.org
```


### `reset`

Delete crawled data (crawl metadata, SDK room state, event and media caches) so the next crawl refetches it. Asks for confirmation. Keeps credentials and this device's encryption keys: the device stays logged in and verified.

**Usage:**
```bash
my reset [--user-id <@alice:example.org>]
```

**Arguments:**
- `--user-id <@alice:example.org>` — (Optional) Reset a specific logged-in account. If omitted, prompts to select from existing accounts.


If omitted and several accounts exist, prompts to select one or more.

**Examples:**

Reset (prompts if several accounts exist):
```bash
my reset
```

Reset a specific account:
```bash
my reset --user-id @alice:example.org
```

### `render`

Generate windowed reports (year, month, week, day, life) in one or more formats from a stats file.

**Usage:**
```bash
my render --stats <path> [--formats <list>] [--output <dir>] [--full]
```

**Options:**
- `--stats <path>` — (Required) Path to JSON stats file. The stats file contains all necessary metadata (scope, window, account info).
- `--formats <list>` — Comma-separated list of formats: `md` (default), `html` and `card`. Unknown formats are skipped with a warning.
- `--output <dir>` — Output directory for generated reports. Defaults to current directory.
- `--full` — Also render extended stats (see [Render modes](#render-modes)). Off by default.

**Behavior:**
- Loads stats from the provided file path. A stats file of another schema version is rejected: `This stats file is schema v3; this version of my reads v4. Scan the period again.` (crawl the window again to get a current one).
- Generates reports in requested formats: `md` (Markdown) and `html` (one self-contained page laid out like an annual report: inline CSS and SVG charts, no script, no external fonts or images; follows the system light/dark setting and prints cleanly).
- `card` writes a shareable deck of nine self-contained 1080×1920 SVG cards in pillar order: messaging (what, when, who with your persona, how, with whom), calls, community (spaces; where: the servers of the people in your rooms) and a closing card, as ten files: card 9 comes in two alternatives, `poster` and `terminal`. A card with nothing to show is left out. Counts only (no room names, DM partners, server names, user ID or display name), safe to post publicly. The deck is the same with or without `--full`.
- Reports show calls, message types (images, videos, voice messages, files, stickers, polls, locations), UTDs (in-window events, from anyone, this device could not decrypt) and, for current windows, rooms never opened, with or without `--full`. The HTML report adds a year calendar for year windows.
- Filenames are auto-generated based on scope from the stats file, with the format as extension (`.md`, `.html`); `card` appends `-card-<n>-<name>.svg` per card:
  - Year: `my-year-2026.md`
  - Month: `my-month-2026-03.md`
  - Week: `my-week-2026-W12.md`
  - Day: `my-day-2026-03-15.md`
  - Life: `my-life.md`
  - Cards: `my-year-2026-card-1-what.svg` … `my-year-2026-card-5-with-whom.svg`, `my-year-2026-card-6-calls.svg`, `my-year-2026-card-7-spaces.svg`, `my-year-2026-card-8-where.svg`, `my-year-2026-card-9-poster.svg`, `my-year-2026-card-9-terminal.svg`

**Examples:**

Render from stats file to current directory:
```bash
my render --stats examples/stats/example-stats.json
```

Render to specific output directory:
```bash
my render --stats examples/stats/example-stats.json --output reports
```

Render specific formats:
```bash
my render --stats examples/stats/example-stats.json --formats md,html
my render --stats examples/stats/example-stats.json --formats card
```

Render different windows:
```bash
my render --stats examples/stats/example-stats-2026-03.json
my render --stats examples/stats/example-stats-2026-W12.json
my render --stats examples/stats/example-stats-2026-03-15.json
my render --stats examples/stats/example-stats-life.json
```

#### Render modes

Reports are minimal by default: they show the core stats. `--full` adds the extended stats that [stats_spec](stats_spec.md) marks as `full`-only, in every format:
- DM, public and private room counts in the summary
- Messages by room type
- Most reacted messages
- Rooms you created
- Top servers of the people in your rooms (Federation)

The stats file always holds everything; the mode only changes what the report shows.

**Sample outputs** (rendered with `--full`, so they show every section):
- [examples/output/my-year-2026.md](examples/output/my-year-2026.md)
- [examples/output/my-month-2026-03.md](examples/output/my-month-2026-03.md)
- [examples/output/my-week-2026-W12.md](examples/output/my-week-2026-W12.md)
- [examples/output/my-day-2026-03-15.md](examples/output/my-day-2026-03-15.md)
- [examples/output/my-life.md](examples/output/my-life.md)
- Each has an `.html` twin, e.g. [examples/output/my-year-2026.html](examples/output/my-year-2026.html), and a card deck, e.g. [examples/output/my-year-2026-card-1-what.svg](examples/output/my-year-2026-card-1-what.svg)

---

## Development

### Running with Cargo

During development, you can run commands directly using `cargo run`:

```bash
cargo run -- render --stats examples/stats/example-stats.json
```

The `--` separator tells Cargo to pass all following arguments to the `my` binary.

### Integration Tests

The project includes integration tests that validate the login and cross-signing flow. To run them:

**Setup credentials:**

1. Copy the template: `cp .env.template .env`
2. Edit `.env` with your test account credentials
3. Load variables: `source .env`

**Run integration tests:**

```bash
(set -a && source .env && set +a && cargo test --test integration_login -- --ignored --nocapture)
```

**Note:** Never commit the `.env` file as it contains sensitive credentials. Only `.env.template` should be committed.
