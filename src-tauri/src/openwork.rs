// OpenWork: the desktop app, in a profile of its own at
// ~/.openwork-consus-gateway, so the user's own OpenWork and OpenCode
// (~/.config/opencode, its stored provider keys) are never read or touched.
// macOS only, and off unless the org names it (settings.rs DEFAULT_OFF),
// because of the key file below.
//
// Docs checked: OpenWork's packages/docs/start-here/connect-your-stack/
//   add-a-custom-llm.mdx and apps/desktop/electron/blank-slate-profile.mjs
//   (the profile variables), at different-ai/openwork fb7ca01 (2026-11-13).
//   The proof of concept (local/openwork-tool, 2116e10) ran OpenWork 0.18.67
//   against api.consus.io: Claude Opus 5.5 and GPT-5.4 at ITAR each answered
//   and made a tool call. This port, onto OpenCode's shared writer, has not
//   been run against OpenWork.
//
// OpenWork is built on OpenCode, which reads opencode.json from
// OPENCODE_CONFIG_DIR. That file is written by opencode.rs, the one source
// of the consus provider and its model rows, so OpenWork offers what
// OpenCode does. x-api-key there is "{env:CONSUS_API_KEY}", filled from the
// environment of the process the launcher starts, so the launcher never
// writes the key.
//
// The key file: OpenWork resolves that header and writes the key into the
// config it generates for its second engine (engine_state_path, mode 0600,
// seen with 0.18.67 on 2026-11-13). OpenWork's custom-LLM page (2026-12-11)
// offers only the same {env:VAR} reference, or Settings > Environment, whose
// secrets it says "stay on this device" (OPENWORK_ENV_STORE, a file too); it
// does not say whether the generated config keeps the reference, so no
// config-only fix can be confirmed without running OpenWork. Removal deletes
// that file; OpenWork writes it again at its next start.
//
// enabled_providers does not cover OpenWork's own free models: the app
// offers them whenever its control plane is OpenWork's hosted one
// (desktop-free-eligibility.mjs). So the launcher also writes OpenWork's
// desktop-bootstrap.json with a control plane that does not exist, which
// removes them and makes signing in to OpenWork Cloud fail.

use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};

use crate::claude_code::read_object;
use crate::models::Target;
use crate::opencode;
use crate::pi::write_object;

pub const PROFILE_DIR: &str = ".openwork-consus-gateway";
pub const KEY_ENV: &str = "CONSUS_API_KEY";
/// A control plane that never resolves (RFC 2606), so OpenWork is not on
/// its hosted one: no free OpenWork models, no OpenWork Cloud sign-in.
const NO_CONTROL_PLANE: &str = "https://openwork.invalid";

pub fn profile_dir(home: &Path) -> PathBuf {
    home.join(PROFILE_DIR)
}

fn config_dir(home: &Path) -> PathBuf {
    profile_dir(home).join("opencode/config")
}

fn config_path(home: &Path) -> PathBuf {
    config_dir(home).join("opencode.json")
}

/// The config OpenWork generates for its second OpenCode engine, with the
/// key in it.
fn engine_state_path(home: &Path) -> PathBuf {
    profile_dir(home).join("openwork/config/opencode-v2/state/config/opencode.json")
}

fn bootstrap_path(home: &Path) -> PathBuf {
    profile_dir(home).join("openwork/config/desktop-bootstrap.json")
}

/// The variables that give OpenWork and its OpenCode engine a profile of
/// their own: OpenWork's blank-slate list without HOME, so the person's
/// files stay where they are, and without OPENCODE_DB: OpenWork runs two
/// OpenCode engines, and one database file for both stops the app starting
/// (0.18.67); each keeps its own under XDG_DATA_HOME.
pub fn profile_env(home: &Path) -> Vec<(&'static str, PathBuf)> {
    let root = profile_dir(home);
    let ow = root.join("openwork/config");
    vec![
        ("XDG_CONFIG_HOME", root.join("xdg/config")),
        ("XDG_DATA_HOME", root.join("xdg/data")),
        ("XDG_CACHE_HOME", root.join("xdg/cache")),
        ("XDG_STATE_HOME", root.join("xdg/state")),
        ("OPENWORK_ELECTRON_USERDATA", root.join("electron/user-data")),
        ("OPENWORK_DESKTOP_BOOTSTRAP_PATH", bootstrap_path(home)),
        ("OPENWORK_SERVER_CONFIG", ow.join("server.json")),
        ("OPENWORK_ENV_STORE", ow.join("env.json")),
        ("OPENWORK_TOKEN_STORE", ow.join("tokens.json")),
        ("OPENWORK_RUNTIME_DB", ow.join("runtime.sqlite")),
        ("OPENWORK_DATA_DIR", root.join("openwork/data")),
        ("OPENCODE_CONFIG_DIR", config_dir(home)),
    ]
}

