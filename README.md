# [my] — My year, on Matrix

`matrix-year` (CLI: `my`) generates a **year-in-review** for your Matrix account: activity stats, highlights, and maybe fun insights.

## ✨ What do you get?

From your Matrix account, `my` generates:

- 📄 **Markdown report**
- 🌐 **HTML report** (one self-contained page with charts: `--formats md,html`)
- 🖼️ **Share cards** (a nine-card deck of 1080×1920 SVGs with counts only, safe to post: `--formats card`)
- 📊 **JSON stats**

GIF recaps are planned.

Examples of stats:
- Messages sent, active days, peak periods
- Activity by hour and weekday
- Top rooms (DMs, private and public) and messages by room type
- Reactions your messages received
- Rooms you created during the year

> **Note:** `my` also supports monthly, weekly, daily, and life-to-date reports. See [examples/](examples/) for sample outputs.

## 🔒 Private by design

- **Read-only**: `my` reads your rooms to count them. It never sends messages, reactions, read receipts or typing, never shows you online, and never changes your encryption setup.
- **Local**: your data stays on your machine, or in your browser for the web app. `my` talks to your homeserver only: no telemetry, no third-party service.
- **Counts only**: reports hold numbers and charts, no message text or media. Room names show, to you.
- **Logout** removes `my`'s device from your account and deletes its local data.

## 🛠️ Build & install

Requirements:
- Rust 1.96 or newer (stable, via [rustup](https://rustup.rs))
- The SQLite 3 library. macOS ships it; on Debian/Ubuntu run `sudo apt install libsqlite3-dev pkg-config`.

Install the `my` command into `~/.cargo/bin`:

```bash
git clone https://github.com/manuroe/matrix-year.git
cd matrix-year
cargo install --path .
my --help
```

Or build without installing:

```bash
cargo build --release      # binary at target/release/my
cargo run -- --help        # run from source; pass `my` arguments after --
```

`my` keeps its data in `.my/` under the current directory. Run it from the same folder each time, or set `MY_DATA_DIR` to a fixed path.

## 🚀 CLI usage

```bash
my login               # add a Matrix account
my 2026                # crawl 2026, write stats, render Markdown
```

Or step by step:

```bash
my crawl 2026          # incremental & resumable; writes .my/accounts/<account>/stats-2026.json
my render --stats .my/accounts/<account>/stats-2026.json --output reports
```

Full reference: [docs/CLI.md](docs/CLI.md).

## 🌐 Web app

The same login, crawl and report run in the browser, as a static site: see [docs/web.md](docs/web.md). Sign in with your user ID or server; the tab then talks to your homeserver only, and keeps what it reads in encrypted browser storage.

## 📐 Stable stats model

- Spec: [docs/stats_spec.md](docs/stats_spec.md)
- JSON Schema (Draft-07): [docs/stats_schema.json](docs/stats_schema.json)
- Renderer-agnostic

## 🤝 Contributing / Agents

See [AGENTS.md](AGENTS.md).
