# AGENTS.md

`matrix-year` (CLI `my`): Rust CLI that crawls one's own Matrix account and renders a year/month/week/day/life recap. Local-first; nothing leaves the machine.

User-facing commands: `my --help`, [docs/CLI.md](docs/CLI.md). Stats contract: [docs/stats_spec.md](docs/stats_spec.md) + [docs/stats_schema.json](docs/stats_schema.json).

## Golden rules

Break one only with the user's explicit agreement.

1. **Read-only on the account.** `my` never changes what the user or anyone else sees on Matrix: no room events (messages, reactions, edits, redactions), no read receipts, typing or presence, no joins, leaves or invites, no profile, room-state or account-data changes. The only allowed server writes concern `my`'s own device: creating it at login, the E2EE key uploads and verification needed to decrypt, uploading this device's room keys to the user's existing key backup (the SDK does it once the backup key is imported, like every client), and deleting it at logout. `clippy.toml` (`disallowed-methods`) blocks the known write APIs; add any new one you meet.
2. **Never touch the user's E2EE setup.** No cross-signing bootstrap or reset, no creating or resetting key backup or recovery, no auto-accepting verification requests. These break encryption on the user's other devices.
3. **Secrets stay in memory or `meta/credentials.json`** (CLI) **or localStorage `matrix-year-session`** (web app, see [docs/web.md](docs/web.md) "How `my` stores secrets"). Access tokens, store passphrases and recovery keys never reach logs, errors, stats or reports. Recovery keys are used during login and dropped. Mind SDK debug/trace output in `sdk_logs/sdk.log`.
4. **Message content stays in the SDK encrypted store.** Stats and reports hold aggregates only: no message bodies, media URLs or per-message timestamps (stats_spec §2). Room names and DM partners' names may appear in reports. Homeserver names may appear in stats and private reports, never on cards.
5. **Polite client.** Crawls are incremental and resumable: never refetch what is already crawled, bound request concurrency, back off on rate limits. No background or scheduled crawling.
6. **Only the user's homeserver.** No telemetry, analytics or third-party services. Rendered outputs are self-contained: no external fonts, CDN assets or remote images.
7. **Tests never touch a real account by default.** Unit tests are offline. The live integration test is `#[ignore]`d, opt-in, and runs against a throwaway account: it creates and deletes real devices.

## Pipeline

```text
homeserver → crawl (sliding sync + event cache) → SDK store → stats-<window>.json → renderers
```

`my crawl <window>` runs discovery, pagination, then builds stats. `my render --stats <file>` turns a stats file into reports. `my <window>` does both for one account.

## Invariants

- **Crawl/render separation.** Renderers take a `Stats` value and produce output. They never touch the Matrix SDK, the crawl DB, or the network, and never mutate stats. Same stats in → same bytes out.
- **Raw events stay raw.** Events live only in the matrix-rust-sdk encrypted store. Crawl reads and aggregates them; it never rewrites or copies message content.
- **Stats are derived.** Deterministic and recomputable from the SDK store. They hold aggregates only: no message bodies, media URLs, or per-message timestamps (see stats_spec §2).
- **Room cache.** `crawl::room_cache` keeps each room's per-window aggregates (`DetailedPaginationStats`) in the SDK state store's custom values, so a later crawl of the window skips rooms whose latest event (from discovery) is unchanged. One code path for CLI and web (`crawl::crawl_room`). Only complete entries are stored: the crawl reached the window start or the room creation, and every in-window event decrypted. Stats must come out identical with or without it. `crawl_room` reads the read receipts and `m.fully_read` marker (`opened`, for silent rooms of a window that includes today) on both paths, never from the cache. Entries are dropped on `room_cache::VERSION`, `stats::SCHEMA_VERSION` or local UTC offset change: bump `VERSION` when the aggregation changes without a schema change. Member snapshots (`crawl::members`) live in the same encrypted custom values, keyed by room only; refreshed from paginated membership events, refetched (`GET /joined_members`, read-only) only when not covered.
- **Stats spec is the contract.** A change to stats fields touches, together: `docs/stats_spec.md`, `docs/stats_schema.json`, `src/stats.rs`, `src/commands/crawl/stats_builder.rs`, the renderer, and `examples/`. Bump `schema_version` on schema change; no backward compatibility is kept.
- **Render modes.** Every renderer takes `full: bool` (`--full`, off by default). Extended fields, listed in stats_spec §7 "Render modes", render only when it is true, in every format; a new extended field goes on that list. Committed examples are rendered with `--full`. Exception: the web-only `detail` renderer takes no mode and always renders extended fields, as the web app always renders full.
- **Account isolation.** Each command acts on accounts chosen via `AccountSelector`; one account's code path never reads another account's dir.
- **Shared code builds for wasm.** The web app (`web/`, [docs/web.md](docs/web.md)) builds every module not marked `#[cfg(not(target_family = "wasm"))]`. Crates those modules use go in `[dependencies]`; CLI-only crates in the `cfg(not(target_family = "wasm"))` section of `Cargo.toml`. There, call `.anyhow()` (`sdk::SdkResultExt`) on SDK results before `?` or `.context()`: on wasm SDK errors are not `Send + Sync`.

## Data layout

Root is `$MY_DATA_DIR`, else `./.my` (relative to cwd, not `$HOME`). Account dir name is the user ID with `:` → `_`.

```text
.my/
├── global/preferences.json           # last account selection (AccountSelector)
└── accounts/@alice_example.org/
    ├── meta/credentials.json         # tokens + SDK store passphrase (0600) — only via secrets::AccountSecretsStore
    ├── meta/session.json             # SDK session restore data
    ├── sdk/                          # matrix-rust-sdk SQLite stores (events, crypto; the state store also holds the room cache)
    ├── db.sqlite                     # crawl coverage per room, for `decision` and `my status` — only via commands::crawl::db
    ├── sdk_logs/sdk.log              # tracing output, appended forever
    └── stats-<window>.json           # crawl output, render input
```