/// Whether the launcher must keep this inherited variable away from
/// OpenWork: another profile or engine, or another provider's key.
pub fn scrubbed(name: &str) -> bool {
    ["OPENWORK_", "OPENCODE_", "XDG_"].iter().any(|p| name.starts_with(p)) || name.ends_with("_API_KEY")
}

/// Why OpenWork cannot be set up with this key, if it cannot: OpenCode's
/// rule, in OpenWork's name.
pub fn no_models(models_json: &Value, t: &Target) -> Option<String> {
    opencode::no_models(models_json, t).map(|m| m.replace("OpenCode", "OpenWork"))
}

pub fn write_config(home: &Path, models_json: &Value, t: &Target) -> Result<(), String> {
    if let Some(m) = no_models(models_json, t) {
        return Err(m);
    }
    for (_, dir) in profile_env(home) {
        // Files get their folder; folders get themselves.
        let made = if dir.extension().is_some() { dir.parent().map(Path::to_path_buf).unwrap_or(dir) } else { dir };
        fs::create_dir_all(&made).map_err(|e| format!("{}: {e}", made.display()))?;
    }
    opencode::write_file(&config_path(home), models_json, t).map_err(|e| e.replace("OpenCode", "OpenWork"))?;

    // OpenWork rewrites this file itself; only baseUrl is the launcher's.
    let bpath = bootstrap_path(home);
    let mut boot = read_object(&bpath)?;
    boot.insert("baseUrl".into(), json!(NO_CONTROL_PLANE));
    boot.remove("apiBaseUrl");
    write_object(&bpath, boot)
}

