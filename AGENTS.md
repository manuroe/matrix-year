# AGENTS.md

`matrix-year` (CLI `my`): Rust CLI that crawls one's own Matrix account and renders a year/month/week/day/life recap. Local-first; nothing leaves the machine.

User-facing commands: `my --help`, [docs/CLI.md](docs/CLI.md). Stats contract: [docs/stats_spec.md](docs/stats_spec.md) + [docs/stats_schema.json](docs/stats_schema.json).

## Pipeline

```text
homeserver → crawl (sliding sync + event cache) → SDK store → stats-<window>.json → renderers
```

`my crawl <window>` runs discovery, pagination, then builds stats. `my render --stats <file>` turns a stats file into reports. `my <window>` does both for one account.

## Invariants

- **Crawl/render separation.** Renderers take a `Stats` value and produce output. They never touch the Matrix SDK, the crawl DB, or the network, and never mutate stats. Same stats in → same bytes out.
- **Raw events stay raw.** Events live only in the matrix-rust-sdk encrypted store. Crawl reads and aggregates them; it never rewrites or copies message content.
- **Stats are derived.** Deterministic and recomputable from the SDK store. They hold aggregates only: no message bodies, media URLs, or per-message timestamps (see stats_spec §2).
- **Stats spec is the contract.** A change to stats fields touches, together: `docs/stats_spec.md`, `docs/stats_schema.json`, `src/stats.rs`, `src/commands/crawl/stats_builder.rs`, the renderer, and `examples/`. Bump `schema_version` on schema change; no backward compatibility is kept.
- **Privacy.** No uploads, telemetry, or background crawling. Recovery keys/passphrases are used during login and dropped, never persisted.
- **Account isolation.** Each command acts on accounts chosen via `AccountSelector`; one account's code path never reads another account's dir.

## Data layout

Root is `$MY_DATA_DIR`, else `./.my` (relative to cwd, not `$HOME`). Account dir name is the user ID with `:` → `_`.

```text
.my/
├── global/preferences.json           # last account selection (AccountSelector)
└── accounts/@alice_example.org/
    ├── meta/credentials.json         # tokens + SDK store passphrase (0600) — only via secrets::AccountSecretsStore
    ├── meta/session.json             # SDK session restore data
    ├── sdk/                          # matrix-rust-sdk SQLite stores (events, crypto)
    ├── db.sqlite                     # crawl metadata per room — only via commands::crawl::db
    ├── sdk_logs/sdk.log              # tracing output, appended forever
    └── stats-<window>.json           # crawl output, render input
```

`my reset` deletes `db.sqlite` and `sdk/`, keeps `meta/`. `my logout` deletes the whole account dir.

## Code map

- `src/main.rs` — clap CLI, window shorthand, render dispatch, stats file writing.
- `src/commands/<cmd>` — one module per command; grow a file into a folder when it needs submodules.
- `src/commands/crawl/` — `discovery` (sliding sync), `decision` (skip/paginate per room), `pagination`, `stats_builder`.
- `src/commands/render/` — one file per format; only `md` exists.
- `src/sdk.rs` — `restore_client_for_account()`: the single entry for an authenticated client; also initialises logging.
- `src/stats.rs` — `Stats` types mirroring the schema.

## Gotchas

- The tracing subscriber initialises once per process: a multi-account command logs every account into the **first** account's `sdk_logs/sdk.log`; session separator lines tell them apart. `RUST_LOG` overrides levels.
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
```

After stats or renderer changes, regenerate examples and review the diff:

```bash
for f in examples/stats/*.json; do cargo run -q -- render --stats "$f" --output examples/output; done
```

Live login/E2EE integration test (needs a real account in `.env`, from `.env.template`):

```bash
(set -a && source .env && set +a && cargo test --test integration_login -- --ignored --nocapture)
```

## Pull requests

- One commit per logically independent change; `cargo fmt` fixes go in their own `chore: apply cargo fmt` commit.
- Update `docs/CLI.md` for user-facing changes and this file for new invariants or gotchas.
- Append a section to [docs/PROMPTS.md](docs/PROMPTS.md): PR title as heading, the session's user prompts in order. Show it to the user and wait for their go-ahead before opening the PR.
- Review comments: one commit per comment, then reply on the thread with the fixing SHA.

## Not implemented yet

Planned in earlier docs; absent from code. Gaps here are expected, not bugs.

- Renderers `html`, `gif`, `json` (only `md` exists); renderer themes and minimal/`full` modes (stats_spec refers to `full` mode).
- `fun` stats section (`stats_builder` emits `fun: None`).
- Stats cache in SQLite (`stats.sqlite`) instead of recomputing on every crawl.
- `my render` reading stats from local storage, without an explicit stats path (`--stats`, formerly `--json-stats`).
- `my crawl --until <date>`.
- Per-account `renders/` dir and `global/version.json` from the original data layout.

## Non-goals

Not a Matrix client. No cross-user ranking or comparison. No real-time analytics.
