//! The signed-in session, kept in the macOS Keychain (never SQLite or JS).

use halo_cloud::auth::Session;

use crate::error::{Error, Result};

const SERVICE: &str = "com.seraphlabz.halo";
const ACCOUNT: &str = "supabase-session";

fn entry() -> Result<keyring::Entry> {
    keyring::Entry::new(SERVICE, ACCOUNT)
        .map_err(|_| Error::Invalid("Halo couldn't open the Keychain"))
}

/// The saved session, if there is one and it reads back cleanly.
pub fn load() -> Option<Session> {
    let json = entry().ok()?.get_password().ok()?;
    serde_json::from_str(&json).ok()
}

pub fn save(session: &Session) -> Result<()> {
    let json = serde_json::to_string(session)?;
    entry()?
        .set_password(&json)
        .map_err(|_| Error::Invalid("Halo couldn't save your sign-in to the Keychain"))
}

/// Forgets the session. Nothing saved is fine.
pub fn clear() -> Result<()> {
    match entry()?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(_) => Err(Error::Invalid(
            "Halo couldn't remove your sign-in from the Keychain",
        )),
    }
}
