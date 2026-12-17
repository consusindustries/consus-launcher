use keyring::Entry;

const SERVICE: &str = "io.consus.launcher";
const DEFAULT_ACCOUNT: &str = "default";

fn entry() -> Result<Entry, String> {
    Entry::new(SERVICE, DEFAULT_ACCOUNT).map_err(|e| e.to_string())
}

pub fn get_key() -> Option<String> {
    entry().ok()?.get_password().ok().filter(|k| !k.is_empty())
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

/// A Consus copy of Claude or ChatGPT (dual mode, tools/dual.rs) runs with
/// a home of its own in `CFFIXED_USER_HOME` (and, for ChatGPT, `HOME`), and
/// runs the helper with that environment. A keychain read made under it
/// finds no key (checked 2026-12-17), so the helper runs itself once more,
/// as the same program under the same name, with the person's own home and
/// without the variable, and passes its output and exit code through.
/// None when the variable is not set: every other caller, as before.
#[cfg(target_os = "macos")]
pub fn from_moved_home() -> Option<i32> {
    std::env::var_os("CFFIXED_USER_HOME")?;
    let exe = std::env::current_exe().ok()?;
    let arg0 = std::env::args_os().next()?;
    // The person's home from the user database: what HOME is outside the
    // copy. Read with HOME unset, which this process no longer needs.
    std::env::remove_var("HOME");
    let home = std::env::home_dir()?;
    Some(person_command(&exe, &arg0, &home).status().ok().and_then(|s| s.code()).unwrap_or(1))
}

/// The helper again, as the person's own programs run it.
#[cfg(target_os = "macos")]
fn person_command(exe: &std::path::Path, arg0: &std::ffi::OsStr, home: &std::path::Path) -> std::process::Command {
    use std::os::unix::process::CommandExt;
    let mut c = std::process::Command::new(exe);
    c.arg0(arg0).env_remove("CFFIXED_USER_HOME").env("HOME", home);
    c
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

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn under_a_copys_home_the_helper_runs_again_in_the_persons() {
        let c = person_command(std::path::Path::new("/Applications/Consus Launcher.app/Contents/MacOS/consus-launcher"), "claude-key-helper".as_ref(), std::path::Path::new("/Users/x"));
        let envs: Vec<(String, Option<String>)> =
            c.get_envs().map(|(k, v)| (k.to_string_lossy().into_owned(), v.map(|v| v.to_string_lossy().into_owned()))).collect();
        assert!(envs.contains(&("CFFIXED_USER_HOME".into(), None)), "the moved home goes: {envs:?}");
        assert!(envs.contains(&("HOME".into(), Some("/Users/x".into()))));
        assert_eq!(c.get_args().count(), 0, "the name alone says which helper it is");
    }
}
