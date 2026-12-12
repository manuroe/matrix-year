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
        │                                   └─ stats, window, commands::render (md, html, card, detail)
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
| Password login, session restore | Same SDK calls, in `web/src/lib.rs` (login.rs is tied to `inquire` and the filesystem). Also asks for a refresh token |
| — | OAuth 2.0 (MAS) login, web only (see [Login](#login)) |
| Recovery key verification | Same calls as `verify_with_recovery_key` |
| Emoji (SAS) verification | Shared `sdk::verify_with_sas`: the CLI and the web app only differ in how they show the emojis and cancel |
| Crawl: discovery, per-room pagination, stats | Shared code |
| Crawl DB (`db.sqlite`), `decision` | Not ported. Only the rule for never-crawled rooms applies: rooms whose latest event predates the window are skipped |
| Room cache (`crawl::room_cache`) | Shared: rooms unchanged since the last crawl of the window come from the IndexedDB state store; the others are re-read, from the IndexedDB event cache for events fetched before |
| Render | Shared, in full mode. `render::card`: the share cards, shown on the deck screen as a carousel of 9 cards (card 9, the summary, with a Poster/Terminal switch), each with Copy, Save as PNG (rasterised on a canvas at 1080×1920), Save as SVG and Share. `render::detail`: each card's private details (cards 1 to 8), in a sheet that rises under the card on demand; a chart shows its values on hover. `render::html` and `render::md`: downloads only. `render_report`, `render_cards` and `render_details` in `web/src/lib.rs` |
| `status`, `reset`, multi-account | Not yet |
| SDK logs (`sdk_logs/sdk.log`) | None: no tracing subscriber is installed. Panics go to the console |

## Choices

- **matrix-sdk compiled to wasm, called from Rust** rather than JS bindings:
  the crawl, stats and render code is Rust and is reused as is. matrix-sdk 0.20
  supports `wasm32-unknown-unknown` with `default-features = false` and the
  `indexeddb` + `js` features (`ClientBuilder::indexeddb_store`).
- **wasm-pack + plain ES module, no JS framework or bundler**: the UI is a few
  forms and a deck screen; `wasm-pack build --target web` emits `pkg/my_web.js`,
  which `app.js` imports. No Node toolchain, no npm dependencies.
- **No custom server**: any static file server works locally; GitHub Pages in
  production.
- **Content-Security-Policy** in `index.html`: scripts, styles and images from
  the site only (images also from `blob:`, for the card images), `connect-src` to `https:` (any homeserver) and localhost.
  OAuth 2.0 needed no change: the authorization server's endpoints
  (registration, token, revocation) are `https:` too, and its login page opens
  in a popup, which the CSP does not govern. `oauth-callback.html` has its own,
  stricter policy (its own script and `style.css` only) and `no-referrer`, as
  its URL carries the authorization code.

## Login

The sign-in form has one field, "User ID or server", as MAS's login page:
`@alice:example.org`, `example.org` or `https://matrix.example.org`.
`Login.start(user_or_server)` takes the server from a user ID (anything
starting with `@`), builds the client and asks the homeserver for its OAuth 2.0
authorization server metadata (`OAuth::server_metadata`). If it has one (MAS),
the app logs in with OAuth 2.0; if the endpoint is not implemented, with a
password. Any other error is shown. The password form shows the user ID read
only when one was given, else a username field.

### OAuth 2.0 (MAS)

1. **Dynamic client registration**, on every login (a fresh client each time):
   `client_name` `matrix-year`, `token_endpoint_auth_method` `none` (public
   client), grant types `authorization_code` + `refresh_token`, one redirect
   URI: `oauth-callback.html` next to the page.
   - Served from anywhere but localhost: `application_type` `web`,
     `client_uri` the page's directory (e.g. `https://<owner>.github.io/matrix-year/`).
   - Served from `localhost`, `127.0.0.1` or `[::1]`: `application_type`
     `native`, `client_uri` `https://github.com/manuroe/matrix-year`.
2. **Authorization code flow with PKCE** (`OAuth::login`, then
   `finish_login`), with `login_hint` `mxid:<user ID>` when the user typed a
   full user ID. The scope binds a random new device ID.
3. **Popup + callback page.** The SDK keeps the pending authorization state
   (PKCE verifier, CSRF state) in memory only, so a full-page redirect, which
   reloads the wasm, would lose it. As in Aurora, the login page opens in a
   popup and the app's page stays loaded. Right after discovery, still within
   the sign-in click's user activation (a few seconds), app.js opens the popup
   empty; if the browser blocks it, the "Open login page" button
   opens it on its own click. The popup is then pointed at the login page once
   registration is done. The login page redirects the popup to
   `oauth-callback.html`, whose script (`oauth-callback.js`, no inline script)
   posts its URL on the `BroadcastChannel` `matrix-year-oauth` and closes the
   window. Aurora uses `window.opener.postMessage` and polls `popup.closed`;
   `my` uses a BroadcastChannel because a `Cross-Origin-Opener-Policy` on the
   login page would sever the opener (and make `popup.closed` read true), so
   the user cancels with a Cancel button instead. Another page of the same
   origin could post a URL, or read one: the CSRF state check rejects the
   former, PKCE makes a stolen code useless.

**MAS's client registration policy** (`policies/client_registration/client_registration.rego`,
default config): `client_uri` must be `https` and not a localhost name;
redirect URIs must be `https`, not localhost, and on the `client_uri`'s host
or a subdomain, except for `native` clients, which may also use
`http://localhost`, `http://127.0.0.1` or `http://[::1]` (any port) redirect
URIs. So a `web` client served from `http://localhost` is refused ("invalid
client_uri", "invalid redirect_uri") unless the server sets
`policy.data.client_registration.allow_insecure_uris`; registering as
`native` on localhost works with the default policy. GitHub Pages and custom
domains are `https`, so they register as `web`. A server may run a stricter
policy, which then shows as a registration error.

### Tokens and logout

- Every client is built with `handle_refresh_tokens()`: on an expired access
  token, the SDK refreshes it and retries. MAS access tokens last minutes and a
  crawl longer, so this is what keeps a crawl going. `set_up` registers session
  callbacks; the save callback, which the SDK calls after each refresh, OAuth
  or password, writes the new tokens to the saved session. The password login
  asks for a refresh token too (`request_refresh_token`); servers that do not
  offer them return a long-lived access token, as before.
- Logout calls `Client::logout`: `/logout` for a password session; for OAuth,
  revocation of the access token, after which MAS ends the session and deletes
  the device. Only this app's device or session goes.

## Verification

When the account has cross-signing and this device is not verified, the app
shows "Confirm your identity", after Element X: "Use another device" (emojis,
below) or "Enter recovery key" (`Session.recover`), and a small "Skip" link
(encrypted rooms then count as empty). Element X's "Can't confirm?" identity
reset is left out (golden rule 2).

### Emoji verification

`Session.verify_with_emoji(on_emojis, cancelled)` mirrors `my login`: it sends
a verification request to the user's own cross-signing identity with SasV1
only, so to all their devices, the first to accept wins. `sdk::verify_with_sas`
runs an encryption sliding sync in the background (the other device's answers
are to-device messages), starts or accepts the SAS on that request, then calls
`on_emojis` with the 7 `[symbol, description]` pairs; app.js shows them with
"They match" / "They don't match". "They don't match" cancels the SAS; Cancel,
or no answer within 5 minutes, cancels the request. Once done, one more
encryption sync sends the queued `m.key.verification.done`. Incoming requests
are never accepted (`VerificationRequest::accept` is in `clippy.toml`) and
cross-signing and backup are never set up or reset.

## Scan

"Scan my rooms" runs the crawl (`Session.crawl`). First the status line says
"Reading room members…" while `fetch_missing` reads the member lists not
stored yet (every room on a first scan), the bar counting them. Then the
screen shows one bar for the rooms, live, then the rooms in progress for over
a second (most finish at once and would make the list bounce), each with how
far back it got, then failures. After the rooms, the status line says
"Reading spaces…" while `load_spaces` reads the joined spaces, then "Reading
room members…" again, on the same bar, while `load_network` updates the
member lists, like the CLI. The progress object's `members: [done, total]` is
set during both member steps, and its room list then shows the rooms whose
member list is being read.

A room scanning for over 10 seconds (a big public room, say) offers "Skip".
The user decides; nothing is skipped on a timer. `crawl_room` takes a
`skip_requested` check that the pagination loop calls between batches (the
CLI passes one that is always false); the web app's checks a JS `Set` of room
IDs filled by the Skip buttons. A skipped room keeps what was read: its
partial counts go into the stats and its events stay in the event cache. It
is not stored in the room cache, so the next scan finishes it from where it
stopped, without refetching. The deck's header then says how many rooms were
skipped.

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
`user_id`, `device_id`, `access_token`, `refresh_token`, `oauth_client_id`
(OAuth sessions only; restoring builds an `OAuthSession` from it), `passphrase`
(32 random bytes from WebCrypto, hex) and `store` (`matrix-year-<16 hex>`, a
fresh one per login). The SDK opens, under that prefix, the databases
`<store>`, `<store>::matrix-sdk-state`, `<store>::matrix-sdk-crypto`,
`<store>::matrix-sdk-crypto-meta`, `<store>::event_cache` and `<store>::media`,
all encrypted with the passphrase. The tokens are rewritten after each
refresh. Only the Rust side reads or writes the
secrets; the JS side never sees tokens, passphrase or recovery key after the
form submits. One account at a time.

On each page load, once the session is restored (or there is none), `app.js`
deletes every `matrix-year-*` database that does not belong to it: leftovers of
a logout (open databases cannot be deleted before the page reloads) or of a
failed login. A restore error deletes nothing.

## Golden rules in the browser

1. **Read-only on the account**: same shared code and `clippy.toml`
   (`disallowed-methods` applies to the `my-web` crate too). Presence stays
   offline (`stay_offline`). The only writes are this device's login (for
   OAuth: the client registration and the session it authorizes), token
   refreshes, E2EE key uploads, key backup upload by the SDK, the to-device
   messages of an emoji verification this app started, and logout (token
   revocation for OAuth). A password login names the device
   `matrix-year-web`; MAS shows an OAuth session as `matrix-year`.
2. **E2EE setup untouched**: same `with_settings` as the CLI; only
   `Recovery::recover` and the emoji verification of this device run.
3. **Secrets**: kept as Aurora keeps them (above). Any script running on the
   same origin can read localStorage, so the page loads no third-party script
   (CSP). On GitHub Pages the origin is `https://<owner>.github.io`, shared by
   every Pages site of that owner: their scripts could read the session. Use a
   custom domain (own origin) for real accounts. No logs are produced.
4. **Message content**: events stay in the SDK's encrypted IndexedDB stores;
   the stats JSON is the same aggregate-only document as the CLI's, shown and
   downloadable locally (blob URLs).
5. **Polite client**: the same pagination, `MAX_CONCURRENCY` and SDK backoff.
   Rooms unchanged since the last crawl of the window come from the room
   cache; the others are re-read from the persistent event cache, and the
   network only fills gaps. Scans run only on a click ("Scan my rooms").
6. **Only the homeserver**: no analytics, fonts, CDNs or remote images; the CSP
   enforces it. The site's own files come from GitHub Pages. With OAuth, the
   browser also talks to the authorization server the homeserver advertises
   (MAS, often on another host of the same deployment).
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

Manual only: no automated test touches a real account (golden rule 7). Use throwaway accounts, one on a MAS server
(e.g. matrix.org) and one on a password-only server (e.g. a local Synapse
without MAS), each with cross-signing set up and another logged-in client
(Element) to verify against.

Common steps:

1. Build and serve as above, open <http://localhost:8080> in a private window.
2. Open a stats file (e.g. `examples/stats/example-stats.json`): the deck
   shows; no account needed.
3. During every step, watch the network panel: requests go to `localhost`,
   the homeserver and, for MAS, its authorization server only. A CORS error
   means the homeserver (or its `.well-known/matrix/client`) does not allow
   browser clients.

MAS server:

1. Enter the full user ID, click Continue: a popup opens MAS's login page,
   with the user ID prefilled. If the browser blocked it, the "Open login
   page" button opens it. Entering only the server also works,
   without the prefill.
2. A registration error at this point names the policy rule MAS refused (see
   [Login](#login)); the consent screen names `matrix-year` and links
   `https://github.com/manuroe/matrix-year` (localhost) or the page's
   directory (deployed).
3. Log in and consent: the popup closes by itself (if MAS cut the opener
   link, it stays on "Logging in…": close it) and the page asks to confirm
   your identity, or shows the period form.
   Repeat once and click Cancel instead: the status says "Login cancelled".
4. Verify with emojis: click "Use another device", accept the request in
   Element, compare the 7 emojis, click "They match" in both. Element then
   shows the session as verified. Also try "They don't match" (Element shows
   the verification cancelled) and Cancel before Element accepts (Element's
   request disappears).
5. Reload: the session is restored without logging in. In DevTools,
   localStorage `matrix-year-session` has an `oauth_client_id`.
6. Token refresh: scan a long window (a year) so the scan outlasts the
   access token (MAS's default is 5 minutes), or wait that long and scan. The
   scan must not fail with `M_UNKNOWN_TOKEN`; `access_token` and
   `refresh_token` in `matrix-year-session` change. Reload: the session still
   restores.
7. Log out: Element's and MAS's session lists lose the `matrix-year` session;
   after the reload, DevTools > Application > IndexedDB shows no
   `matrix-year-*` database and localStorage no `matrix-year-session`.

Password-only server:

1. Continue shows the password form: the user ID read only, or a username
   field when only the server was entered. Log in.
2. If asked, verify, once with the recovery key and, on another login, with
   emojis (as above). The device then shows as verified in Element.
3. Scan a short window (a day or a week), then a longer one. A second scan of
   the same window should send few requests and skip the unchanged rooms. If the server issues refresh
   tokens, `refresh_token` in `matrix-year-session` is set and changes after a
   refresh.
4. Log out: the `matrix-year-web` device disappears from Element's session
   list, and the browser data goes as above.

## Deploy

`.github/workflows/pages.yml` builds `web/` and publishes `index.html`,
`app.js`, `style.css`, `oauth-callback.html`, `oauth-callback.js` and `pkg/`
to GitHub Pages on every push to `main`.
Enable Pages with source "GitHub Actions" in the repository settings.
