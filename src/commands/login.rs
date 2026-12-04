use anyhow::{Context, Result};
use matrix_sdk::{AuthSession, Client};
use rand::{distr::Alphanumeric, RngExt};
use rpassword::prompt_password;
use std::env;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

#[derive(serde::Serialize, serde::Deserialize)]
pub struct SessionMetaFile {
    pub user_id: String,
    pub device_id: String,
    pub homeserver: String,
}

pub async fn run(user_id_flag: Option<String>) -> Result<()> {
    // Resolve data root
    let data_root = resolve_data_root()?;
    let accounts_root = data_root.join("accounts");
    fs::create_dir_all(&accounts_root)
        .with_context(|| format!("create accounts dir at {}", accounts_root.display()))?;

    // List existing accounts for information when no --user-id provided
    if user_id_flag.is_none() {
        let mut existing_accounts = Vec::new();
        if accounts_root.exists() {
            for entry in fs::read_dir(&accounts_root)? {
                let entry = entry?;
                if entry.file_type()?.is_dir() {
                    let dirname = entry.file_name().to_string_lossy().to_string();
                    let uid = dirname.replace('_', ":");
                    existing_accounts.push(uid);
                }
            }
        }

        if !existing_accounts.is_empty() {
            eprintln!("Existing accounts:");
            for account in &existing_accounts {
                eprintln!("  - {}", account);
            }
            eprintln!();
        }

        eprintln!("Add a new account.");
    }

    // Perform interactive login, which will prompt for credentials
    let (client, account_id, restored) = login_interactive(user_id_flag, &accounts_root).await?;

    // Initialize encryption and cross-signing
    initialize_encryption(&client).await?;

    // Sync encryption state (cross-signing keys, device lists, verification status, etc.)
    crate::sdk::sync_encryption_state(&client).await?;

    // If cross-signing exists but device is not verified, offer verification UX
    maybe_verify_device(&client).await?;

    if restored {
        eprintln!("Session restored for {}", account_id);
    } else {
        eprintln!("Logged in and stored credentials for {}", account_id);
    }

    // Gracefully shut down the client and give background tasks time to complete
    drop(client);
    tokio::time::sleep(tokio::time::Duration::from_millis(100)).await;

    Ok(())
}

async fn login_interactive(
    user_id_flag: Option<String>,
    accounts_root: &Path,
) -> Result<(Client, String, bool)> {
    // Prompt for credentials in the correct order: server, user id, password
    let server = prompt(
        "Server (e.g., matrix.org or https://matrix.example.org; empty to use the user ID's): ",
    )?;
    let server_trim = server.trim();

    // Use provided user_id or prompt for it
    let user_input = match user_id_flag {
        Some(uid) => uid,
        None => {
            let input = prompt("User ID or username (e.g., @alice:example.org or alice): ")?;
            input.trim().to_owned()
        }
    };

    let password = prompt_password("Password: ")?;

    login_with_credentials(server_trim, &user_input, &password, accounts_root).await
}

/// Non-interactive login function for testing.
/// Takes credentials as parameters instead of prompting.
pub async fn login_with_credentials(
    server: &str,
    user_input: &str,
    password: &str,
    accounts_root: &Path,
) -> Result<(Client, String, bool)> {
    // An empty server field falls back to the server part of a full user ID.
    let server = match (server, user_input.split_once(':')) {
        ("", Some((_, user_server))) if user_input.starts_with('@') => user_server,
        _ => server,
    };
    if server.is_empty() {
        anyhow::bail!("Server is required unless the user ID is complete (@alice:example.org)");
    }

    // Extract actual user ID if it's a full ID, otherwise we'll get it after login
    let account_id_hint = if user_input.starts_with('@') && user_input.contains(':') {
        user_input.to_string()
    } else {
        // We'll determine the full user ID after login
        format!("@{}:{}", user_input, server)
    };

    let account_dir = accounts_root.join(account_id_to_dirname(&account_id_hint));
    let created_dir = !account_dir.exists();
    let result = login_into_dir(
        server,
        user_input,
        password,
        accounts_root,
        &account_dir,
        &account_id_hint,
    )
    .await;
    // A failed login (wrong server or password) must not leave an account behind.
    // Only a dir this login created is removed: an existing account keeps its files.
    if result.is_err() && created_dir {
        let _ = fs::remove_dir_all(&account_dir);
    }
    result
}