`my reset` deletes `db.sqlite` and the SDK state (with the room cache), event-cache and media stores; it keeps `meta/` and `sdk/matrix-sdk-crypto.sqlite3` (this device's keys: deleting them breaks the still-logged-in device). `my logout` deletes the whole account dir.

## Code map

- `src/main.rs` — clap CLI, window shorthand, render dispatch, stats file writing.
- `src/commands/<cmd>` — one module per command; grow a file into a folder when it needs submodules.
- `src/commands/crawl/` — `discovery` (sliding sync), `decision` (skip/paginate per room), `room_cache`, `pagination`, `members` (joined members, room versions), `spaces` (joined spaces, read through `crawl_room` for join times, never counted as rooms), `federation` (people, servers, spaces and room versions stats), `stats_builder`.
- `src/commands/render/` — one file per format: `md`, `html`, `card` (nine-card shareable deck of 1080×1920 SVGs in pillar order: messaging 1-5, calls 6, community 7-8, summary 9; 10 files with two alternatives for card 9, `-card-<slug>.svg`; counts only, never room names, server names, user ID or display name: it is meant to be posted publicly), `persona` (the persona picked for card 3 "Who"; card 9 shows it as a tile), `detail` (one HTML+SVG fragment per card 1-8, web only, shown on demand in the deck's details sheet; private: may hold room names, server names and matrix.to links, never on cards). `html` and `card` reuse `md` helpers (`format_number`, `scope_label`, `fun_facts`, …); `card` reuses `html::esc`.
- `src/sdk.rs` — `client_builder()` (SQLite on native, IndexedDB on wasm) + `stay_offline()`: every client is built and set up through them. `restore_client_for_account()`: the single entry for an authenticated client; also initialises logging.
- `src/stats.rs` — `Stats` types mirroring the schema.
- `web/` — the web app (crate `my-web`, wasm only, not a default workspace member): `src/lib.rs` is the wasm-bindgen API over the shared code (`render_report`, `render_cards`, `render_details`), `index.html` + `app.js` the UI (the deck screen: cards in a carousel, details in a sheet), `oauth-callback.html` + `.js` the OAuth 2.0 redirect page. See [docs/web.md](docs/web.md).

## Gotchas

- The SDK marks the user online with every sync unless `sdk::stay_offline()` ran on the client first. One sliding sync with to-device/E2EE extensions per process: crawl discovery carries them, `sdk::encryption_sliding_sync()` serves login and verification.
- The tracing subscriber initialises once per process: a multi-account command logs every account into the **first** account's `sdk_logs/sdk.log`; session separator lines tell them apart. `RUST_LOG` overrides levels.
- The SQLite state store keeps custom values in clear text (IndexedDB encrypts them): `room_cache` encrypts its entries itself, with a `StoreCipher` keyed by the store passphrase. Anything else put in custom values must do the same.
- Align terminal text by display width (`unicode-width`), never `.chars().count()`: room names carry emoji and CJK.
- `my --help` text is hand-written in `HELP_MAIN`/`HELP_RENDER` in `src/main.rs`, separate from clap doc comments. Update both, and `docs/CLI.md`, when CLI behaviour changes.
- The schema test validates only `examples/stats/example-stats.json`; the other example files are unchecked.

## Rust bar

- No `unsafe`. No panics outside tests. I/O errors carry `anyhow::Context`.
- Never block the tokio runtime; no global mutable state.
- Refactor complex types into structs/aliases instead of allowing `clippy::type_complexity`.
- Add focused tests when touching stats, rendering, or CLI parsing.

## Verify

Same as CI:

```bash
cargo fmt --all -- --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-features
cargo clippy -p my-web --target wasm32-unknown-unknown -- -D warnings   # web app, in .github/workflows/pages.yml
```

Build and serve the web app: `wasm-pack build web --target web --release --no-typescript`, then serve `web/` (see [docs/web.md](docs/web.md)).

After stats or renderer changes, regenerate examples and review the diff:

```bash
for f in examples/stats/*.json; do cargo run -q -- render --stats "$f" --formats md,html,card --full --output examples/output; done
```

Live login/E2EE integration test (needs a real account in `.env`, from `.env.template`):

```bash
(set -a && source .env && set +a && cargo test --test integration_login -- --ignored --nocapture)
```

## Pull requests

- One commit per logically independent change; `cargo fmt` fixes go in their own `chore: apply cargo fmt` commit.
- Update `docs/CLI.md` for user-facing changes and this file for new invariants or gotchas.
- Docs and comments describe the code as it is; never link to files outside the repo. The reasons behind a design and the options it rejected go in `docs/design/<topic>.md` (e.g. [federation.md](docs/design/federation.md)).
- Review comments: one commit per comment, then reply on the thread with the fixing SHA.

## Not implemented yet

Planned in earlier docs; absent from code. Gaps here are expected, not bugs.

- Renderer `gif` (`md`, `html` and `card` exist, plus the web-only `detail`; no `json` renderer: the stats file is the JSON output); renderer themes.
- `my render` reading stats from local storage, without an explicit stats path (`--stats`, formerly `--json-stats`).
- `my crawl --until <date>`.
- Per-account `renders/` dir and `global/version.json` from the original data layout.
- Web app: crawl DB and `decision`, `status`, `reset`, several accounts (see [docs/web.md](docs/web.md)). OAuth 2.0 (MAS) login is web only: the CLI logs in with a password.

## Non-goals

Not a chat client (see golden rule 1). No cross-user ranking or comparison. No real-time analytics.
