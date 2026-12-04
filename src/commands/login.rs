use anyhow::{Context, Result};
use matrix_sdk::{AuthSession, Client};
use rand::{distr::Alphanumeric, RngExt};
use rpassword::prompt_password;
use std::env;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use url::Url;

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
    let server = prompt("Server (e.g., matrix.org or https://matrix.example.org): ")?;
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
    // Extract actual user ID if it's a full ID, otherwise we'll get it after login
    let account_id_hint = if user_input.starts_with('@') && user_input.contains(':') {
        user_input.to_string()
    } else {
        // We'll determine the full user ID after login
        format!("@{}:{}", user_input, server)
    };

    let account_dir = accounts_root.join(account_id_to_dirname(&account_id_hint));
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

    // Determine homeserver URL from server input
    let hs_candidate = candidate_from_input(server);
    let homeserver_url = homeserver_url_from_candidate(&hs_candidate)?;

    // Always generate a new db_passphrase and overwrite secrets on login
    let passphrase = generate_passphrase();

    // Build client using the previously determined homeserver URL
    let homeserver_url_parsed = Url::parse(&homeserver_url)?;
    let client = Client::builder()
        .homeserver_url(homeserver_url_parsed)
        .sqlite_store(sdk_store_dir.clone(), Some(&passphrase))
        .build()
        .await?;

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
            fs::rename(&account_dir, &correct_account_dir).with_context(|| {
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
                        // Emoji verification: pick a verified device to verify against
                        let devices = client
                            .encryption()
                            .get_user_devices(&user_id)
                            .await
                            .context("failed to list user devices")?;

                        let trusted: Vec<_> = devices
                            .devices()
                            .filter(|d| {
                                own_device
                                    .as_ref()
                                    .map(|od| d.device_id() != od.device_id())
                                    .unwrap_or(true)
                                    && d.is_verified()
                            })
                            .collect();

                        if trusted.is_empty() {
                            eprintln!("No other verified device found. Please choose recovery key method or verify from another device.");
                            continue;
                        }

                        eprintln!("\nSelect a trusted device to verify with:");
                        let device_options: Vec<_> = trusted
                            .iter()
                            .map(|d| {
                                let name = d.display_name().unwrap_or("(unknown)");
                                format!("{} ({})", name, d.device_id())
                            })
                            .collect();

                        let device_choice = inquire::Select::new("Device:", device_options.clone())
                            .prompt()?;

                        let index = device_options
                            .iter()
                            .position(|s| s == &device_choice)
                            .context("Device not found")?;

                        let peer = &trusted[index];

                        let req = peer
                            .request_verification()
                            .await
                            .context("failed to request verification")?;

                        let sas = req
                            .start_sas()
                            .await
                            .context("failed to start SAS verification")?;

                        if let Some(emojis) = sas.as_ref().and_then(|s| s.emoji()) {
                            eprintln!("\n🔐 Compare these emojis on both devices:");
                            let line = emojis
                                .iter()
                                .map(|e| e.symbol.to_string())
                                .collect::<Vec<_>>()
                                .join(" ");
                            eprintln!("   {}\n", line);
                        } else {
                            eprintln!(
                                "\nSAS is initializing; confirm the verification on the other device."
                            );
                        }

                        let confirm = prompt("Do they match? [y/N]: ")?;
                        if matches!(confirm.trim(), "y" | "Y") {
                            if let Some(s) = &sas {
                                s.confirm().await.context("failed to confirm SAS")?;
                            }
                            eprintln!("✓ Device verified via SAS.");
                            break;
                        } else {
                            if let Some(s) = &sas {
                                s.cancel().await.ok();
                            }
                            eprintln!("SAS verification cancelled.");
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

/// Verify device using a recovery key (non-interactive for testing).
/// This unlocks secret storage and imports cross-signing keys.
pub async fn verify_with_recovery_key(client: &Client, recovery_key: &str) -> Result<()> {
    eprintln!("Unlocking secret storage with recovery key...");

    // Open secret storage using the recovery key
    let secret_store = client
        .encryption()
        .secret_storage()
        .open_secret_store(recovery_key)
        .await
        .context("Failed to unlock secret storage. Please check your recovery key.")?;

    // Import cross-signing keys from secret storage
    secret_store
        .import_secrets()
        .await
        .context("Failed to import cross-signing keys from secret storage")?;

    eprintln!("✓ Device verified using recovery key");

    // Run a minimal sync to update verification_state
    eprintln!("Syncing encryption state...");
    crate::sdk::sync_encryption_state(client).await?;
    eprintln!("✓ Encryption state synced");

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

fn homeserver_url_from_candidate(candidate: &str) -> Result<String> {
    if Url::parse(candidate).is_ok() {
        Ok(candidate.to_owned())
    } else {
        let url = Url::parse(&format!("https://{}", candidate))?;
        Ok(url.to_string())
    }
}