async fn login_into_dir(
    server: &str,
    user_input: &str,
    password: &str,
    accounts_root: &Path,
    account_dir: &Path,
    account_id_hint: &str,
) -> Result<(Client, String, bool)> {
    fs::create_dir_all(account_dir.join("meta"))?;

    let sdk_store_dir = account_dir.join("sdk");
    // Remove old SDK database if it exists to ensure a fresh start with new passphrase
    if sdk_store_dir.exists() {
        fs::remove_dir_all(&sdk_store_dir).with_context(|| {
            format!(
                "failed to remove old SDK database at {}",
                sdk_store_dir.display()
            )
        })?;
    }
    fs::create_dir_all(&sdk_store_dir)?;

    // Always generate a new db_passphrase and overwrite secrets on login
    let passphrase = generate_passphrase();

    // The SDK resolves a server name via .well-known (example.org → matrix.example.org)
    // and also accepts a full homeserver URL.
    let client = crate::sdk::client_builder(sdk_store_dir.clone(), &passphrase)
        .server_name_or_homeserver_url(candidate_from_input(server))
        .build()
        .await
        .context("Failed to find the homeserver")?;
    crate::sdk::stay_offline(&client).await?;
    let homeserver_url = client.homeserver().to_string();

    // Perform interactive login using the credentials collected earlier
    client
        .matrix_auth()
        .login_username(user_input, password.trim())
        .initial_device_display_name("matrix-year-cli")
        .send()
        .await
        .context("login failed")?;

    // Persist session meta and tokens
    let session = match client.session() {
        Some(AuthSession::Matrix(s)) => s.clone(),
        _ => anyhow::bail!("unexpected session type"),
    };

    let actual_user_id = session.meta.user_id.to_string();
    let device_id = session.meta.device_id.to_string();
    let meta = SessionMetaFile {
        user_id: actual_user_id.clone(),
        device_id,
        homeserver: homeserver_url.clone(),
    };
    let session_path = account_dir.join("meta/session.json");
    fs::write(&session_path, serde_json::to_vec(&meta)?)?;

    // Store credentials in secure secrets store
    let mut secrets_store = crate::secrets::AccountSecretsStore::new(&actual_user_id)?;
    secrets_store.store_credentials(
        Some(passphrase.clone()),
        Some(session.tokens.access_token.clone()),
        session.tokens.refresh_token.clone(),
    )?;

    // Ensure the on-disk account directory matches the actual user ID returned by the server.
    // This handles cases where the server returns a different or more canonical user ID than
    // the hint derived from the user input (e.g., different homeserver or normalization).
    if actual_user_id != account_id_hint {
        let correct_account_dir = accounts_root.join(account_id_to_dirname(&actual_user_id));

        if correct_account_dir != account_dir && !correct_account_dir.exists() {
            fs::rename(account_dir, &correct_account_dir).with_context(|| {
                format!(
                    "Failed to move account directory from {} to {}",
                    account_dir.display(),
                    correct_account_dir.display()
                )
            })?;
        }
    }

    Ok((client, actual_user_id, false))
}

pub async fn initialize_encryption(_client: &Client) -> Result<()> {
    // The SDK initializes encryption automatically after login/restore.
    Ok(())
}

