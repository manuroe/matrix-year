//! The web app: the CLI's login, crawl, stats and render, in the browser.
//!
//! `app.js` drives it through wasm-bindgen. The browser talks only to the
//! user's homeserver. The SDK stores live in IndexedDB; the session and the
//! store passphrase live in localStorage, as in Aurora (docs/web.md).
#![cfg(target_family = "wasm")]
#![recursion_limit = "256"]

use std::collections::HashMap;

use anyhow::{anyhow, Context, Result};
use futures_util::StreamExt;
use matrix_sdk::authentication::matrix::MatrixSession;
use matrix_sdk::ruma::UserId;
use matrix_sdk::{AuthSession, Client, SessionMeta, SessionTokens};
use my::commands::crawl::{self, discovery, stats_builder};
use my::sdk::SdkResultExt;
use my::window::WindowScope;
use serde::{Deserialize, Serialize};
use wasm_bindgen::prelude::*;

/// localStorage key of the saved session.
const SESSION_KEY: &str = "matrix-year-session";
/// Name prefix of the app's IndexedDB databases; app.js deletes leftovers.
const STORE_PREFIX: &str = "matrix-year-";

/// What restoring the client needs, kept as Aurora keeps it: the Matrix
/// session, the store passphrase and the store name, in localStorage.
#[derive(Serialize, Deserialize)]
struct StoredSession {
    homeserver: String,
    user_id: String,
    device_id: String,
    access_token: String,
    refresh_token: Option<String>,
    passphrase: String,
    store: String,
}

#[wasm_bindgen(start)]
fn start() {
    // Panics reach the browser console instead of a bare "unreachable".
    std::panic::set_hook(Box::new(|info| {
        web_sys::console::error_1(&info.to_string().into())
    }));
}

/// Renders a stats JSON document as the Markdown report.
///
/// Seam for the html renderer: once `commands::render::html` is merged, call
/// it here and let app.js show the result in a sandboxed iframe.
#[wasm_bindgen]
pub fn render_report(stats_json: &str) -> Result<String, JsError> {
    let stats: my::stats::Stats = serde_json::from_str(stats_json)
        .context("Not a stats file")
        .map_err(js_err)?;
    my::commands::render::md::render(&stats).map_err(js_err)
}

#[wasm_bindgen]
pub struct Session {
    client: Client,
    store: String,
}

#[wasm_bindgen]
impl Session {
    /// The saved session, if any.
    pub async fn restore() -> Result<Option<Session>, JsError> {
        restore().await.map_err(js_err)
    }

    /// Logs in with a password, like `my login`, and saves the session.
    pub async fn login(server: String, user: String, password: String) -> Result<Session, JsError> {
        login(&server, &user, &password).await.map_err(js_err)
    }

    #[wasm_bindgen(getter)]
    pub fn user_id(&self) -> String {
        self.client
            .user_id()
            .map(|u| u.to_string())
            .unwrap_or_default()
    }

    /// Name prefix of this session's IndexedDB databases.
    #[wasm_bindgen(getter)]
    pub fn store(&self) -> String {
        self.store.clone()
    }

    /// True when the account has cross-signing and this device is not verified.
    pub async fn needs_verification(&self) -> Result<bool, JsError> {
        needs_verification(&self.client).await.map_err(js_err)
    }

    /// Verifies this device with the recovery key, like `my login`.
    pub async fn recover(&self, recovery_key: String) -> Result<(), JsError> {
        recover(&self.client, &recovery_key).await.map_err(js_err)
    }

    /// Crawls the window and returns its stats JSON. `on_progress(done, total,
    /// message)` is called after each room.
    pub async fn crawl(
        &self,
        window: String,
        on_progress: js_sys::Function,
    ) -> Result<String, JsError> {
        crawl_window(&self.client, &window, &on_progress)
            .await
            .map_err(js_err)
    }

    /// Logs out on the homeserver, deleting this device, and forgets the
    /// session. app.js then reloads, which deletes the IndexedDB stores.
    pub async fn logout(&self) -> Result<(), JsError> {
        // Like `my logout`: local data goes even if the homeserver can't be reached.
        if let Err(e) = self.client.matrix_auth().logout().await {
            web_sys::console::warn_1(&format!("Homeserver logout failed: {e}").into());
        }
        storage()
            .and_then(|s| {
                s.remove_item(SESSION_KEY)
                    .map_err(|_| anyhow!("Failed to forget the session"))
            })
            .map_err(js_err)
    }
}

