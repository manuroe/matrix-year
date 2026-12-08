/// SDK utilities for client management and encryption state synchronization
///
/// This module provides helper functions for:
/// - Restoring a Matrix SDK Client for a given account
/// - Synchronizing encryption state via minimal sliding sync
use anyhow::{Context, Result};
use matrix_sdk::encryption::verification::{Emoji, VerificationRequest};
use matrix_sdk::encryption::{BackupDownloadStrategy, EncryptionSettings};
use matrix_sdk::sliding_sync::SlidingSync;
use matrix_sdk::{Client, ClientBuilder};
#[cfg(not(target_family = "wasm"))]
use std::fs;
use std::future::Future;
#[cfg(not(target_family = "wasm"))]
use std::path::{Path, PathBuf};
use std::time::Duration;
#[cfg(not(target_family = "wasm"))]
use url::Url;

/// Minimum number of sync iterations required to ensure encryption state
/// (including cross-signing verification status) is fully updated after
/// recovery key verification or other encryption-related operations.
///
/// Testing showed that 3 iterations reliably synchronizes the verification
/// state, while fewer iterations may leave the state incomplete.
const MIN_SYNC_ITERATIONS_FOR_VERIFICATION: usize = 3;

/// `?` for SDK results in code shared with the web app.
///
/// `anyhow` needs `Send + Sync` errors; on wasm the SDK's errors are neither,
/// so there they become their message and their sources' messages.
pub trait SdkResultExt<T> {
    fn anyhow(self) -> Result<T>;
}

#[cfg(not(target_family = "wasm"))]
impl<T, E: std::error::Error + Send + Sync + 'static> SdkResultExt<T> for Result<T, E> {
    fn anyhow(self) -> Result<T> {
        Ok(self?)
    }
}

#[cfg(target_family = "wasm")]
impl<T, E: std::error::Error> SdkResultExt<T> for Result<T, E> {
    fn anyhow(self) -> Result<T> {
        self.map_err(|e| {
            let mut message = e.to_string();
            let mut source = e.source();
            while let Some(s) = source {
                message = format!("{message}: {s}");
                source = s.source();
            }
            anyhow::Error::msg(message)
        })
    }
}

/// Client builder shared by every command: SQLite store plus `with_settings`.
#[cfg(not(target_family = "wasm"))]
pub fn client_builder(sdk_store_dir: PathBuf, passphrase: &str) -> ClientBuilder {
    with_settings(Client::builder().sqlite_store(sdk_store_dir, Some(passphrase)))
}

/// The web app's client builder: IndexedDB stores whose names start with
/// `store`, encrypted with `passphrase`, plus `with_settings`.
#[cfg(target_family = "wasm")]
pub fn client_builder(store: &str, passphrase: &str) -> ClientBuilder {
    with_settings(Client::builder().indexeddb_store(store, Some(passphrase)))
}

/// Settings of every client, CLI and web.
///
/// The E2EE settings equal the SDK defaults today; they are spelled out so a
/// future default change cannot make `my` create cross-signing or a key backup
/// (golden rule 2). Room keys are downloaded explicitly, per room, by the crawl.
///
/// DMs follow Element X: listed in `m.direct` and at most 2 active members.
fn with_settings(builder: ClientBuilder) -> ClientBuilder {
    builder
        .dm_room_definition(matrix_sdk_base::DmRoomDefinition::TwoMembers)
        .with_encryption_settings(EncryptionSettings {
            auto_enable_cross_signing: false,
            auto_enable_backups: false,
            backup_download_strategy: BackupDownloadStrategy::Manual,
        })
}

/// Makes every later sync request leave the user's presence untouched.
///
/// The SDK sends `set_presence: online` with each sync by default, which would
/// mark the user online (golden rule 1). With `immediate = false` this only
/// changes the client's local default: no request is sent.
pub async fn stay_offline(client: &Client) -> Result<()> {
    #[allow(clippy::disallowed_methods)]
    client
        .set_presence(
            matrix_sdk::ruma::presence::PresenceState::Offline,
            None,
            false,
        )
        .await
        .anyhow()
        .context("Failed to set sync presence")
}

