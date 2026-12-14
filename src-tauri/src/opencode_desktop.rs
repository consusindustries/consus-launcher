// OpenCode Desktop: the GUI app (OpenCode.app, bundle ai.opencode.desktop),
// a tile of its own beside the OpenCode CLI's, as Claude Desktop is beside
// Claude Code. macOS only (see Windows below). Checked against
// anomalyco/opencode at tag v2.5.1 (the release that ships the desktop app),
// source only, 2026-12-11; not run. Paths below are at that tag.
//
// The engine. The app is Electron and makes no model call itself: it runs
// the OpenCode 2.5.1 CLI it bundles (Contents/Resources/opencode-cli, staged
// into its userData) as `opencode-cli serve --service`, the same per-user
// background service the CLI's TUI uses, through Service.ensure with the
// default registration file (packages/desktop/src/main/service/
// background-service.ts:75-104, 147-157), which is
// $XDG_STATE_HOME/opencode/service.json, else ~/.local/state/opencode/
// service.json (packages/client/src/service-probe.ts:43-45). The service is
// spawned detached with the app's whole environment
// (client/src/service-contender.ts:24-33) and by default outlives the app;
// the launcher turns "keep running" off in the profile's app settings, so it
// stops when the app quits (background-service.ts:48-58, keep-running.ts). The CLI tile's `"disabled": true` does not apply here:
// that is read only by the CLI's own TUI, and the app calls Service.ensure
// itself.
//
// Kept private, and stopped. Three settings, all in the environment of the
// app the launcher starts, which the engine inherits:
// - XDG_STATE_HOME = <profile>/state: the app looks for, and the engine
//   registers in, <profile>/state/opencode/service.json, never the person's
//   ~/.local/state one, so the app neither adopts the person's service nor
//   offers ours to their OpenCode (the server writes its registration under
//   global.state: cli/src/services/service-config.ts:118-134).
// - service.json in the config folder with a `port` of the launcher's own
//   (cli/src/server-process.ts:63-66: the service reads port from it, else
//   49374, the person's service's port, which ours would then fail to bind).
//   The service also writes its own local password there (service-config.ts
//   `password`); that is not the key.
// - OPENCODE_CONFIG_DIR = <profile> and OPENCODE_DB = <profile>/opencode.db,
//   as the CLI tile (opencode.rs): the engine reads its config folder from
//   OPENCODE_CONFIG_DIR (server-process.ts:39-44, 120-131) in place of
//   ~/.config/opencode, and its database from OPENCODE_DB
//   (cli/src/database-path.ts:4-13). The earlier draft of this tool (9910730)
//   said 2.x ignores OPENCODE_CONFIG_DIR; it does not.
// The launcher stops the engine its own profile registered before each
// launch (so a new key or setting reaches a fresh one), at sign out, and
// when the tool is turned off: the pid from the registration, and only if
// that process is still an `opencode-cli ... serve --service`.
//
// Where that can fail (source, not run). On macOS the app replaces its
// environment with the person's login shell's (`$SHELL -il -c 'env -0'`,
// lifecycle/environment.ts:46-58). The shell inherits the launcher's
// variables, so they come back unchanged, unless a dotfile sets them. But if
// that probe fails or takes over 5 s, or the shell is nushell, the app
// deletes XDG_STATE_HOME (environment.ts:51), and the engine then registers
// as the person's own service. The launcher watches for that: if no engine
// registers in its profile within a minute, it quits the app it started,
// stops an engine the app registered in the person's state folder after the
// launch (only one run from the app's staged CLI), and says why on the tile.
//
// Windows: not offered. The same line deletes XDG_STATE_HOME on every
// Windows start (no shell probe there, environment.ts:47-51), so the engine
// would always register as the person's own service.
//
// The app's own data (Electron userData and sessionData: window state,
// drafts, its staged CLI, and Chromium's HTTP cache) goes in the profile too,
// through OPENCODE_DESKTOP_TEST_ROOT = <profile>, the one switch the release
// build honours (lifecycle/configure.ts:51-60, 82-101; it is meant for
// OpenCode's own tests, so it is checked on each version bump). It sets
// userData = <profile>/desktop, sessionData = <profile>/session and
// XDG_DATA/CONFIG/CACHE/STATE_HOME = <profile>/data, /config, /cache, /state
// (the last the same folder as below). It is needed for the key: the window
// fetches the engine's /api/provider, whose answer carries the provider's
// headers with the key filled in, and Chromium keeps that answer in its HTTP
// cache under sessionData (seen 2026-12-11, real gateway, OpenCode 2.5.1, in
// ~/Library/Application Support/ai.opencode.desktop/Cache before this
// switch). Sign out deletes <profile>/session. Without the switch that cache
// was the person's own OpenCode Desktop's.
//
// Config: the same opencode.json as the CLI tile, written by
// opencode::write_file (provider, models, `permission` for web fetch and
// search, share off, allowlist), with the key header "{env:CONSUS_API_KEY}",
// resolved in the engine's memory from its environment
// (core/src/config/variable.ts). No config file holds the key. The engine's
// /api/provider and /api/model answers carry it in clear, and Chromium kept
// them in its HTTP cache (seen 2026-12-11, real gateway), so the app starts
// with APP_ARGS (no HTTP cache); sign out also deletes <profile>/session in
// case a later version writes it anyway.
//
// The lock: OpenCode's managed config (the CLI's lock path; the engine reads
// the same system folder, core/src/config/discovery.ts:28-39) makes the tile
// managed. Then no opencode.json is written, but the app still runs in the
// launcher's profile (state, port, database) with the key in its
// environment, as the CLI tile does under the lock.
//
// Off unless the org lists it (settings.rs DEFAULT_OFF): as with the CLI,
// any command the agent runs can read the key from its environment.