/// Removes the key OpenWork wrote, the launcher's bootstrap, and its keys in
/// opencode.json; leaves the rest, including the profile and its sessions.
pub fn remove_config(home: &Path) -> Result<(), String> {
    // The key OpenWork wrote goes first, whatever else is there.
    match fs::remove_file(engine_state_path(home)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(format!("{}: {e}", engine_state_path(home).display())),
        _ => {}
    }
    let bpath = bootstrap_path(home);
    if read_object(&bpath).is_ok_and(|b| b.get("baseUrl") == Some(&json!(NO_CONTROL_PLANE))) {
        let _ = fs::remove_file(&bpath);
    }
    opencode::remove_file(&config_path(home))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MODELS: &str = r#"[
        { "id": "consus/claude-opus-5:itar" },
        { "id": "consus/claude-opus-5-5:itar" },
        { "id": "consus/gpt-5.4:itar" },
        { "id": "consus/gemini-3-flash:il4" }
    ]"#;

    fn home(name: &str) -> PathBuf {
        let h = std::env::temp_dir().join(format!("consus-launcher-openwork-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&h);
        h
    }

    fn read(p: &Path) -> Value {
        serde_json::from_str(&fs::read_to_string(p).unwrap()).unwrap()
    }

    #[test]
    fn writes_the_bootstrap_and_the_opencode_provider() {
        let home = home("write");
        write_config(&home, &serde_json::from_str(MODELS).unwrap(), &Target::default()).unwrap();
        let text = fs::read_to_string(config_path(&home)).unwrap();
        let doc = read(&config_path(&home));
        let p = &doc["provider"]["consus"];
        assert_eq!(p["options"]["baseURL"], "https://api.consus.io/v1");
        assert_eq!(p["options"]["headers"]["x-api-key"], "{env:CONSUS_API_KEY}");
        assert!(!text.contains("sk-"), "no key in the launcher's file: {text}");
        let mut ids: Vec<&String> = p["models"].as_object().unwrap().keys().collect();
        ids.sort();
        assert_eq!(ids, ["claude-opus-5-5:itar", "claude-opus-5:itar", "gpt-5.4:itar"], "only this level's models");
        assert_eq!(doc["enabled_providers"], json!(["consus"]));
        assert_eq!(doc["model"], "consus/claude-opus-5-5:itar");
        assert_eq!(read(&bootstrap_path(&home)), json!({ "baseUrl": "https://openwork.invalid" }));
        assert!(profile_dir(&home).join("xdg/data").is_dir() && profile_dir(&home).join("openwork/config").is_dir());
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn removal_deletes_the_key_openwork_wrote_and_keeps_the_rest() {
        let home = home("remove");
        fs::create_dir_all(config_dir(&home)).unwrap();
        fs::write(config_path(&home), r#"{ "theme": "system", "provider": { "local": { "name": "Mine" } } }"#).unwrap();
        fs::create_dir_all(bootstrap_path(&home).parent().unwrap()).unwrap();
        fs::write(bootstrap_path(&home), r#"{ "baseUrl": "https://mine.example", "apiBaseUrl": "x" }"#).unwrap();
        write_config(&home, &serde_json::from_str(MODELS).unwrap(), &Target::default()).unwrap();
        // What OpenWork leaves behind once it has run: the key, in a file.
        fs::create_dir_all(engine_state_path(&home).parent().unwrap()).unwrap();
        fs::write(engine_state_path(&home), r#"{ "provider": { "consus": { "options": { "headers": { "x-api-key": "sk-live" } } } } }"#).unwrap();
        remove_config(&home).unwrap();
        assert!(!engine_state_path(&home).exists(), "sign out removes the copy of the key OpenWork made");
        assert!(!bootstrap_path(&home).exists());
        let doc = read(&config_path(&home));
        assert_eq!(doc["theme"], "system");
        assert_eq!(doc["provider"]["local"]["name"], "Mine");
        assert!(doc["provider"].get("consus").is_none() && doc.get("model").is_none() && doc.get("enabled_providers").is_none());
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn an_unreadable_file_changes_nothing() {
        let home = home("unreadable");
        fs::create_dir_all(config_dir(&home)).unwrap();
        let bad: &[u8] = b"{ \"theme\": \"dark\xff\" }";
        fs::write(config_path(&home), bad).unwrap();
        assert!(write_config(&home, &serde_json::from_str(MODELS).unwrap(), &Target::default()).is_err());
        assert!(!bootstrap_path(&home).exists(), "no bootstrap without the provider");
        assert!(remove_config(&home).is_err());
        assert_eq!(fs::read(config_path(&home)).unwrap(), bad);
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn a_key_with_no_models_sets_nothing_up() {
        let home = home("none");
        let t = Target { level: "fedramp-high".into(), ..Target::default() };
        let models: Value = serde_json::from_str(MODELS).unwrap();
        assert_eq!(write_config(&home, &models, &t).unwrap_err(), "No FedRAMP High models for OpenWork are available to this key.");
        assert!(!profile_dir(&home).exists());
    }

    #[test]
    fn the_profile_is_its_own_and_other_keys_are_scrubbed() {
        let env = profile_env(Path::new("/Users/x"));
        assert!(env.iter().all(|(_, p)| p.starts_with("/Users/x/.openwork-consus-gateway")));
        let names: Vec<&str> = env.iter().map(|(k, _)| *k).collect();
        assert!(names.contains(&"OPENCODE_CONFIG_DIR") && !names.contains(&"HOME"));
        assert!(!names.contains(&"OPENCODE_DB"), "one database for both engines stops OpenWork starting");
        assert!(scrubbed("OPENCODE_CONFIG") && scrubbed("OPENWORK_SERVER_URL") && scrubbed("XDG_CONFIG_HOME"));
        assert!(scrubbed("ANTHROPIC_API_KEY") && scrubbed("CONSUS_API_KEY"));
        assert!(!scrubbed("PATH") && !scrubbed("HOME"));
    }
}
