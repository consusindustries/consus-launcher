use keyring::Entry;

const SERVICE: &str = crate::build_kind::APP_ID;
const DEFAULT_ACCOUNT: &str = "default";

fn entry() -> Result<Entry, String> {
    Entry::new(SERVICE, DEFAULT_ACCOUNT).map_err(|e| e.to_string())
}

pub fn get_key() -> Option<String> {
    read_key().ok().flatten()
}

/// The key, or None when there is none; an error when the keychain would not
/// say (locked, or it refused this program), which is not the same thing.
pub fn read_key() -> Result<Option<String>, String> {
    match entry()?.get_password() {
        Ok(k) => Ok(Some(k).filter(|k| !k.is_empty())),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(format!("The keychain could not be read, so this stopped before changing anything: {e}")),
    }
}

#[tauri::command]
pub fn keychain_get_key() -> Option<String> {
    get_key()
}

pub fn set_key(key: &str) -> Result<(), String> {
    entry()?.set_password(key).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn keychain_set_key(key: String) -> Result<(), String> {
    set_key(&key)
}

pub fn delete_key() -> Result<(), String> {
    match entry()?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}

#[tauri::command]
pub fn keychain_delete_key() -> Result<(), String> {
    delete_key()
}

/// Credential-helper modes: print the key for a tool that asked for it, as
/// JSON with headers (Claude Desktop) or bare (Claude Code's apiKeyHelper).
/// Returns the process exit code.
pub fn print_helper(json: bool) -> i32 {
    match get_key() {
        Some(k) => {
            if json {
                println!("{}", serde_json::json!({ "token": k, "headers": { "x-api-key": k } }));
            } else {
                println!("{k}");
            }
            0
        }
        None => {
            eprintln!("No Consus key in the keychain");
            1
        }
    }
}