async fn restore() -> Result<Option<Session>> {
    let Some(saved) = load_session()? else {
        return Ok(None);
    };

    let client = my::sdk::client_builder(&saved.store, &saved.passphrase)
        .homeserver_url(&saved.homeserver)
        .handle_refresh_tokens()
        .build()
        .await
        .anyhow()
        .context("Failed to build client")?;
    set_up(&client).await?;
    client
        .restore_session(MatrixSession {
            meta: SessionMeta {
                user_id: UserId::parse(&saved.user_id)?,
                device_id: saved.device_id.into(),
            },
            tokens: SessionTokens {
                access_token: saved.access_token,
                refresh_token: saved.refresh_token,
            },
        })
        .await
        .anyhow()
        .context("Failed to restore session")?;

    Ok(Some(Session {
        client,
        store: saved.store,
    }))
}

async fn login(server: &str, user: &str, password: &str) -> Result<Session> {
    let user = user.trim();
    // An empty server falls back to the server part of a full user ID, as in the CLI.
    let server = match (server.trim(), user.split_once(':')) {
        ("", Some((_, user_server))) if user.starts_with('@') => user_server,
        (server, _) => server,
    };
    anyhow::ensure!(
        !server.is_empty(),
        "Server is required unless the user ID is complete (@alice:example.org)"
    );

    // A fresh store per login, like Aurora; the passphrase is as long as the CLI's.
    let passphrase = random_hex(32)?;
    let store = format!("{STORE_PREFIX}{}", random_hex(8)?);

    let client = my::sdk::client_builder(&store, &passphrase)
        .server_name_or_homeserver_url(server)
        .handle_refresh_tokens()
        .build()
        .await
        .anyhow()
        .context("Failed to find the homeserver")?;
    set_up(&client).await?;

    client
        .matrix_auth()
        .login_username(user, password.trim())
        .initial_device_display_name("matrix-year-web")
        // Short-lived access tokens where the server offers them; `set_up` saves refreshed ones.
        .request_refresh_token()
        .send()
        .await
        .anyhow()
        .context("login failed")?;

    let Some(AuthSession::Matrix(session)) = client.session() else {
        anyhow::bail!("unexpected session type");
    };
    let saved = StoredSession {
        homeserver: client.homeserver().to_string(),
        user_id: session.meta.user_id.to_string(),
        device_id: session.meta.device_id.to_string(),
        access_token: session.tokens.access_token,
        refresh_token: session.tokens.refresh_token,
        passphrase,
        store: store.clone(),
    };
    save_session(&saved)?;

    // Uploads this device's keys and fetches the cross-signing state.
    my::sdk::sync_encryption_state(&client).await?;

    Ok(Session { client, store })
}

/// Setup of every client, before it logs in or restores a session: presence
/// stays offline, and refreshed tokens are saved.
async fn set_up(client: &Client) -> Result<()> {
    my::sdk::stay_offline(client).await?;
    // With `handle_refresh_tokens`, the SDK refreshes an expired access token
    // (MAS's last minutes, a crawl takes longer), then calls the second
    // callback. The first one only serves the SDK's cross-process lock, unused.
    client
        .set_session_callbacks(
            Box::new(|_| {
                let saved = load_session()?.context("No saved session")?;
                Ok(SessionTokens {
                    access_token: saved.access_token,
                    refresh_token: saved.refresh_token,
                })
            }),
            Box::new(|client| {
                let mut saved = load_session()?.context("No saved session")?;
                let tokens = client.session_tokens().context("No session tokens")?;
                saved.access_token = tokens.access_token;
                saved.refresh_token = tokens.refresh_token;
                Ok(save_session(&saved)?)
            }),
        )
        .anyhow()
}

/// Same check as `commands::login::maybe_verify_device`.
async fn needs_verification(client: &Client) -> Result<bool> {
    let encryption = client.encryption();
    let secret_storage = encryption
        .secret_storage()
        .is_enabled()
        .await
        .unwrap_or(false);
    let xsign = encryption
        .cross_signing_status()
        .await
        .context("failed to get cross-signing status")?;
    Ok(secret_storage && !(xsign.has_master && xsign.has_self_signing && xsign.has_user_signing))
}

