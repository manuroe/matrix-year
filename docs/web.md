# Web app

The web app offers what the CLI does (login, crawl, stats, render) as a static
site, for GitHub Pages. It runs entirely in the browser: the browser talks only
to the user's homeserver and every byte of data stays in the browser.

## Architecture

```text
web/index.html + app.js (UI, no framework)
        │ wasm-bindgen
web/src/lib.rs (crate my-web, wasm)  ──►  my (this repo's lib, built for wasm)
        │                                   ├─ sdk::client_builder (IndexedDB variant), stay_offline, sync_encryption_state
        │                                   ├─ commands::crawl: discovery, crawl_room, pagination, stats_builder
        │                                   └─ stats, window, commands::render::md
        ▼
matrix-sdk 0.20 (wasm, features e2e-encryption + indexeddb + js)
        │ fetch()                       │ IndexedDB
        ▼                               ▼
user's homeserver               state, crypto, event-cache and media stores
```

- `web/` is a cargo workspace member (`my-web`, a `cdylib`). It is not a default
  member, so plain `cargo` commands at the root still act on the CLI only.
  Outside wasm the crate is empty (`#![cfg(target_family = "wasm")]`), so
  workspace-wide commands keep working.
- The CLI crate builds its shared modules for wasm. Native-only modules
  (`account_selector`, `logging`, `secrets`, `commands::{login, logout, reset,
  status}`, `crawl::{db, decision, progress}` and the CLI's account loop) are
  `#[cfg(not(target_family = "wasm"))]`; their crates (SQLite, tokio runtime,
  terminal UI) sit in a `[target.'cfg(not(target_family = "wasm"))'.dependencies]`
  section of `Cargo.toml`. The native build is unchanged.
- `sdk::client_builder` has a wasm variant taking an IndexedDB store name and
  passphrase; both apply the same settings (DM definition, no cross-signing or
  backup creation).
- On wasm, the SDK's errors are not `Send + Sync`, which `anyhow` requires.
  Shared code calls `.anyhow()` (`sdk::SdkResultExt`) on SDK results: identity
  on native, message plus sources on wasm.
- The crawl shares the room level: `discovery::fetch_room_list_via_sliding_sync`
  and `crawl::crawl_room` (key backup download, pagination, room
  classification), then `stats_builder::build_stats`. `web/src/lib.rs` has its
  own account loop (`crawl_window`), as the CLI's writes the crawl DB and drives
  terminal progress bars.

### What is shared, what is not yet

| CLI piece | Web |
| --- | --- |
| Password login, session restore | Same SDK calls, in `web/src/lib.rs` (login.rs is tied to `inquire` and the filesystem) |
| Recovery key verification | Same calls as `verify_with_recovery_key` |
| Emoji (SAS) verification | Not yet: needs a background sync task and an emoji prompt |
| Crawl: discovery, per-room pagination, stats | Shared code |
| Crawl DB (`db.sqlite`), `decision` | Not ported. Only the rule for never-crawled rooms applies: rooms whose latest event predates the window are skipped. Each run re-reads the window, from the IndexedDB event cache for events fetched before |
| Render | Shared `render::md`; `render_report` in `web/src/lib.rs` is the seam for the html renderer |
| `status`, `reset`, multi-account | Not yet |
| SDK logs (`sdk_logs/sdk.log`) | None: no tracing subscriber is installed. Panics go to the console |

## Choices

- **matrix-sdk compiled to wasm, called from Rust** rather than JS bindings:
  the crawl, stats and render code is Rust and is reused as is. matrix-sdk 0.20
  supports `wasm32-unknown-unknown` with `default-features = false` and the
  `indexeddb` + `js` features (`ClientBuilder::indexeddb_store`).
- **wasm-pack + plain ES module, no JS framework or bundler**: the UI is a few
  forms and a report; `wasm-pack build --target web` emits `pkg/my_web.js`,
  which `app.js` imports. No Node toolchain, no npm dependencies.
- **No custom server**: any static file server works locally; GitHub Pages in
  production.
- **Content-Security-Policy** in `index.html`: scripts, styles and images from
  the site only, `connect-src` to `https:` (any homeserver) and localhost.

## Aurora findings

[Aurora](https://github.com/element-hq/aurora) (commit `4c0fd94`, Oct 2026) is
Element's experimental web client on matrix-rust-sdk.

- **Toolchain**: React 19 + Vite 5 + TypeScript (pnpm). The SDK is the UniFFI
  crate `bindings/matrix-sdk-ffi`, built for wasm by
  `uniffi-bindgen-react-native` (`ubrn build web`) at a pinned SDK commit, with
  `default-features = false` and features `js`, `indexeddb`, then
  `wasm-bindgen` and `wasm-opt -Oz`. The generated bindings are vendored.
  Their build script patches the SDK: a wasm-safe `SystemTime`, removal of
  `experimental-search` (tantivy does not build for wasm) and
  `tracing-appender` pinned to 0.2.4 (0.2.5 pulls `symlink`, which does not
  build for wasm). `my` avoids all three: it uses matrix-sdk directly, without
  the ffi crate, and keeps `tracing-appender` CLI only.
- **Stores**: `IndexedDbStoreBuilder(name).passphrase(passphrase)`, one store
  per login named `aurora-store-<uuid>`. The passphrase is 32 random bytes from
  `crypto.getRandomValues`, base64-encoded.
- **Secrets**: localStorage key `mx_session_v3`, a JSON map from user ID to
  `{ session, passphrase, storeId }`. `session` holds the access and refresh
  tokens, user ID, device ID, homeserver URL and OAuth data, in plain text. A
  session delegate rewrites it when the SDK refreshes tokens. Logout deletes the
  IndexedDB database named after the store (only the first of the SDK's
  databases, see below) and the map entry.
- **Things `my` must not copy**: `autoEnableCrossSigning(true)`, recovery setup
  and identity reset flows (golden rule 2); the Inter font from `rsms.me` and
  Google Fonts preconnects (golden rule 6).
- Aurora needs native sliding sync (MSC4186) on the homeserver; so does `my`.

### How `my` stores secrets, following Aurora

localStorage key `matrix-year-session` holds one JSON object: `homeserver`,
`user_id`, `device_id`, `access_token`, `refresh_token`, `passphrase`
(32 random bytes from WebCrypto, hex) and `store` (`matrix-year-<16 hex>`, a
fresh one per login). The SDK opens, under that prefix, the databases
`<store>`, `<store>::matrix-sdk-state`, `<store>::matrix-sdk-crypto`,
`<store>::matrix-sdk-crypto-meta`, `<store>::event_cache` and `<store>::media`,
all encrypted with the passphrase. Only the Rust side reads or writes the
secrets; the JS side never sees tokens, passphrase or recovery key after the
form submits. One account at a time.

On each page load, once the session is restored (or there is none), `app.js`
deletes every `matrix-year-*` database that does not belong to it: leftovers of
a logout (open databases cannot be deleted before the page reloads) or of a
failed login. A restore error deletes nothing.

## Golden rules in the browser

1. **Read-only on the account**: same shared code and `clippy.toml`
   (`disallowed-methods` applies to the `my-web` crate too). Presence stays
   offline (`stay_offline`). The only writes are this device's login, E2EE key
   uploads, key backup upload by the SDK, and logout. The device is named
   `matrix-year-web`.
2. **E2EE setup untouched**: same `with_settings` as the CLI; only
   `Recovery::recover` is called.
3. **Secrets**: kept as Aurora keeps them (above). Any script running on the
   same origin can read localStorage, so the page loads no third-party script
   (CSP). On GitHub Pages the origin is `https://<owner>.github.io`, shared by
   every Pages site of that owner: their scripts could read the session. Use a
   custom domain (own origin) for real accounts. No logs are produced.
4. **Message content**: events stay in the SDK's encrypted IndexedDB stores;
   the stats JSON is the same aggregate-only document as the CLI's, shown and
   downloadable locally (blob URLs).
5. **Polite client**: the same pagination, `MAX_CONCURRENCY` and SDK backoff.
   Without the crawl DB, rooms are re-read each run, but from the persistent
   event cache; the network only fills gaps. Crawls run only on a click.
6. **Only the homeserver**: no analytics, fonts, CDNs or remote images; the CSP
   enforces it. The site's own files come from GitHub Pages.
7. **Tests offline**: the web crate has no tests touching an account.

## Build and serve locally

Requirements: the `wasm32-unknown-unknown` target (`rustup target add
wasm32-unknown-unknown`) and [wasm-pack](https://github.com/rustwasm/wasm-pack)
(`cargo install wasm-pack`). wasm-pack fetches the `wasm-bindgen` CLI matching
`Cargo.lock` and binaryen's `wasm-opt`.

```bash
wasm-pack build web --target web --release --no-typescript   # writes web/pkg/
python3 -m http.server --directory web 8080                  # any static server
```

Open <http://localhost:8080>. The release `my_web_bg.wasm` weighs about 25 MB
(matrix-sdk with its crypto and stores); GitHub Pages serves it compressed. Use `localhost` (a secure context: WebCrypto and
IndexedDB need one), not the machine's LAN address.

Checks (CI runs the same in the Pages workflow):

```bash
cargo clippy -p my-web --target wasm32-unknown-unknown -- -D warnings
```

### Testing with a real account

1. Build and serve as above, open <http://localhost:8080> in a private window.
2. Open a stats file (e.g. `examples/stats/example-stats.json`): the Markdown
   report shows; no account needed.
3. Log in with a throwaway account first. Watch the browser's network panel:
   every request goes to `localhost` or the homeserver. A CORS error means the
   homeserver (or its `.well-known/matrix/client`) does not allow browser
   clients.
4. If asked, enter the recovery key; the device then shows as verified in
   your other clients.
5. Crawl a short window (a day or a week), then a longer one. A second crawl of
   the same window should send few requests.
6. Log out: the device disappears from your other clients' session list;
   after the reload, DevTools > Application > IndexedDB shows no
   `matrix-year-*` database and localStorage no `matrix-year-session`.

## Deploy

`.github/workflows/pages.yml` builds `web/` and publishes `index.html`,
`app.js`, `style.css` and `pkg/` to GitHub Pages on every push to `main`.
Enable Pages with source "GitHub Actions" in the repository settings.
