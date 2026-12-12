// OpenWork: the desktop app (OpenWork.app, bundle com.differentai.openwork),
// in a profile of its own at ~/.openwork-consus-gateway, so the person's own
// OpenWork and OpenCode (~/.config/opencode, their stored provider keys) are
// never read or touched. macOS only, and off unless the org names it
// (settings.rs DEFAULT_OFF).
//
// Checked: different-ai/openwork at tag v0.18.79 (2026-12-10), source only,
// 2026-12-11. The earlier proof of concept (local/openwork-tool, 2116e10)
// ran 0.18.67 against api.consus.io (Claude Opus 5.5 and GPT-5.4 at ITAR
// each answered and made a tool call). This port has not been run.
//
// The profile: OpenWork's own list of the variables that make a blank
// profile (apps/desktop/electron/blank-slate-profile.mjs:7-25), with the same
// layout, less HOME/USERPROFILE/APPDATA/LOCALAPPDATA, so the person's files
// and their other programs stay where they are. OPENCODE_CONFIG_DIR is where
// OpenWork reads opencode.json (packages/paths/index.mjs:205-224),
// OPENCODE_DB and XDG_DATA_HOME keep its history and provider logins in the
// profile (apps/server/src/opencode-history.ts:7-13, opencode-v2-local-auth.ts
// :25), not in the shared ~/.local/share/opencode/opencode.db that V2
// migrates and V1 then refuses.
//
// The engine: OpenWork runs OpenCode 2.x itself as `opencode2 serve
// --hostname 127.0.0.1 --port 0`, a child of its own server, never the shared
// `serve --service`, with its own config folder, database and password, and
// an environment built from a fixed list of names
// (apps/server/src/managed-opencode-v2.ts:379-389, 543-555). So no background
// service is shared with the person's OpenCode; it ends with OpenWork, which
// sign out and turning the tool off quit.
//
// The key, the one true special case: OpenWork reads opencode.json, expands
// "{env:CONSUS_API_KEY}" (and any {file:}) itself
// (apps/server/src/provider-config-templates.ts:72-110), and writes the
// result, the key, into the config it generates for that engine
// (managed-opencode-v2.ts:282-293, 636-663, mode 0600; seen at
// openwork/config/opencode-v2/state/config/opencode.json with 0.18.67). It
// cannot be kept as a reference: the engine's environment is that fixed list
// (no CONSUS_API_KEY to resolve it from), and a {file:} reference is read the
// same way. So the key is on disk while OpenWork is set up. Sign out and
// turning the tool off quit OpenWork, then delete every such file under the
// profile; OpenWork writes it again at its next start.
//
// What the launcher's opencode.json does not reach: OpenWork copies only its
// `provider` entries into the engine's config; permissions there come from
// an OpenWork Cloud or Enterprise policy alone (engine-v2-preview.ts:
// 1250-1253, managed-opencode-v2.ts:341-366). So `permission` (web fetch) and
// `enabled_providers` are written, as for OpenCode, but OpenWork's engine
// does not apply them: web fetch is not restricted. Web search is not
// offered: the engine's environment carries none of OpenCode's web-search
// switches and the Consus provider is not OpenCode's own. The OPENCODE_*
// switches the CLI tile sets do not reach the engine either.
//
// OpenWork's own free models: offered whenever its control plane is
// OpenWork's hosted one (apps/desktop/electron/desktop-free-eligibility.mjs:
// 14-31). The launcher writes OpenWork's desktop-bootstrap.json with a
// control plane that does not exist, which removes them and makes signing in
// to OpenWork Cloud fail.
//
// Windows: OpenWork ships a per-user Windows installer, and the same
// variables apply there (paths/index.mjs reads XDG_* before LOCALAPPDATA),
// so a Windows tile looks feasible from source; it is not built here.

use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};

use crate::claude_code::read_object;
use crate::models::Target;
use crate::opencode;
use crate::pi::write_object;

pub const PROFILE_DIR: &str = ".openwork-consus-gateway";
pub const NAME: &str = "OpenWork";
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

fn openwork_config(home: &Path) -> PathBuf {
    profile_dir(home).join("openwork/config")
}

fn bootstrap_path(home: &Path) -> PathBuf {
    openwork_config(home).join("desktop-bootstrap.json")
}

/// The variables that give OpenWork and its engines a profile of their own,
/// in blank-slate-profile.mjs's layout.
pub fn profile_env(home: &Path) -> Vec<(&'static str, PathBuf)> {
    let root = profile_dir(home);
    let ow = openwork_config(home);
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
        ("OPENCODE_DB", root.join("opencode/data/opencode.db")),
    ]
}

/// Why OpenWork cannot be set up with this key, if it cannot: OpenCode's
/// rule, in OpenWork's name.
pub fn no_models(models_json: &Value, t: &Target) -> Option<String> {
    opencode::no_models_for(models_json, t, NAME)
}