/// Same steps as `commands::login::verify_with_recovery_key`.
async fn recover(client: &Client, recovery_key: &str) -> Result<()> {
    // Never `recover_and_fix_backup` / `recover_and_reset` (golden rule 2).
    client
        .encryption()
        .recovery()
        .recover(recovery_key.trim())
        .await
        .anyhow()
        .context("Failed to unlock secret storage. Please check your recovery key.")?;
    my::sdk::sync_encryption_state(client).await
}

/// The web counterpart of `commands::crawl::crawl_account`.
async fn crawl_window(
    client: &Client,
    window: &str,
    on_progress: &js_sys::Function,
) -> Result<String> {
    let scope = WindowScope::parse(window).context("Failed to parse window")?;
    let (window_start_ts, window_end_ts) = scope.to_timestamp_range();
    let user_id = client.user_id().context("Not logged in")?.to_string();

    let latest_ts: HashMap<String, i64> = discovery::fetch_room_list_via_sliding_sync(client)
        .await?
        .into_iter()
        .filter_map(|r| Some((r.room_id, r.last_event_ts?)))
        .collect();

    // Spaces hold no conversation: skip them like discovery does.
    let joined_rooms: Vec<_> = client
        .joined_rooms()
        .into_iter()
        .filter(|room| !room.is_space())
        .collect();
    // ponytail: the CLI's rule for never-crawled rooms (crawl::decision), with
    // no crawl DB: every run re-reads the window, from the IndexedDB event
    // cache for what was fetched before. Port the DB if that proves slow.
    let rooms: Vec<_> = joined_rooms
        .iter()
        .filter(|room| {
            !matches!(
                (window_start_ts, latest_ts.get(room.room_id().as_str())),
                (Some(start), Some(ts)) if *ts < start
            )
        })
        .cloned()
        .collect();

    let total = rooms.len();
    let user_id_ref = &user_id;
    let mut results = futures_util::stream::iter(rooms)
        .map(|room| async move {
            let name = room
                .display_name()
                .await
                .map(|n| n.to_string())
                .unwrap_or_else(|_| room.room_id().to_string());
            let crawled = crawl::crawl_room(
                &room,
                window_start_ts,
                window_end_ts,
                user_id_ref,
                &name,
                |_, _, _, _| {},
            )
            .await;
            (room.room_id().to_string(), name, crawled)
        })
        .buffer_unordered(crawl::MAX_CONCURRENCY);

    let mut inputs = Vec::new();
    let mut done = 0u32;
    while let Some((room_id, name, (result, detailed, room_type))) = results.next().await {
        done += 1;
        let message = match &result {
            Ok(_) => name.clone(),
            Err(e) => format!("✗ {name} ({e:#})"),
        };
        let _ = on_progress.call3(
            &JsValue::NULL,
            &done.into(),
            &(total as u32).into(),
            &message.into(),
        );
        if let (Ok(_), Some(stats), Some(room_type)) = (result, detailed, room_type) {
            inputs.push(stats_builder::RoomStatsInput {
                room_id,
                room_name: Some(name),
                room_type,
                stats,
            });
        }
    }

    let stats =
        stats_builder::build_stats(inputs, &user_id, None, None, &scope, joined_rooms.len())
            .context("Failed to build account stats")?;
    serde_json::to_string_pretty(&stats).context("Failed to serialize stats")
}

fn load_session() -> Result<Option<StoredSession>> {
    storage()?
        .get_item(SESSION_KEY)
        .ok()
        .flatten()
        .map(|saved| serde_json::from_str(&saved).context("Corrupt saved session"))
        .transpose()
}

fn save_session(saved: &StoredSession) -> Result<()> {
    storage()?
        .set_item(SESSION_KEY, &serde_json::to_string(saved)?)
        .map_err(|_| anyhow!("Failed to save the session"))
}

fn storage() -> Result<web_sys::Storage> {
    web_sys::window()
        .context("No window")?
        .local_storage()
        .ok()
        .flatten()
        .context("localStorage is unavailable")
}

/// `bytes` random bytes from WebCrypto, hex encoded.
fn random_hex(bytes: usize) -> Result<String> {
    let mut buf = vec![0u8; bytes];
    web_sys::window()
        .context("No window")?
        .crypto()
        .map_err(|_| anyhow!("WebCrypto is unavailable"))?
        .get_random_values_with_u8_array(&mut buf)
        .map_err(|_| anyhow!("WebCrypto failed"))?;
    Ok(buf.iter().map(|b| format!("{b:02x}")).collect())
}

fn js_err(e: anyhow::Error) -> JsError {
    JsError::new(&format!("{e:#}"))
}