use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};

use crate::claude_code::read_object;
use crate::models::Target;
use crate::opencode;

pub const PROFILE_DIR: &str = ".opencode-desktop-consus-gateway";
pub const NAME: &str = "OpenCode Desktop";
/// The engine's port: 0xC0E5, beside the default service's 0xC0DE (49374)
/// and the local channel's 0xC0DF, so it never takes the person's.
pub const PORT: u16 = 0xC0E5;
/// Chromium's switch for no HTTP cache, so the engine's answers that carry
/// the key (/api/provider, /api/model) are never written to disk. The app
/// reads its arguments only for opencode:// links (lifecycle/launch-links.ts),
/// so the switch reaches Chromium and nothing else (checked 2026-12-11: 16
/// cache files without it, none with it).
pub const APP_ARGS: &[&str] = &["--disable-http-cache"];

pub fn profile_dir(home: &Path) -> PathBuf {
    home.join(PROFILE_DIR)
}

fn config_path(home: &Path) -> PathBuf {
    profile_dir(home).join("opencode.json")
}

/// The service settings in the config folder (`port`).
fn service_config_path(home: &Path) -> PathBuf {
    profile_dir(home).join("service.json")
}

/// The app's own settings store (userData/opencode.settings, a JSON object
/// it writes itself: storage/store.ts, storage/keys.ts).
fn app_settings_path(home: &Path) -> PathBuf {
    profile_dir(home).join("desktop/opencode.settings")
}

/// The app's Chromium session data, HTTP cache included, which can hold the
/// engine's answers with the key in them: deleted at sign out.
fn session_dir(home: &Path) -> PathBuf {
    profile_dir(home).join("session")
}

fn state_dir(home: &Path) -> PathBuf {
    profile_dir(home).join("state")
}

/// Where the engine registers itself: url, pid, version, local password.
pub fn registration_path(home: &Path) -> PathBuf {
    state_dir(home).join("opencode/service.json")
}

