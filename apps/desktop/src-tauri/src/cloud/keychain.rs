//! Sign-in tokens, kept in the macOS Keychain (never SQLite or JS). One item
//! per account name, holding JSON.

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::error::{Error, Result};

const SERVICE: &str = "com.seraphlabz.halo";
/// The Supabase session.
pub const SUPABASE: &str = "supabase-session";
/// The Google Calendar connection.
pub const GOOGLE: &str = "google-calendar";

fn entry(account: &str) -> Result<keyring::Entry> {
    keyring::Entry::new(SERVICE, account)
        .map_err(|_| Error::Invalid("Halo couldn't open the Keychain"))
}

/// What's saved under `account`, if it reads back cleanly.
pub fn load<T: DeserializeOwned>(account: &str) -> Option<T> {
    let json = entry(account).ok()?.get_password().ok()?;
    serde_json::from_str(&json).ok()
}

pub fn save<T: Serialize>(account: &str, value: &T) -> Result<()> {
    let json = serde_json::to_string(value)?;
    entry(account)?
        .set_password(&json)
        .map_err(|_| Error::Invalid("Halo couldn't save your sign-in to the Keychain"))
}

/// Forgets what's under `account`. Nothing saved is fine.
pub fn clear(account: &str) -> Result<()> {
    match entry(account)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(_) => Err(Error::Invalid(
            "Halo couldn't remove your sign-in from the Keychain",
        )),
    }
}