pub async fn maybe_verify_device(client: &Client) -> Result<()> {
    // Check cross-signing and device verification status
    let user_id = client
        .user_id()
        .context("no user id after login")?
        .to_owned();
    let own_device = client
        .encryption()
        .get_own_device()
        .await
        .context("failed to get own device")?;

    let is_verified = own_device
        .as_ref()
        .map(|d| d.is_verified())
        .unwrap_or(false);

    // Check if the account has cross-signing set up by fetching the user identity
    // This queries the server for the user's cross-signing keys
    let user_identity = client
        .encryption()
        .get_user_identity(&user_id)
        .await
        .context("failed to get user identity")?;

    let account_has_cross_signing = user_identity.is_some();

    // Also check if secret storage (recovery) is available
    let secret_storage_available = client
        .encryption()
        .secret_storage()
        .is_enabled()
        .await
        .unwrap_or(false);

    // Also check local cross-signing status
    let xsign = client
        .encryption()
        .cross_signing_status()
        .await
        .context("failed to get cross-signing status")?;

    let xsign_local = xsign.has_master && xsign.has_self_signing && xsign.has_user_signing;

    eprintln!("Cross-signing status:");
    eprintln!("  Account has cross-signing: {}", account_has_cross_signing);
    eprintln!("  Secret storage enabled: {}", secret_storage_available);
    eprintln!(
        "  Local keys available: master={}, self={}, user={}",
        xsign.has_master, xsign.has_self_signing, xsign.has_user_signing
    );
    eprintln!("  Device verified: {}", is_verified);

    // If secret storage is enabled, that means cross-signing is set up and we should prompt
    if secret_storage_available && !xsign_local {
        loop {
            eprintln!(
                "\nYour account has cross-signing enabled. This new device must be verified."
            );

            let options = vec![
                "Emoji verification - Compare emojis with another trusted device",
                "Recovery key",
                "Skip verification (⚠️  other Matrix clients may complain about unverified devices)",
            ];

            let choice = inquire::Select::new("Choose verification method:", options).prompt()?;

            match choice {
                "Emoji verification - Compare emojis with another trusted device" => {
                        // Like Element: a request to our own identity goes to all our
                        // devices over to-device messages; the first to accept wins.
                        // Never another user's identity: the SDK would create a DM.
                        let Some(identity) = user_identity.as_ref() else {
                            eprintln!("No cross-signing identity found. Please choose the recovery key method.");
                            continue;
                        };

                        let req = identity
                            .request_verification_with_methods(vec![
                                matrix_sdk::ruma::events::key::verification::VerificationMethod::SasV1,
                            ])
                            .await
                            .context("failed to request verification")?;

                        eprintln!("\nAccept the verification request on one of your other devices...");
                        match verify_with_sas(client, req).await {
                            Ok(true) => {
                                eprintln!("✓ Device verified via SAS.");
                                break;
                            }
                            Ok(false) => eprintln!("SAS verification cancelled."),
                            Err(e) => eprintln!("SAS verification failed: {:#}", e),
                        }
                    }
                    "Recovery key" => {
                        let key = prompt("\nEnter your recovery key: ")?;
                        verify_with_recovery_key(client, key.trim()).await?;
                        break;
                    }
                    "Skip verification (⚠️  other Matrix clients may complain about unverified devices)" => {
                        eprintln!("\n⚠️  WARNING: Device will be unverified");
                        eprintln!("Other Matrix clients may flag this device as unverified, which could be");
                        eprintln!("perceived as a security risk. See:");
                        eprintln!("  https://element.io/blog/verifying-your-devices-is-becoming-mandatory-2");
                        eprintln!("\nYou can verify this device later by running:");
                        eprintln!("  my status");
                        let confirm = prompt("\nProceed without verification? [y/N]: ")?;
                        if matches!(confirm.trim(), "y" | "Y") {
                            eprintln!("Skipped device verification.");
                            break;
                        } else {
                            eprintln!("Returning to verification method selection...");
                        }
                    }
                    _ => {}
                }
        }
    }

    Ok(())
}

/// How long to wait for the other device during emoji verification.
const SAS_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(300);

/// Runs emoji (SAS) verification for an outgoing request.
///
/// The other device's answers arrive as to-device messages, so an encryption
/// sync runs in the background for the whole flow. Returns `Ok(true)` only once
/// the SDK reports the verification done.
async fn verify_with_sas(
    client: &Client,
    request: matrix_sdk::encryption::verification::VerificationRequest,
) -> Result<bool> {
    let sync =
        crate::sdk::encryption_sliding_sync(client, std::time::Duration::from_secs(10)).await?;
    let sync_task = tokio::spawn(async move {
        use futures_util::StreamExt;
        let stream = sync.sync();
        futures_util::pin_mut!(stream);
        while let Some(result) = stream.next().await {
            if let Err(e) = result {
                tracing::warn!("encryption sync during verification failed: {e:#}");
            }
        }
    });

    let outcome = tokio::time::timeout(SAS_TIMEOUT, run_sas_flow(request))
        .await
        .unwrap_or_else(|_| Err(anyhow::anyhow!("timed out waiting for the other device")));
    sync_task.abort();

    // If the other device confirmed last, our `m.key.verification.done` is still
    // queued; it only cross-signs us once it receives it. Send it before exiting.
    if matches!(outcome, Ok(true)) {
        crate::sdk::sync_encryption_state(client).await?;
    }
    outcome
}