/// The person's own registration, which the launcher only reads.
pub fn default_registration_path(home: &Path) -> PathBuf {
    std::env::var_os("XDG_STATE_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".local/state"))
        .join("opencode/service.json")
}

pub fn db_path(home: &Path) -> PathBuf {
    profile_dir(home).join("opencode.db")
}

/// The variables that give the app and its engine the launcher's profile.
pub fn profile_env(home: &Path) -> Vec<(&'static str, PathBuf)> {
    vec![
        ("OPENCODE_CONFIG_DIR", profile_dir(home)),
        ("OPENCODE_DB", db_path(home)),
        ("XDG_STATE_HOME", state_dir(home)),
        ("OPENCODE_DESKTOP_TEST_ROOT", profile_dir(home)),
    ]
}

/// Why OpenCode Desktop cannot be set up with this key, if it cannot.
pub fn no_models(models_json: &Value, t: &Target) -> Option<String> {
    opencode::no_models_for(models_json, t, NAME)
}

/// Makes the profile and sets the engine's port (always, lock or not), then,
/// unless the org's managed config (`lock`) exists, writes its opencode.json.
/// False when locked.
pub fn write_config(home: &Path, lock: &Path, models_json: &Value, t: &Target) -> Result<bool, String> {
    fs::create_dir_all(state_dir(home)).map_err(|e| e.to_string())?;
    opencode::set_service_key(&service_config_path(home), "port", json!(PORT))?;
    // The engine stops when the app quits (background-service.ts:48-58), so
    // no process holding the key outlives the window, and the one-time
    // "keeps running in the background" dialog, which holds the first quit
    // (and so the launcher's sign out) until someone answers it, never shows
    // (lifecycle/background-notice-machine.ts: skipped when this is off).
    opencode::set_service_key(&app_settings_path(home), "keepServiceRunning", json!(false))?;
    opencode::set_service_key(&app_settings_path(home), "backgroundNoticeShown", json!(true))?;
    if lock.exists() {
        return Ok(false);
    }
    opencode::write_file(&config_path(home), models_json, t, NAME)?;
    Ok(true)
}

/// Removes the launcher's keys from the profile's opencode.json and its port
/// from service.json, and deletes the app's session data (its HTTP cache can
/// hold the key); leaves the rest, including the profile and history.
pub fn remove_config(home: &Path) -> Result<(), String> {
    match fs::remove_dir_all(session_dir(home)) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("{}: {e}", session_dir(home).display())),
    }
    opencode::unset_service_key(&service_config_path(home), "port")?;
    opencode::remove_file(&config_path(home))
}

/// Whether the launcher has set this app up (sign out quits it first).
pub fn has_config(home: &Path) -> bool {
    opencode::has_provider(&config_path(home)) || registration_path(home).exists()
}

/// The pid in a registration file, if it holds one.
pub fn registered_pid(path: &Path) -> Option<u32> {
    read_object(path).ok()?.get("pid")?.as_u64().and_then(|p| u32::try_from(p).ok()).filter(|p| *p > 1)
}

/// Forgets the engine's registration once it is stopped, so the next app
/// starts its own.
pub fn forget_registration(home: &Path) {
    let _ = fs::remove_file(registration_path(home));
}

/// Whether a command line is the desktop app's engine: its staged CLI
/// (userData/cli/<stage>/opencode-cli) or the bundled one, as a service.
pub fn is_engine_command(cmd: &str) -> bool {
    // The staged path has a space in it (Application Support), so the
    // executable is found by its name, not as the first word.
    let words: Vec<&str> = cmd.split_whitespace().collect();
    (cmd.contains("/opencode-cli ") || cmd.contains("\\opencode-cli.exe "))
        && words.contains(&"serve")
        && words.contains(&"--service")
}