/// Restore a Matrix SDK Client for a given account.
///
/// This loads the session metadata and credentials, then recreates the client
/// with the same homeserver and encryption state. Also initializes SDK logging
/// for the account after successful validation.
#[cfg(not(target_family = "wasm"))]
pub async fn restore_client_for_account(account_dir: &Path, account_id: &str) -> Result<Client> {
    use matrix_sdk::authentication::matrix::MatrixSession;
    use matrix_sdk::ruma::UserId;
    use matrix_sdk::{SessionMeta, SessionTokens};

    let sdk_store_dir = account_dir.join("sdk");
    let session_path = account_dir.join("meta/session.json");

    // Validate session files exist before initializing logging
    if !session_path.exists() {
        anyhow::bail!("Session file not found: {}", session_path.display());
    }

    let session_meta: serde_json::Value = serde_json::from_slice(&fs::read(&session_path)?)?;
    let homeserver = session_meta["homeserver"]
        .as_str()
        .context("Missing homeserver in session.json")?;

    let secrets_store = crate::secrets::AccountSecretsStore::new(account_id)?;

    let passphrase = secrets_store
        .get_db_passphrase()
        .context("No database passphrase stored")?;

    let access_token = secrets_store
        .get_access_token()
        .context("No access token stored")?;

    // Initialize SDK logging now that we've validated the session exists
    crate::logging::init_account_logging(account_dir, account_id)
        .context("Failed to initialize SDK logging")?;

    let homeserver_url = Url::parse(homeserver)?;

    let client = client_builder(sdk_store_dir, &passphrase)
        .homeserver_url(homeserver_url)
        .build()
        .await
        .context("Failed to build client")?;
    stay_offline(&client).await?;

    let user_id_parsed = UserId::parse(account_id)?;
    let device_id_str = session_meta["device_id"]
        .as_str()
        .context("Missing device_id")?
        .to_string();

    let session = MatrixSession {
        meta: SessionMeta {
            user_id: user_id_parsed,
            device_id: device_id_str.into(),
        },
        tokens: SessionTokens {
            access_token,
            refresh_token: secrets_store.get_refresh_token(),
        },
    };

    client
        .restore_session(session)
        .await
        .context("Failed to restore session")?;

    Ok(client)
}

/// Sliding sync carrying only to-device messages and E2EE data (no room lists).
///
/// `poll_timeout` is how long the server may hold a request open waiting for
/// new data: zero for one-shot catch-up, longer to wait for a peer device.
pub async fn encryption_sliding_sync(
    client: &Client,
    poll_timeout: Duration,
) -> Result<SlidingSync> {
    use matrix_sdk::ruma::api::client::sync::sync_events::msc4186::request::{ToDevice, E2EE};
    use matrix_sdk::ruma::assign;

    client
        .sliding_sync("enc-verify")
        .anyhow()?
        .poll_timeout(poll_timeout)
        .with_to_device_extension(assign!(ToDevice::default(), { enabled: true }))
        .with_e2ee_extension(assign!(E2EE::default(), { enabled: true }))
        .build()
        .await
        .anyhow()
}

/// Run a minimal sliding sync to update encryption state.
/// This ensures verification_state gets updated without needing a full /sync loop.
pub async fn sync_encryption_state(client: &Client) -> Result<()> {
    use futures_util::StreamExt;

    let sliding_sync = encryption_sliding_sync(client, Duration::ZERO).await?;

    let stream = sliding_sync.sync();
    futures_util::pin_mut!(stream);

    // Run minimal sync iterations to ensure verification_state updates
    for _ in 0..MIN_SYNC_ITERATIONS_FOR_VERIFICATION {
        if let Some(result) = stream.next().await {
            result.anyhow()?;
        } else {
            break;
        }
    }

    Ok(())
}