/// Makes the profile's folders, writes opencode.json with OpenCode's writer,
/// then the bootstrap. Nothing is written for a key with no models.
pub fn write_config(home: &Path, models_json: &Value, t: &Target) -> Result<(), String> {
    if let Some(m) = no_models(models_json, t) {
        return Err(m);
    }
    for (_, dir) in profile_env(home) {
        // Files get their folder; folders get themselves.
        let made = if dir.extension().is_some() { dir.parent().map(Path::to_path_buf).unwrap_or(dir) } else { dir };
        fs::create_dir_all(&made).map_err(|e| format!("{}: {e}", made.display()))?;
    }
    opencode::write_file(&config_path(home), models_json, t, NAME)?;

    // OpenWork rewrites this file itself; only baseUrl is the launcher's.
    let bpath = bootstrap_path(home);
    let mut boot = read_object(&bpath)?;
    boot.insert("baseUrl".into(), json!(NO_CONTROL_PLANE));
    boot.remove("apiBaseUrl");
    write_object(&bpath, boot)
}

/// The configs OpenWork generated for its OpenCode 2.x engine, which hold
/// the key: every opencode.json under an `opencode-v2` folder of the
/// profile's OpenWork data (the instance folder's name is OpenWork's).
fn engine_configs(home: &Path) -> Vec<PathBuf> {
    fn walk(dir: &Path, under_v2: bool, depth: usize, out: &mut Vec<PathBuf>) {
        let Ok(entries) = fs::read_dir(dir) else { return };
        for e in entries.flatten() {
            let path = e.path();
            let Ok(kind) = e.file_type() else { continue };
            if kind.is_dir() && depth < 8 {
                walk(&path, under_v2 || e.file_name() == "opencode-v2", depth + 1, out);
            } else if kind.is_file() && under_v2 && e.file_name() == "opencode.json" {
                out.push(path);
            }
        }
    }
    let mut out = Vec::new();
    walk(&profile_dir(home).join("openwork"), false, 0, &mut out);
    out
}

/// Deletes the key OpenWork wrote, the launcher's bootstrap, and its keys in
/// opencode.json; leaves the rest, including the profile and its sessions.
pub fn remove_config(home: &Path) -> Result<(), String> {
    for p in engine_configs(home) {
        match fs::remove_file(&p) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(format!("{}: {e}", p.display())),
            _ => {}
        }
    }
    let bpath = bootstrap_path(home);
    if read_object(&bpath).is_ok_and(|b| b.get("baseUrl") == Some(&json!(NO_CONTROL_PLANE))) {
        let _ = fs::remove_file(&bpath);
    }
    opencode::remove_file(&config_path(home))
}

/// Whether the launcher has set OpenWork up, or OpenWork still holds a copy
/// of the key (sign out quits it first, so it cannot write that again).
pub fn has_config(home: &Path) -> bool {
    opencode::has_provider(&config_path(home)) || !engine_configs(home).is_empty()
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
        assert!(profile_dir(&home).join("xdg/data").is_dir() && openwork_config(&home).is_dir());
        assert!(profile_dir(&home).join("opencode/data").is_dir(), "OPENCODE_DB's folder");
        assert!(has_config(&home));
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn removal_deletes_every_key_openwork_wrote_and_keeps_the_rest() {
        let home = home("remove");
        fs::create_dir_all(config_dir(&home)).unwrap();
        fs::write(config_path(&home), r#"{ "theme": "system", "provider": { "local": { "name": "Mine" } } }"#).unwrap();
        fs::create_dir_all(openwork_config(&home)).unwrap();
        fs::write(bootstrap_path(&home), r#"{ "baseUrl": "https://mine.example", "apiBaseUrl": "x" }"#).unwrap();
        write_config(&home, &serde_json::from_str(MODELS).unwrap(), &Target::default()).unwrap();
        // What OpenWork leaves behind once it has run: the key, in files, at
        // 0.18.67's path and under an instance folder.
        let seen = openwork_config(&home).join("opencode-v2/state/config/opencode.json");
        let instance = openwork_config(&home).join("opencode-v2/state/instances/abc/config/opencode.json");
        let other = openwork_config(&home).join("server.json");
        for f in [&seen, &instance, &other] {
            fs::create_dir_all(f.parent().unwrap()).unwrap();
            fs::write(f, r#"{ "providers": { "consus": { "headers": { "x-api-key": "sk-live" } } } }"#).unwrap();
        }
        remove_config(&home).unwrap();
        assert!(!seen.exists() && !instance.exists(), "sign out removes the copies of the key OpenWork made");
        assert!(other.exists(), "OpenWork's other files stay");
        assert!(!bootstrap_path(&home).exists());
        let doc = read(&config_path(&home));
        assert_eq!(doc["theme"], "system");
        assert_eq!(doc["provider"]["local"]["name"], "Mine");
        assert!(doc["provider"].get("consus").is_none() && doc.get("model").is_none() && doc.get("enabled_providers").is_none());
        assert!(!has_config(&home));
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
    fn the_profile_is_its_own() {
        let env = profile_env(Path::new("/Users/x"));
        assert!(env.iter().all(|(_, p)| p.starts_with("/Users/x/.openwork-consus-gateway")));
        let names: Vec<&str> = env.iter().map(|(k, _)| *k).collect();
        assert!(names.contains(&"OPENCODE_CONFIG_DIR") && names.contains(&"OPENCODE_DB") && names.contains(&"XDG_DATA_HOME"));
        assert!(!names.contains(&"HOME") && !names.contains(&"APPDATA"), "the person's files stay where they are");
    }
}
