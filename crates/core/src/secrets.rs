/************************************************************************************************
 * @file   secrets.rs
 *
 * @brief  API tokens in the OS credential store (Windows Credential Manager)
 *
 * @date   2026-12-19
 * @author Aryan Kashem
 ************************************************************************************************/
//! API tokens in the OS credential store (Windows Credential Manager)

use anyhow::{anyhow, Result};

/// Wise personal API token
pub const WISE_TOKEN: &str = "WISE_API_TOKEN";
/// Plaid client id
pub const PLAID_CLIENT_ID: &str = "PLAID_CLIENT_ID";
/// Plaid secret
pub const PLAID_SECRET: &str = "PLAID_SECRET";

/// Names a user can set by hand
pub const USER_SECRETS: &[&str] = &[WISE_TOKEN, PLAID_CLIENT_ID, PLAID_SECRET];

/// Written to the DB in place of a value that lives in the credential store
pub const MARKER: &str = "keyring";

/// Look a secret up, environment (and .env) first, then the credential store
///
/// # Errors
/// Returns an error if the credential store fails for a reason other than a missing entry
pub fn get(name: &str) -> Result<Option<String>> {
    if let Ok(v) = std::env::var(name) {
        if !v.trim().is_empty() {
            return Ok(Some(v));
        }
    }
    store::get(name)
}

/// Look a secret up, missing is an error that says how to set it
///
/// # Errors
/// Returns an error if it is not set anywhere
pub fn require(name: &str) -> Result<String> {
    get(name)?.ok_or_else(|| {
        anyhow!("{name} is not set, add it on the Setup page or with `fin secrets set {name}`")
    })
}

/// Save a secret to the credential store
///
/// # Errors
/// Returns an error for an empty value or if the store refuses it
pub fn set(name: &str, value: &str) -> Result<()> {
    if value.trim().is_empty() {
        return Err(anyhow!("{name} cannot be empty"));
    }
    store::set(name, value.trim())
}

/// Remove a secret from the credential store, missing is fine
///
/// # Errors
/// Returns an error if the store fails
pub fn remove(name: &str) -> Result<()> {
    store::remove(name)
}

#[cfg(not(test))]
mod store {
    use anyhow::{anyhow, Result};
    use keyring::{Entry, Error};

    /// Service name entries show up under
    const SERVICE: &str = "fin";

    fn entry(name: &str) -> Result<Entry> {
        Entry::new(SERVICE, name).map_err(|e| anyhow!("credential store unavailable, {e}"))
    }

    pub fn get(name: &str) -> Result<Option<String>> {
        match entry(name)?.get_password() {
            Ok(v) => Ok(Some(v)),
            Err(Error::NoEntry) => Ok(None),
            Err(e) => Err(anyhow!("reading {name} from the credential store, {e}")),
        }
    }

    pub fn set(name: &str, value: &str) -> Result<()> {
        entry(name)?
            .set_password(value)
            .map_err(|e| anyhow!("saving {name} to the credential store, {e}"))
    }

    pub fn remove(name: &str) -> Result<()> {
        match entry(name)?.delete_credential() {
            Ok(()) | Err(Error::NoEntry) => Ok(()),
            Err(e) => Err(anyhow!("removing {name} from the credential store, {e}")),
        }
    }
}

/// In-memory store so unit tests never touch the real one
#[cfg(test)]
mod store {
    use anyhow::Result;
    use std::collections::HashMap;
    use std::sync::{LazyLock, Mutex};

    static STORE: LazyLock<Mutex<HashMap<String, String>>> = LazyLock::new(Mutex::default);

    pub fn get(name: &str) -> Result<Option<String>> {
        Ok(STORE.lock().unwrap().get(name).cloned())
    }

    pub fn set(name: &str, value: &str) -> Result<()> {
        STORE.lock().unwrap().insert(name.into(), value.into());
        Ok(())
    }

    pub fn remove(name: &str) -> Result<()> {
        STORE.lock().unwrap().remove(name);
        Ok(())
    }
}
