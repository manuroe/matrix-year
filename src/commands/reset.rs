/// Reset crawl metadata and SDK data
///
/// This clears the crawl metadata database and SDK caches while preserving credentials
/// and this device's encryption keys.
use anyhow::{Context, Result};
use std::fs;

use crate::account_selector::AccountSelector;

/// SDK stores that only cache server data. `matrix-sdk-crypto.sqlite3` is kept:
/// it holds this device's keys, and the device stays logged in with the same ID.
const SDK_CACHE_STORES: &[&str] = &[
    "matrix-sdk-state.sqlite3",
    "matrix-sdk-event-cache.sqlite3",
    "matrix-sdk-media.sqlite3",
];

/// Run the reset command
pub async fn run(user_id: Option<String>) -> Result<()> {
    // Select accounts (with multi-select enabled)
    let mut selector = AccountSelector::new()?;
    let accounts = selector.select_accounts(user_id, true)?;

    let names: Vec<&str> = accounts.iter().map(|(id, _)| id.as_str()).collect();
    let confirmed = inquire::Confirm::new(&format!(
        "Delete crawled data for {}? The next crawl refetches it.",
        names.join(", ")
    ))
    .with_default(false)
    .prompt()?;
    if !confirmed {
        eprintln!("Reset cancelled.");
        return Ok(());
    }

    for (account_id, account_dir) in &accounts {
        clear_crawled_data(account_dir)?;
        eprintln!("✓ Reset {}", account_id);
    }

    Ok(())
}

/// Deletes the crawl database and the SDK cache stores of one account.
fn clear_crawled_data(account_dir: &std::path::Path) -> Result<()> {
    let db_path = account_dir.join("db.sqlite");
    let sdk_dir = account_dir.join("sdk");
    let cache_files = SDK_CACHE_STORES.iter().flat_map(|store| {
        ["", "-wal", "-shm"].map(|suffix| sdk_dir.join(format!("{store}{suffix}")))
    });
    for path in std::iter::once(db_path).chain(cache_files) {
        if path.exists() {
            fs::remove_file(&path)
                .with_context(|| format!("Failed to remove {}", path.display()))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_credentials_and_crypto_store() {
        let dir = tempfile::tempdir().unwrap();
        let sdk = dir.path().join("sdk");
        fs::create_dir_all(&sdk).unwrap();
        fs::create_dir_all(dir.path().join("meta")).unwrap();
        for f in [
            "db.sqlite",
            "meta/credentials.json",
            "sdk/matrix-sdk-crypto.sqlite3",
            "sdk/matrix-sdk-crypto.sqlite3-wal",
            "sdk/matrix-sdk-state.sqlite3",
            "sdk/matrix-sdk-event-cache.sqlite3-wal",
            "sdk/matrix-sdk-media.sqlite3",
        ] {
            fs::write(dir.path().join(f), "").unwrap();
        }

        clear_crawled_data(dir.path()).unwrap();

        let exists = |f: &str| dir.path().join(f).exists();
        assert!(exists("meta/credentials.json"));
        assert!(exists("sdk/matrix-sdk-crypto.sqlite3"));
        assert!(exists("sdk/matrix-sdk-crypto.sqlite3-wal"));
        assert!(!exists("db.sqlite"));
        assert!(!exists("sdk/matrix-sdk-state.sqlite3"));
        assert!(!exists("sdk/matrix-sdk-event-cache.sqlite3-wal"));
        assert!(!exists("sdk/matrix-sdk-media.sqlite3"));
    }
}