/// How long to wait for the other device during emoji verification.
const SAS_TIMEOUT: Duration = Duration::from_secs(300);

/// Runs emoji (SAS) verification for an outgoing request, in the CLI and the
/// web app.
///
/// `compare` gets the 7 emojis and returns whether the user says they match.
/// `cancel` resolves when the user gives up. The other device's answers arrive
/// as to-device messages, so an encryption sync runs in the background for the
/// whole flow. Returns `Ok(true)` only once the SDK reports the verification
/// done, `Ok(false)` when the emojis don't match or the user cancelled.
pub async fn verify_with_sas<F, Fut>(
    client: &Client,
    request: VerificationRequest,
    compare: F,
    cancel: impl Future<Output = ()>,
) -> Result<bool>
where
    F: FnOnce([Emoji; 7]) -> Fut,
    Fut: Future<Output = Result<bool>>,
{
    use futures_util::future::{select, Either};
    use futures_util::StreamExt;

    let sync = encryption_sliding_sync(client, Duration::from_secs(10)).await?;
    let sync_task = matrix_sdk::executor::spawn(async move {
        let stream = sync.sync();
        futures_util::pin_mut!(stream);
        while let Some(result) = stream.next().await {
            if let Err(e) = result {
                tracing::warn!("encryption sync during verification failed: {e:#}");
            }
        }
    });

    let flow = matrix_sdk::timeout::timeout(run_sas_flow(&request, compare), SAS_TIMEOUT);
    let outcome = match select(std::pin::pin!(flow), std::pin::pin!(cancel)).await {
        Either::Left((Ok(outcome), _)) => outcome,
        // Tells the other device to stop waiting.
        Either::Left((Err(_), _)) => {
            request.cancel().await.ok();
            Err(anyhow::anyhow!("timed out waiting for the other device"))
        }
        Either::Right(_) => {
            request.cancel().await.ok();
            Ok(false)
        }
    };
    sync_task.abort();

    // If the other device confirmed last, our `m.key.verification.done` is still
    // queued; it only cross-signs us once it receives it. Send it before exiting.
    if matches!(outcome, Ok(true)) {
        sync_encryption_state(client).await?;
    }
    outcome
}

async fn run_sas_flow<F, Fut>(request: &VerificationRequest, compare: F) -> Result<bool>
where
    F: FnOnce([Emoji; 7]) -> Fut,
    Fut: Future<Output = Result<bool>>,
{
    use futures_util::StreamExt;
    use matrix_sdk::encryption::verification::{SasState, VerificationRequestState};

    // 1. Wait for the other device to accept, then start SAS (or accept theirs).
    let mut request_changes = request.changes();
    let sas = loop {
        if request.is_ready() {
            if let Some(sas) = request.start_sas().await.anyhow()? {
                break sas;
            }
        }
        match request_changes.next().await {
            Some(VerificationRequestState::Transitioned { verification }) => {
                let sas = verification
                    .sas()
                    .context("other device started an unsupported verification method")?;
                sas.accept().await.anyhow()?;
                break sas;
            }
            Some(VerificationRequestState::Cancelled(info)) => {
                anyhow::bail!("cancelled: {}", info.reason())
            }
            Some(_) => {}
            None => anyhow::bail!("verification request ended"),
        }
    };

    // 2. Compare emojis, then wait for both sides to confirm.
    let mut sas_changes = sas.changes();
    let mut compare = Some(compare);
    loop {
        if let Some(emojis) = sas.emoji() {
            if let Some(compare) = compare.take() {
                if compare(emojis).await? {
                    sas.confirm()
                        .await
                        .anyhow()
                        .context("failed to confirm SAS")?;
                } else {
                    sas.cancel().await.ok();
                    return Ok(false);
                }
            }
        }
        if sas.is_done() {
            return Ok(true);
        }
        match sas_changes.next().await {
            Some(SasState::Cancelled(info)) => anyhow::bail!("cancelled: {}", info.reason()),
            Some(_) => {}
            None => anyhow::bail!("verification ended"),
        }
    }
}
