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
use matrix_sdk::authentication::oauth::registration::{
    ApplicationType, ClientMetadata, Localized, OAuthGrantType,
};
use matrix_sdk::authentication::oauth::{
    ClientId, ClientRegistrationData, OAuthSession, UserSession,
};
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::{OwnedUserId, UserId};
use matrix_sdk::utils::UrlOrQuery;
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
/// Page the homeserver's login page redirects to, next to index.html.
const OAUTH_CALLBACK: &str = "oauth-callback.html";
/// `client_uri` registered when the app runs on localhost, which MAS refuses
/// for web clients (docs/web.md).
const PROJECT_URL: &str = "https://github.com/manuroe/matrix-year";

/// What restoring the client needs, kept as Aurora keeps it: the Matrix
/// session, the store passphrase and the store name, in localStorage.
#[derive(Serialize, Deserialize)]
struct StoredSession {
    homeserver: String,
    user_id: String,
    device_id: String,
    access_token: String,
    refresh_token: Option<String>,
    /// OAuth 2.0 client ID; none for a password login.
    oauth_client_id: Option<String>,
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

/// Renders a stats JSON document as a report in `format` (`html` or `md`),
/// with every section, as the CLI's `--full`.
#[wasm_bindgen]
pub fn render_report(stats_json: &str, format: &str) -> Result<String, JsError> {
    use my::commands::render::{html, md};

    let stats = parse(stats_json)?;
    match format {
        "html" => html::render(&stats, true),
        _ => md::render(&stats, true),
    }
    .map_err(js_err)
}

/// Renders a stats JSON document as the share deck: JSON text
/// `[{"slug": "1-what", "svg": "<svg ...", "alt": "..."}, ...]`.
#[wasm_bindgen]
pub fn render_cards(stats_json: &str) -> Result<String, JsError> {
    let stats = parse(stats_json)?;
    let cards = my::commands::render::card::render(&stats, true).map_err(js_err)?;
    serde_json::to_string(&cards)
        .context("Failed to serialize cards")
        .map_err(js_err)
}

/// Renders a stats JSON document as the private details of cards 1 to 8: JSON
/// text `[{"slug": "1-what", "title": "What you sent", "html": "<section ..."}, ...]`.
#[wasm_bindgen]
pub fn render_details(stats_json: &str) -> Result<String, JsError> {
    let stats = parse(stats_json)?;
    let details = my::commands::render::detail::render(&stats).map_err(js_err)?;
    serde_json::to_string(&details)
        .context("Failed to serialize details")
        .map_err(js_err)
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

    /// Verifies this device with emojis, with one of the user's other
    /// devices, like `my login`. `on_emojis(emojis)` gets 7 `[symbol,
    /// description]` pairs and returns a Promise of whether they match;
    /// `cancelled` is a Promise that resolves when the user cancels. Resolves
    /// to true once verified, false when cancelled or the emojis differ.
    pub async fn verify_with_emoji(
        &self,
        on_emojis: js_sys::Function,
        cancelled: js_sys::Promise,
    ) -> Result<bool, JsError> {
        verify_with_emoji(&self.client, &on_emojis, cancelled)
            .await
            .map_err(js_err)
    }

    /// Crawls the window and returns its stats JSON. `on_progress(progress)`
    /// is called when a room starts, advances or ends; `progress` is
    /// `{ done, total, window_start, rooms: [{ id, name, oldest_ts,
    /// newest_ts, events }], failed: ["name (error)"], skipped }`: rooms done
    /// (cached ones included) of rooms to crawl, the window start (ms, null
    /// for all time), the rooms being read with how far back they got, the
    /// failures and how many rooms were skipped. Adding a room ID to `skip`
    /// (a JS `Set`) stops that room's pagination after its current batch;
    /// what was read so far counts, and the next crawl finishes the room.
    pub async fn crawl(
        &self,
        window: String,
        on_progress: js_sys::Function,
        skip: js_sys::Set,
    ) -> Result<String, JsError> {
        crawl_window(&self.client, &window, &on_progress, &skip)
            .await
            .map_err(js_err)
    }

    /// Logs out on the homeserver, deleting this device, and forgets the
    /// session. app.js then reloads, which deletes the IndexedDB stores.
    pub async fn logout(&self) -> Result<(), JsError> {
        // Password session: `/logout` deletes the device. OAuth: revoking the
        // token ends the MAS session, which deletes the device.
        // Like `my logout`: local data goes even if the homeserver can't be reached.
        if let Err(e) = self.client.logout().await {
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
    let meta = SessionMeta {
        user_id: UserId::parse(&saved.user_id)?,
        device_id: saved.device_id.into(),
    };
    let tokens = SessionTokens {
        access_token: saved.access_token,
        refresh_token: saved.refresh_token,
    };
    let session: AuthSession = match saved.oauth_client_id {
        Some(client_id) => OAuthSession {
            client_id: ClientId::new(client_id),
            user: UserSession { meta, tokens },
        }
        .into(),
        None => MatrixSession { meta, tokens }.into(),
    };
    client
        .restore_session(session)
        .await
        .anyhow()
        .context("Failed to restore session")?;

    Ok(Some(Session {
        client,
        store: saved.store,
    }))
}

/// A login in progress: the homeserver is found and the client built. The
/// user logs in with OAuth 2.0 when the homeserver supports it, else with a
/// password.
#[wasm_bindgen]
pub struct Login {
    client: Client,
    store: String,
    passphrase: String,
    user: Option<OwnedUserId>,
    oauth: bool,
}

#[wasm_bindgen]
impl Login {
    /// Finds the homeserver, and how it logs in, from a user ID
    /// (`@alice:example.org`) or a server (`example.org`,
    /// `https://matrix.example.org`).
    pub async fn start(user_or_server: String) -> Result<Login, JsError> {
        start_login(&user_or_server).await.map_err(js_err)
    }

    /// The user ID, when one was given rather than a server.
    #[wasm_bindgen(getter)]
    pub fn user_id(&self) -> Option<String> {
        self.user.as_ref().map(|u| u.to_string())
    }

    /// True when the homeserver logs in with OAuth 2.0 (MAS): use
    /// `oauth_url` then `finish_oauth`. Else use `password`.
    #[wasm_bindgen(getter)]
    pub fn oauth(&self) -> bool {
        self.oauth
    }

    /// Registers the app with the homeserver's authorization server and
    /// returns its login page URL. The SDK keeps the pending login in memory:
    /// app.js opens the page in a popup so that this page stays loaded.
    pub async fn oauth_url(&self) -> Result<String, JsError> {
        self.oauth_url_inner().await.map_err(js_err)
    }

    /// Finishes the OAuth 2.0 login with the URL the login page redirected
    /// the popup to, and saves the session.
    pub async fn finish_oauth(&self, callback_url: String) -> Result<Session, JsError> {
        self.finish_oauth_inner(&callback_url).await.map_err(js_err)
    }

    /// Logs in with a password, like `my login`, and saves the session.
    /// `user` is a user ID or a username on the server.
    pub async fn password(&self, user: String, password: String) -> Result<Session, JsError> {
        self.password_inner(&user, &password).await.map_err(js_err)
    }
}

impl Login {
    async fn oauth_url_inner(&self) -> Result<String> {
        let (redirect_uri, registration) = oauth_registration()?;
        let mut builder = self
            .client
            .oauth()
            .login(redirect_uri, None, Some(registration), None);
        // Prefills the login page.
        if let Some(user_id) = &self.user {
            builder = builder.user_id_hint(user_id);
        }
        let data = builder
            .build()
            .await
            .anyhow()
            .context("Failed to start the OAuth 2.0 login")?;
        Ok(data.url.to_string())
    }

    async fn finish_oauth_inner(&self, callback_url: &str) -> Result<Session> {
        let url = url::Url::parse(callback_url).context("Bad callback URL")?;
        self.client
            .oauth()
            .finish_login(UrlOrQuery::Url(url))
            .await
            .anyhow()
            .context("login failed")?;
        self.logged_in().await
    }

    async fn password_inner(&self, user: &str, password: &str) -> Result<Session> {
        self.client
            .matrix_auth()
            .login_username(user.trim(), password.trim())
            .initial_device_display_name("matrix-year-web")
            // Short-lived access tokens where the server offers them; `set_up` saves refreshed ones.
            .request_refresh_token()
            .send()
            .await
            .anyhow()
            .context("login failed")?;
        self.logged_in().await
    }

    /// Saves the new session and syncs its encryption state.
    async fn logged_in(&self) -> Result<Session> {
        let (meta, tokens, oauth_client_id) = match self.client.session() {
            Some(AuthSession::Matrix(s)) => (s.meta, s.tokens, None),
            Some(AuthSession::OAuth(s)) => {
                (s.user.meta, s.user.tokens, Some(s.client_id.to_string()))
            }
            _ => anyhow::bail!("unexpected session type"),
        };
        save_session(&StoredSession {
            homeserver: self.client.homeserver().to_string(),
            user_id: meta.user_id.to_string(),
            device_id: meta.device_id.to_string(),
            access_token: tokens.access_token,
            refresh_token: tokens.refresh_token,
            oauth_client_id,
            passphrase: self.passphrase.clone(),
            store: self.store.clone(),
        })?;

        // Uploads this device's keys and fetches the cross-signing state.
        my::sdk::sync_encryption_state(&self.client).await?;

        Ok(Session {
            client: self.client.clone(),
            store: self.store.clone(),
        })
    }
}

async fn start_login(user_or_server: &str) -> Result<Login> {
    let input = user_or_server.trim();
    // A user ID names its server, as in MAS's login page; anything else is the server.
    let (server, user) = if input.starts_with('@') {
        let user = UserId::parse(input).context("Not a user ID like @alice:example.org")?;
        (user.server_name().to_string(), Some(user))
    } else {
        (input.to_owned(), None)
    };
    anyhow::ensure!(!server.is_empty(), "Enter a user ID or a server");

    // A fresh store per login, like Aurora; the passphrase is as long as the CLI's.
    let passphrase = random_hex(32)?;
    let store = format!("{STORE_PREFIX}{}", random_hex(8)?);

    let client = my::sdk::client_builder(&store, &passphrase)
        .server_name_or_homeserver_url(&server)
        .handle_refresh_tokens()
        .build()
        .await
        .anyhow()
        .context("Failed to find the homeserver")?;
    set_up(&client).await?;

    // OAuth 2.0 when the homeserver advertises an authorization server (MAS).
    let oauth = match client.oauth().server_metadata().await {
        Err(e) if e.is_not_supported() => false,
        result => {
            result
                .anyhow()
                .context("Failed to read the homeserver's OAuth 2.0 metadata")?;
            true
        }
    };

    Ok(Login {
        client,
        store,
        passphrase,
        user,
        oauth,
    })
}

/// The redirect URI and the client metadata the app registers with, both
/// derived from the page's URL.
///
/// MAS's default policy wants a web client's `client_uri` and redirect URIs on
/// https, not localhost, and on the same host. On localhost the app registers
/// as a native client instead: MAS accepts `http://localhost` redirect URIs
/// for those, and the `client_uri` is the project's page.
fn oauth_registration() -> Result<(url::Url, ClientRegistrationData)> {
    let href = web_sys::window()
        .context("No window")?
        .location()
        .href()
        .map_err(|_| anyhow!("No page URL"))?;
    let page = url::Url::parse(&href)?;
    let redirect_uri = page.join(OAUTH_CALLBACK)?;
    let (application_type, client_uri) =
        if matches!(page.host_str(), Some("localhost" | "127.0.0.1" | "[::1]")) {
            (ApplicationType::Native, url::Url::parse(PROJECT_URL)?)
        } else {
            (ApplicationType::Web, page.join("./")?)
        };

    let mut metadata = ClientMetadata::new(
        application_type,
        vec![OAuthGrantType::AuthorizationCode {
            redirect_uris: vec![redirect_uri.clone()],
        }],
        Localized::new(client_uri, None),
    );
    metadata.client_name = Some(Localized::new("matrix-year".to_owned(), None));
    Ok((redirect_uri, Raw::new(&metadata)?.into()))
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

/// Same request as `commands::login::maybe_verify_device`: to the user's own
/// identity, so to all their devices; the first to accept wins. Only this app
/// sends requests: incoming ones are never accepted (golden rule 2).
async fn verify_with_emoji(
    client: &Client,
    on_emojis: &js_sys::Function,
    cancelled: js_sys::Promise,
) -> Result<bool> {
    use matrix_sdk::ruma::events::key::verification::VerificationMethod;
    use wasm_bindgen_futures::JsFuture;

    let user_id = client.user_id().context("Not logged in")?;
    let identity = client
        .encryption()
        .get_user_identity(user_id)
        .await
        .anyhow()
        .context("failed to get user identity")?
        .context("No cross-signing identity found. Use the recovery key instead.")?;
    let request = identity
        .request_verification_with_methods(vec![VerificationMethod::SasV1])
        .await
        .anyhow()
        .context("failed to request verification")?;

    let compare = |emojis: [matrix_sdk::encryption::verification::Emoji; 7]| async move {
        let pairs: js_sys::Array = emojis
            .iter()
            .map(|e| js_sys::Array::of2(&e.symbol.into(), &e.description.into()))
            .collect();
        let answer = on_emojis
            .call1(&JsValue::NULL, &pairs)
            .map_err(|e| anyhow!("{e:?}"))?;
        let answer = JsFuture::from(js_sys::Promise::resolve(&answer))
            .await
            .map_err(|e| anyhow!("{e:?}"))?;
        Ok(answer.as_bool() == Some(true))
    };
    let cancel = async {
        let _ = JsFuture::from(cancelled).await;
    };
    my::sdk::verify_with_sas(client, request, compare, cancel).await
}

/// What `on_progress` gets, as a JS object. app.js reads this shape.
#[derive(Serialize)]
struct CrawlProgress {
    done: usize,
    total: usize,
    window_start: Option<i64>,
    /// Rooms being read, like the CLI's spinners; while `members` is set,
    /// the rooms whose member list is being fetched.
    rooms: Vec<RoomProgress>,
    failed: Vec<String>,
    /// Rooms the user skipped before they were fully read.
    skipped: usize,
    /// Step outside the room crawl, shown as the status line.
    phase: Option<&'static str>,
    /// `[done, total]` rooms whose member list is read; while set, the bar
    /// shows it instead of `done`/`total`.
    members: Option<[usize; 2]>,
}

#[derive(Serialize)]
struct RoomProgress {
    id: String,
    name: String,
    /// Oldest event reached so far.
    oldest_ts: Option<i64>,
    newest_ts: Option<i64>,
    events: usize,
}

fn report(on_progress: &js_sys::Function, progress: &std::cell::RefCell<CrawlProgress>) {
    let json = serde_json::to_string(&*progress.borrow()).unwrap_or_default();
    if let Ok(value) = js_sys::JSON::parse(&json) {
        let _ = on_progress.call1(&JsValue::NULL, &value);
    }
}

/// The web counterpart of `commands::crawl::crawl_account`.
async fn crawl_window(
    client: &Client,
    window: &str,
    on_progress: &js_sys::Function,
    skip: &js_sys::Set,
) -> Result<String> {
    let scope = WindowScope::parse(window).context("Failed to parse window")?;
    let (window_start_ts, window_end_ts) = scope.to_timestamp_range();
    let user_id = client.user_id().context("Not logged in")?.to_string();

    let passphrase = load_session()?.context("No saved session")?.passphrase;
    let cache = crawl::room_cache::RoomCache::open(client, &passphrase, &scope.key)
        .await
        .context("Failed to open the room cache")?;

    let latest: HashMap<String, (String, i64)> =
        discovery::fetch_room_list_via_sliding_sync(client)
            .await?
            .into_iter()
            .filter_map(|r| Some((r.room_id, (r.last_event_id?, r.last_event_ts?))))
            .collect();

    // Spaces hold no conversation: never crawled as rooms (`spaces` reads them).
    let joined_rooms: Vec<_> = client
        .joined_rooms()
        .into_iter()
        .filter(|room| !room.is_space())
        .collect();
    // The CLI's rule for never-crawled rooms (crawl::decision), with no crawl
    // DB: rooms quiet since the window start are skipped. Rooms unchanged
    // since the last crawl of the window come from the room cache.
    let rooms: Vec<_> = joined_rooms
        .iter()
        .filter(|room| {
            !matches!(
                (window_start_ts, latest.get(room.room_id().as_str())),
                (Some(start), Some((_, ts))) if *ts < start
            )
        })
        .cloned()
        .collect();

    let progress = std::cell::RefCell::new(CrawlProgress {
        done: 0,
        total: rooms.len(),
        window_start: window_start_ts,
        rooms: Vec::new(),
        failed: Vec::new(),
        skipped: 0,
        phase: None,
        members: None,
    });
    report(on_progress, &progress);
    // Member lists not stored yet, before messages: every room on a first crawl.
    // The rooms whose member list is read show in the room list, by name.
    let room_names: HashMap<String, String> = joined_rooms
        .iter()
        .map(|room| {
            let name = room
                .cached_display_name()
                .map_or_else(|| room.room_id().to_string(), |n| n.to_string());
            (room.room_id().to_string(), name)
        })
        .collect();
    let members_progress = |done, total, reading: &[String]| {
        let mut p = progress.borrow_mut();
        p.phase = Some("Reading room members…");
        p.members = Some([done, total]);
        p.rooms = reading
            .iter()
            .map(|id| RoomProgress {
                name: room_names.get(id).cloned().unwrap_or_else(|| id.clone()),
                id: id.clone(),
                oldest_ts: None,
                newest_ts: None,
                events: 0,
            })
            .collect();
        drop(p);
        report(on_progress, &progress);
    };
    crawl::members::fetch_missing(client, &cache, &joined_rooms, &latest, members_progress).await;
    {
        let mut p = progress.borrow_mut();
        p.phase = None;
        p.members = None;
        p.rooms.clear();
    }
    report(on_progress, &progress);
    let (user_id_ref, cache_ref, latest_ref, progress_ref) = (&user_id, &cache, &latest, &progress);
    let mut results = futures_util::stream::iter(rooms)
        .map(|room| async move {
            let name = room
                .display_name()
                .await
                .map(|n| n.to_string())
                .unwrap_or_else(|_| room.room_id().to_string());
            let room_id = room.room_id().to_string();
            progress_ref.borrow_mut().rooms.push(RoomProgress {
                id: room_id.clone(),
                name: name.clone(),
                oldest_ts: None,
                newest_ts: None,
                events: 0,
            });
            report(on_progress, progress_ref);
            let latest_event_id = latest_ref
                .get(room.room_id().as_str())
                .map(|(id, _)| id.as_str());
            let crawled = crawl::crawl_room(
                &room,
                cache_ref,
                latest_event_id,
                window_start_ts,
                window_end_ts,
                user_id_ref,
                &name,
                |_, oldest_ts, newest_ts, events| {
                    if let Some(r) = progress_ref
                        .borrow_mut()
                        .rooms
                        .iter_mut()
                        .find(|r| r.id == room_id)
                    {
                        (r.oldest_ts, r.newest_ts, r.events) = (oldest_ts, newest_ts, events);
                    }
                    report(on_progress, progress_ref);
                },
                || skip.has(&JsValue::from_str(&room_id)),
            )
            .await;
            (room_id, name, crawled)
        })
        .buffer_unordered(crawl::MAX_CONCURRENCY);

    let mut inputs = Vec::new();
    while let Some((room_id, name, crawled)) = results.next().await {
        let crawl::RoomCrawl {
            read: result,
            detailed,
            room_type,
            opened,
        } = crawled;
        {
            let mut p = progress.borrow_mut();
            p.done += 1;
            p.rooms.retain(|r| r.id != room_id);
            match &result {
                Ok(Some(read)) if read.skipped => p.skipped += 1,
                Err(e) => p.failed.push(format!("{name} ({e:#})")),
                _ => {}
            }
        }
        report(on_progress, &progress);
        if let (Ok(_), Some(stats), Some(room_type)) = (result, detailed, room_type) {
            inputs.push(stats_builder::RoomStatsInput {
                room_id,
                room_name: Some(name),
                room_type,
                stats,
                opened,
            });
        }
    }

    let crawled: HashMap<_, _> = inputs
        .iter()
        .map(|input| (input.room_id.clone(), &input.stats))
        .collect();
    progress.borrow_mut().phase = Some("Reading spaces…");
    report(on_progress, &progress);
    let spaces = crawl::spaces::load_spaces(
        client,
        &cache,
        &latest,
        window_start_ts,
        window_end_ts,
        &user_id,
    )
    .await;

    let mut network = crawl::members::load_network(
        client,
        &cache,
        &joined_rooms,
        &latest,
        &crawled,
        window_start_ts,
        members_progress,
    )
    .await;
    {
        let mut p = progress.borrow_mut();
        p.phase = None;
        p.members = None;
        p.rooms.clear();
    }
    report(on_progress, &progress);
    network.spaces = spaces;

    let stats = stats_builder::build_stats(
        inputs,
        &user_id,
        None,
        None,
        &scope,
        joined_rooms.len(),
        &network,
    )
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

/// No outer context: the status line shows the version message as is.
fn parse(stats_json: &str) -> Result<my::stats::Stats, JsError> {
    my::stats::Stats::from_json(stats_json).map_err(js_err)
}

fn js_err(e: anyhow::Error) -> JsError {
    JsError::new(&format!("{e:#}"))
}