/// Whether that engine was started by the launcher's desktop app: its staged
/// copy under the profile's userData (<profile>/desktop/cli/), never the
/// person's own app's or `opencode`.
pub fn is_app_engine_command(cmd: &str) -> bool {
    is_engine_command(cmd) && cmd.contains(&format!("/{PROFILE_DIR}/desktop/cli/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_home(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("consus-launcher-ocd-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn models() -> Value {
        json!([{ "id": "consus/claude-opus-5-5:itar" }, { "id": "consus/claude-haiku-4-5:itar" }])
    }

    fn read(p: &Path) -> Value {
        serde_json::from_str(&fs::read_to_string(p).unwrap()).unwrap()
    }

    #[test]
    fn writes_the_clis_config_in_a_profile_of_its_own() {
        let home = temp_home("write");
        let on = Target { web_access: true, ..Target::default() };
        assert!(write_config(&home, &home.join("no-lock"), &models(), &Target::default()).unwrap());
        let p = home.join(".opencode-desktop-consus-gateway/opencode.json");
        let doc = read(&p);
        assert_eq!(doc["provider"]["consus"]["options"]["headers"]["x-api-key"], "{env:CONSUS_API_KEY}", "the key comes from the environment");
        assert_eq!(doc["model"], "consus/claude-opus-5-5:itar");
        assert_eq!(doc["enabled_providers"], json!(["consus"]));
        assert_eq!(doc["share"], "disabled");
        assert_eq!(doc["permission"], json!({ "webfetch": "deny", "websearch": "deny" }), "web access off by default, as the CLI");
        assert!(!profile_dir(&home).join("node_modules").exists(), "2.x has no config-folder npm install to keep offline");
        write_config(&home, &home.join("no-lock"), &models(), &on).unwrap();
        assert_eq!(read(&p)["permission"], json!({ "websearch": "deny" }));
        assert!(!home.join(".opencode-consus-gateway").exists(), "the CLI tile's profile is not touched");
        assert!(state_dir(&home).is_dir());
        let settings = read(&app_settings_path(&home));
        assert_eq!(settings["keepServiceRunning"], false, "the engine stops when the app quits");
        assert_eq!(settings["backgroundNoticeShown"], true, "no dialog holds the first quit");
        // The app's own settings in that file are kept.
        let mut kept = settings.as_object().unwrap().clone();
        kept.insert("zoomLevel".into(), json!(2));
        fs::write(app_settings_path(&home), serde_json::to_string(&kept).unwrap()).unwrap();
        write_config(&home, &home.join("no-lock"), &models(), &Target::default()).unwrap();
        assert_eq!(read(&app_settings_path(&home))["zoomLevel"], 2);
        // The app's HTTP cache, which can hold the key, goes at sign out.
        fs::create_dir_all(session_dir(&home).join("Cache/Cache_Data")).unwrap();
        fs::write(session_dir(&home).join("Cache/Cache_Data/x_0"), "cached /api/provider").unwrap();

        remove_config(&home).unwrap();
        assert!(!session_dir(&home).exists(), "the app's session data, HTTP cache included, is gone");
        remove_config(&home).unwrap();
        let doc = read(&p);
        assert!(doc["provider"].get("consus").is_none() && doc.get("model").is_none() && doc.get("permission").is_none());
        assert!(!service_config_path(&home).exists(), "only the launcher's port was in it");
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn the_engine_gets_its_own_state_folder_port_and_database() {
        let home = Path::new("/Users/x");
        let env = profile_env(home);
        let get = |k: &str| env.iter().find(|(n, _)| *n == k).map(|(_, p)| p.clone()).unwrap();
        assert_eq!(get("OPENCODE_CONFIG_DIR"), Path::new("/Users/x/.opencode-desktop-consus-gateway"));
        assert_eq!(get("OPENCODE_DB"), Path::new("/Users/x/.opencode-desktop-consus-gateway/opencode.db"));
        assert_eq!(get("XDG_STATE_HOME"), Path::new("/Users/x/.opencode-desktop-consus-gateway/state"));
        assert_eq!(registration_path(home), Path::new("/Users/x/.opencode-desktop-consus-gateway/state/opencode/service.json"));
        // The app's own data root: its state folder is the same one.
        assert_eq!(get("OPENCODE_DESKTOP_TEST_ROOT"), profile_dir(home));
        assert_eq!(get("OPENCODE_DESKTOP_TEST_ROOT").join("state"), get("XDG_STATE_HOME"));
        assert!(APP_ARGS.contains(&"--disable-http-cache"), "the engine's answers carry the key: no HTTP cache");
        assert!(env.iter().all(|(_, p)| p.starts_with(profile_dir(home))));
        assert_ne!(PORT, 0xC0DE, "never the person's service port");
        assert_ne!(db_path(home), opencode::db_path(home), "not the CLI tile's database either");
    }

    #[test]
    fn the_port_is_set_on_every_launch_and_the_services_own_keys_stay() {
        let home = temp_home("port");
        let lock = home.join("managed.json");
        fs::write(&lock, "{}").unwrap();
        assert!(!write_config(&home, &lock, &models(), &Target::default()).unwrap(), "locked");
        assert!(!config_path(&home).exists(), "no opencode.json under the lock");
        assert_eq!(read(&service_config_path(&home)), json!({ "port": PORT }), "the port under the lock too");
        // The service saves its own password beside it; sign out leaves that.
        fs::write(service_config_path(&home), r#"{ "port": 1, "password": "local" }"#).unwrap();
        write_config(&home, &lock, &models(), &Target::default()).unwrap();
        assert_eq!(read(&service_config_path(&home)), json!({ "port": PORT, "password": "local" }));
        remove_config(&home).unwrap();
        assert_eq!(read(&service_config_path(&home)), json!({ "password": "local" }));
        // An unreadable file blocks the launch rather than taking the person's port.
        fs::write(service_config_path(&home), "[").unwrap();
        assert!(write_config(&home, &home.join("no-lock"), &models(), &Target::default()).is_err());
        assert!(!config_path(&home).exists());
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn no_models_names_the_desktop_app() {
        let home = temp_home("empty");
        let none = json!([{ "id": "consus/gemini-3-flash:il4" }]);
        let err = write_config(&home, &home.join("no-lock"), &none, &Target::default()).unwrap_err();
        assert_eq!(err, "No ITAR models for OpenCode Desktop are available to this key.");
        assert_eq!(no_models(&none, &Target::default()).as_deref(), Some(err.as_str()));
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn reads_the_engine_registration_and_knows_the_engine() {
        let home = temp_home("service");
        assert_eq!(registered_pid(&registration_path(&home)), None);
        assert!(!has_config(&home));
        fs::create_dir_all(registration_path(&home).parent().unwrap()).unwrap();
        fs::write(registration_path(&home), r#"{ "id": "a", "url": "http://127.0.0.1:49381", "pid": 4242, "version": "2.5.1", "password": "p" }"#).unwrap();
        assert_eq!(registered_pid(&registration_path(&home)), Some(4242));
        assert!(has_config(&home), "a running engine is the launcher's to stop at sign out");
        forget_registration(&home);
        assert_eq!(registered_pid(&registration_path(&home)), None);

        let staged = "/Users/x/.opencode-desktop-consus-gateway/desktop/cli/2.5.1-arm64/opencode-cli serve --service";
        assert!(is_engine_command(staged) && is_app_engine_command(staged));
        let persons_app = "/Users/x/Library/Application Support/ai.opencode.desktop/cli/2.5.1-arm64/opencode-cli serve --service";
        assert!(is_engine_command(persons_app) && !is_app_engine_command(persons_app), "the person's own OpenCode Desktop");
        assert!(is_engine_command("/Applications/OpenCode.app/Contents/Resources/opencode-cli serve --service"));
        assert!(!is_app_engine_command("/Users/x/.opencode/bin/opencode-cli serve --service"), "the person's own install");
        assert!(!is_engine_command("/opt/homebrew/bin/opencode serve --service"), "the person's own CLI");
        assert!(!is_engine_command("/x/opencode-cli serve --stdio --port 0"));
        let _ = fs::remove_dir_all(&home);
    }
}