async fn run_sas_flow(
    request: matrix_sdk::encryption::verification::VerificationRequest,
) -> Result<bool> {
    use futures_util::StreamExt;
    use matrix_sdk::encryption::verification::{SasState, VerificationRequestState};

    // 1. Wait for the other device to accept, then start SAS (or accept theirs).
    let mut request_changes = request.changes();
    let sas = loop {
        if request.is_ready() {
            if let Some(sas) = request.start_sas().await? {
                break sas;
            }
        }
        match request_changes.next().await {
            Some(VerificationRequestState::Transitioned { verification }) => {
                let sas = verification
                    .sas()
                    .context("other device started an unsupported verification method")?;
                sas.accept().await?;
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
    let mut prompted = false;
    loop {
        if !prompted {
            if let Some(emojis) = sas.emoji() {
                prompted = true;
                let line = emojis
                    .iter()
                    .map(|e| format!("{} {}", e.symbol, e.description))
                    .collect::<Vec<_>>()
                    .join("  ");
                eprintln!("\n🔐 Compare these emojis on both devices:\n   {}\n", line);
                let answer = prompt("Do they match? [y/N]: ")?;
                if matches!(answer.trim(), "y" | "Y") {
                    sas.confirm().await.context("failed to confirm SAS")?;
                    eprintln!("Waiting for the other device to confirm...");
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

/// Verify device using a recovery key (non-interactive for testing).
/// This unlocks secret storage and imports cross-signing keys.
pub async fn verify_with_recovery_key(client: &Client, recovery_key: &str) -> Result<()> {
    eprintln!("Unlocking secret storage with recovery key...");

    // Opens secret storage, imports the cross-signing and backup keys and signs
    // this device. Never `recover_and_fix_backup` / `recover_and_reset` (golden rule 2).
    client
        .encryption()
        .recovery()
        .recover(recovery_key)
        .await
        .context("Failed to unlock secret storage. Please check your recovery key.")?;

    eprintln!("✓ Device verified using recovery key");

    // A sync sends the SDK's queued requests: this device's keys, if no sync
    // ran since login, and its new cross-signature. Without them the server,
    // and so `my status` and other devices, see this device as unverified.
    crate::sdk::sync_encryption_state(client).await?;

    Ok(())
}

/// Serializes tests that set or clear `MY_DATA_DIR`; they share one process.
#[cfg(test)]
pub(crate) static DATA_DIR_ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub fn resolve_data_root() -> Result<PathBuf> {
    if let Some(dir) = env::var_os("MY_DATA_DIR") {
        return Ok(PathBuf::from(dir));
    }
    Ok(PathBuf::from(".my"))
}

pub fn account_id_to_dirname(user_id: &str) -> String {
    user_id.replace(':', "_")
}

pub fn prompt(msg: &str) -> Result<String> {
    print!("{}", msg);
    io::stdout().flush().ok();
    let mut input = String::new();
    io::stdin().read_line(&mut input)?;
    Ok(input)
}

fn generate_passphrase() -> String {
    rand::rng()
        .sample_iter(&Alphanumeric)
        .take(64)
        .map(char::from)
        .collect()
}

fn candidate_from_input(server_trim: &str) -> String {
    if server_trim.starts_with('@') && server_trim.contains(':') {
        server_trim
            .split_once(':')
            .map(|(_, server)| server.to_owned())
            .unwrap_or_else(|| server_trim.to_owned())
    } else {
        server_trim.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn empty_server_needs_a_full_user_id() {
        let root = tempfile::tempdir().unwrap();
        let err = login_with_credentials("", "alice", "pw", root.path())
            .await
            .err()
            .unwrap();
        assert!(err.to_string().contains("Server is required"));
        assert!(!root.path().join("@alice_").exists());
    }

    #[tokio::test]
    async fn failed_login_leaves_no_account_dir() {
        let root = tempfile::tempdir().unwrap();
        // Port 1 on localhost refuses the connection: offline, and fails fast.
        let result = login_with_credentials(
            "http://127.0.0.1:1",
            "@alice:example.org",
            "pw",
            root.path(),
        )
        .await;
        assert!(result.is_err());
        assert!(!root.path().join("@alice_example.org").exists());
    }
}
