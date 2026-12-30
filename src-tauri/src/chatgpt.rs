// ChatGPT desktop app (ChatGPT Work and Codex modes): ~/.codex/config.toml,
// one per-user file shared with Codex CLI, which the app also writes to. The
// template and its provenance are the policy document's verbatim TOML
// (policy/launcher-policy.json, tools.chatgpt-desktop.toml).
//
// The key is never written to the file. It reaches the app two ways: in the
// environment of the process the launcher starts (env_http_headers, sent as
// x-api-key), and from the launcher's key helper, which the app runs itself
// (auth.command, sent as a bearer token). The gateway prefers x-api-key when
// both arrive. The helper is the only way when the app starts without the
// launcher's environment: opened from the Dock, or on Windows, where the app
// must be started through its package, which passes no environment. The
// template is merged key by key: keys and tables the app or the user put in
// the file stay, and sign out removes only the template's own keys. In TOML,
// top-level keys must sit above the first [table] header; toml_edit keeps
// them there. The app rewrites this file on quit, so callers write it only
// while the app is not running. When the launcher builds a model catalog,
// model_catalog_json points at it; sign out removes that line only if it
// still points at the launcher's file.
//
// The org's own MCP servers (custom connectors) go in the same pass, as
// [mcp_servers.<name>] tables (servers_into, below). This file is the
// person's own, so only names the launcher recorded as its own
// (connectors.json, under "chatgpt-desktop") are ever replaced or removed.
// Checked in the app 2026-12-15 (macOS, ChatGPT 26.1212.32238, Codex mode,
// local test servers): a server with no sign-in, one the app registers
// itself with, and one with a pre-set client ID were each read from here,
// signed in to, and used from a chat on a Consus model. Not checked: the
// app's other mode, Windows.

use base64::Engine as _;
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};
use toml_edit::{value, DocumentMut, InlineTable, Item, Table, TableLike};

use crate::custom::{self, Remote};
use crate::models::{self, Target};

/// This tool's id in `Tools` and in connectors.json's record.
pub const TOOL_ID: &str = "chatgpt-desktop";
/// The record's name for the servers in the Consus copy's own config.toml
/// (dual mode, tools/dual.rs), apart from those in the person's ~/.codex.
pub const COPY_ID: &str = "chatgpt-desktop-copy";
/// Its tile's key, under which launch_tool shows a connector notice.
const TILE: &str = "chatgpt";
const MCP_SERVERS: &str = "mcp_servers";

// Only these GPT models are served over the Responses API the app speaks,
// in preference order. The models endpoint does not expose this.
pub(crate) const RESPONSES_MODELS: [&str; 6] = ["gpt-5.6-terra", "gpt-5.6-sol", "gpt-5.6-luna", "gpt-6.2-sol", "gpt-5.4", "gpt-5.1"];

// The guide's config, minus the inline key, kept verbatim in the policy
// document (policy/launcher-policy.json) with its provenance.

/// The one model the app starts on: the most preferred Responses-served GPT
/// model this key can use at the target level, as a bare id
/// ("gpt-5.6-terra:itar").
pub fn select_model(models_json: &Value, t: &Target) -> Option<String> {
    served(models_json, t).into_iter().next()
}

/// The Responses-served models this key has at the level, in preference
/// order, as bare ids.
fn served(models_json: &Value, t: &Target) -> Vec<String> {
    let ids = models::ids(models_json);
    RESPONSES_MODELS.iter().map(|base| format!("{base}:{}", t.level)).filter(|id| ids.contains(&id.as_str())).collect()
}

/// What ChatGPT and Codex start on: the org's start model among the
/// Responses-served models this key has (its default, else the first of
/// its order), else `select_model`'s preference. A list that places none of
/// them changes nothing here. Pi and Factory fall back on `select_model`
/// itself, which never reads the org's order.
pub fn start_model(models_json: &Value, t: &Target) -> Option<String> {
    let served = served(models_json, t);
    let order = models::ordered(served.clone(), t.models.as_ref());
    models::start(&order, t.models.as_ref()).or(served.first()).cloned()
}

fn no_models_message(t: &Target) -> String {
    format!("No GPT {} models are available to this key.", t.tag())
}

/// Why ChatGPT or Codex cannot be set up with this key, if it cannot.
pub fn no_models(models_json: &Value, t: &Target) -> Option<String> {
    select_model(models_json, t).is_none().then(|| no_models_message(t))
}

fn config_path(home: &Path) -> PathBuf {
    home.join(".codex/config.toml")
}

/// The template's one line for Windows only, under [features]: OpenAI's newer
/// Windows sandbox. Anywhere else Codex only warns about it at each start.
const PREFER_MXC: &str = "prefer_mxc";

/// The template as this system gets it: without PREFER_MXC off Windows.
fn template(windows: bool) -> DocumentMut {
    let mut doc: DocumentMut = crate::policy::policy().chatgpt_toml().parse().expect("the policy document's TOML is valid");
    if !windows {
        drop_prefer_mxc(&mut doc);
    }
    doc
}

/// Removes `prefer_mxc = true`, which launcher 1.11.0 wrote on every system.
/// A person's own `true` looks the same and goes too; any other value is
/// theirs and stays.
fn drop_prefer_mxc(doc: &mut DocumentMut) {
    if let Some(features) = doc.get_mut("features").and_then(Item::as_table_like_mut) {
        if features.get(PREFER_MXC).and_then(Item::as_bool) == Some(true) {
            features.remove(PREFER_MXC);
        }
    }
}

/// Replaces a key's value in place so the key keeps its position and the
/// comments around it; a key that is not there yet is appended.
fn set_leaf(dst: &mut dyn TableLike, k: &str, item: Item) {
    match dst.get_mut(k) {
        Some(existing) => {
            let decor = existing.as_value().map(|v| v.decor().clone());
            *existing = item;
            if let (Some(d), Some(v)) = (decor, existing.as_value_mut()) {
                *v.decor_mut() = d;
            }
        }
        None => {
            dst.insert(k, item);
        }
    }
}

/// Copies every key of `src` into `dst`, recursing into tables so keys the
/// app or the user added inside them survive. A key that exists in `dst`
/// as something other than a table where `src` has a table is an error.
fn merge_into(dst: &mut dyn TableLike, src: &Table, path: &str) -> Result<(), String> {
    for (k, item) in src.iter() {
        let here = if path.is_empty() { k.to_string() } else { format!("{path}.{k}") };
        match item.as_table() {
            Some(sub) => {
                if dst.get(k).is_none() {
                    let mut t = Table::new();
                    t.set_implicit(sub.is_implicit());
                    dst.insert(k, Item::Table(t));
                }
                let child = dst
                    .get_mut(k)
                    .and_then(Item::as_table_like_mut)
                    .ok_or_else(|| format!("config.toml: '{here}' is not a table"))?;
                merge_into(child, sub, &here)?;
            }
            None => set_leaf(dst, k, item.clone()),
        }
    }
    Ok(())
}

/// The inverse of merge_into: removes `src`'s keys from `dst`, and a table
/// only once nothing else is left in it.
fn strip_from(dst: &mut dyn TableLike, src: &Table) {
    for (k, item) in src.iter() {
        match item.as_table() {
            Some(sub) => {
                let empty = match dst.get_mut(k).and_then(Item::as_table_like_mut) {
                    Some(child) => {
                        strip_from(child, sub);
                        child.is_empty()
                    }
                    None => false,
                };
                if empty {
                    dst.remove(k);
                }
            }
            None => {
                dst.remove(k);
            }
        }
    }
}

/// The launcher's one key beyond the template: the model catalog, which
/// lets the app name Consus models and list them in its picker.
fn extra(catalog: Option<&Path>) -> Table {
    let mut t = Table::new();
    if let Some(c) = catalog {
        t.insert("model_catalog_json", value(c.display().to_string()));
    }
    t
}

/// The Consus copy's keys beyond the one copy's (dual mode). Its config.toml
/// is the launcher's alone, in the copy's own CODEX_HOME:
/// - `mcp_oauth_credentials_store = "file"`: connector tokens in that
///   folder, not in the keychain item "Codex MCP Credentials", which the
///   person's own ChatGPT would also read for a server of the same name
///   and URL;
/// - `[desktop] projectlessWorkspaceRoot`: chats with no project work in
///   `work` (the app's own setting, which it saves in this file), not in
///   ~/Documents/Codex, where the person's own ChatGPT works.
fn copy_extra(catalog: Option<&Path>, work: &Path) -> Table {
    let mut t = extra(catalog);
    t.insert("mcp_oauth_credentials_store", value("file"));
    let mut desktop = Table::new();
    desktop.insert("projectlessWorkspaceRoot", value(work.display().to_string()));
    t.insert("desktop", Item::Table(desktop));
    t
}

/// write_config for the Consus copy: its own `home` (its CODEX_HOME is
/// `home/.codex`), the copy's keys, and the org's servers recorded under
/// COPY_ID.
pub fn write_copy_config(home: &Path, models_json: &Value, t: &Target, catalog: Option<&Path>, helper: &Path, work: &Path) -> Result<(), String> {
    let path = config_path(home);
    write_config_at(&path, models_json, &copy_extra(catalog, work), t, Some(helper))?;
    custom::launch_step(TILE, |record| write_connectors(&path, COPY_ID, &Remote::all(&t.custom), record));
    Ok(())
}

/// remove_config for the Consus copy: its servers, then the launcher's
/// keys, the copy's included. What the app itself saved stays.
pub fn remove_copy_config(home: &Path, catalog: &Path, work: &Path) -> Result<(), String> {
    let path = config_path(home);
    let servers = custom::remove_step(|record| write_connectors(&path, COPY_ID, &[], record));
    let settings = remove_config_at(&path, &copy_extra(Some(catalog), work));
    servers.and(settings)
}

/// `catalog` is a catalog file the launcher wrote (see codex::catalog), or
/// None to leave whatever the file has. `helper` is the launcher's bare-key
/// helper, which the app runs for the key.
pub fn write_config(home: &Path, models_json: &Value, t: &Target, catalog: Option<&Path>, helper: &Path) -> Result<(), String> {
    let path = config_path(home);
    write_config_at(&path, models_json, &extra(catalog), t, Some(helper))?;
    // The org's servers, in the same pass (decision:launcher-connector-
    // writers-uniform): a failure never stops the launch; the tile says so.
    custom::launch_step(TILE, |record| write_connectors(&path, TOOL_ID, &Remote::all(&t.custom), record));
    Ok(())
}

/// The template, then `extra` (keys only this file carries), merged into
/// the config.toml at `path`; with `helper`, the provider also runs it for
/// the key.
pub fn write_config_at(path: &Path, models_json: &Value, extra: &Table, t: &Target, helper: Option<&Path>) -> Result<(), String> {
    write_config_on(cfg!(windows), path, models_json, extra, t, helper)
}

fn write_config_on(windows: bool, path: &Path, models_json: &Value, extra: &Table, t: &Target, helper: Option<&Path>) -> Result<(), String> {
    let model = start_model(models_json, t).ok_or_else(|| no_models_message(t))?;

    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let existing = fs::read_to_string(path).unwrap_or_default();
    let mut doc: DocumentMut = existing
        .parse()
        .map_err(|e| format!("{}: {e}", path.display()))?;

    // Merging never deletes, so what 1.11.0 wrote is taken out here.
    if !windows {
        drop_prefer_mxc(&mut doc);
    }
    merge_into(doc.as_table_mut(), template(windows).as_table(), "")?;
    merge_into(doc.as_table_mut(), extra, "")?;
    set_leaf(doc.as_table_mut(), "model", value(model));
    // The agent's commands reach the network only when the org turned web
    // access on; the template's own value is the closed one. (web_search
    // stays "disabled" either way: it is OpenAI's hosted tool, which the
    // gateway strips from every request.)
    if let Some(sandbox) = doc.get_mut("sandbox_workspace_write").and_then(Item::as_table_like_mut) {
        set_leaf(sandbox, "network_access", value(crate::policy::policy().codex_network_access(t.web_access)));
    }
    // Point the provider at the org's endpoint. A hand-made config carries
    // the key inline; the environment replaces it.
    if let Some(consus) = doc
        .get_mut("model_providers")
        .and_then(Item::as_table_like_mut)
        .and_then(|p| p.get_mut("consus"))
        .and_then(Item::as_table_like_mut)
    {
        set_leaf(consus, "base_url", value(t.v1()));
        consus.remove("http_headers");
        if let Some(h) = helper {
            // Run directly, not through a shell, so the path needs no quoting.
            let mut auth = InlineTable::new();
            auth.insert("command", h.display().to_string().into());
            set_leaf(consus, "auth", value(auth));
        }
    }

    save(path, &doc)
}

/// The org's own connectors in a Codex config.toml, the same step in every
/// tool (decision:launcher-connector-writers-uniform): makes the
/// `[mcp_servers]` at `path` hold exactly `remotes` among the names recorded
/// under `tool` ("codex-cli" for Codex CLI's profile, "chatgpt-desktop" for
/// the person's own ~/.codex), and records those names. An empty list
/// removes them (sign out, tool off). The file is written first and the
/// names recorded after, under the record's lock; a file that does not
/// parse is left as it is, and so are the names, so a later run retries.
/// Nothing is created when there is nothing to write or remove, and a file
/// that held only the launcher's servers goes with them. The OAuth access
/// and refresh tokens Codex stored are not touched here (tools/connectors.rs,
/// codex_logout, runs before removal).
pub(crate) fn write_connectors(path: &Path, tool: &str, remotes: &[Remote], record: &Path) -> Result<(), String> {
    custom::update(record, |r| {
        let owned = r.tools.get(tool).cloned().unwrap_or_default();
        if remotes.is_empty() && owned.is_empty() {
            return Ok(());
        }
        let existing = match fs::read_to_string(path) {
            Ok(s) => s,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(format!("{}: {e}", path.display())),
        };
        let mut doc: DocumentMut = existing.parse().map_err(|e| format!("{}: {e}", path.display()))?;
        let now = servers_into(&mut doc, &owned, remotes)?;
        if doc.to_string() != existing {
            if doc.as_table().is_empty() {
                fs::remove_file(path).map_err(|e| format!("{}: {e}", path.display()))?;
            } else {
                if let Some(dir) = path.parent() {
                    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
                }
                save(path, &doc)?;
            }
        }
        set_owned(r, tool, now);
        Ok(())
    })?
}

/// Written whole on macOS, so a Codex starting at the same moment reads the
/// old file or the new one, never half of one (settings::write_settings_file);
/// owner-only, as before.
fn save(path: &Path, doc: &DocumentMut) -> Result<(), String> {
    crate::settings::write_settings_file(path, &doc.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600)).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn set_owned(r: &mut custom::Record, tool: &str, names: Vec<String>) {
    if names.is_empty() {
        r.tools.remove(tool);
    } else {
        r.tools.insert(tool.to_string(), names);
    }
}

/// Codex's callback id for a server: base64url (no padding) of the first 9
/// bytes of SHA-256 of the server's URL as the `url` crate writes it, with
/// no fragment (codex-rs/rmcp-client/src/oauth_callback.rs,
/// callback_id_from_server_url). tauri::Url is that crate's type.
fn callback_id(url: &str) -> String {
    let normal = match tauri::Url::parse(url) {
        Ok(mut u) => {
            u.set_fragment(None);
            u.to_string()
        }
        // Not reached for a URL the gateway's rules let through.
        Err(_) => url.to_string(),
    };
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(&Sha256::digest(normal.as_bytes())[..9])
}

/// One server as Codex reads it (codex-rs/config/src/mcp_types.rs, read at
/// 0.160.0 and 0.177.4): `url` alone makes it a streamable HTTP
/// server, which registers itself or needs no sign-in. With the org's
/// pre-set client id, an `oauth` table: `client_id`, the `callback_port` it
/// was registered with, and `callback_url`. Without `callback_url` Codex
/// sends `http://127.0.0.1:<port>/callback/<id>`; the org registered that
/// client for Claude Code's `http://localhost:<port>/callback`, and some
/// authorization servers accept only the host they have. So the launcher
/// names `localhost`, and ends the path in Codex's callback id, which Codex
/// requires when the authorization server does not return `iss` (else it
/// drops the configured URL). A server that matches redirects by path
/// prefix (Slack does) then accepts it. No client secret is ever written:
/// the gateway's rules refuse one.
fn server_table(r: &Remote) -> Table {
    let mut t = Table::new();
    t.insert("url", value(r.url.as_str()));
    if r.client_id.is_some() || r.callback_port.is_some() {
        let mut oauth = Table::new();
        if let Some(id) = &r.client_id {
            oauth.insert("client_id", value(id.as_str()));
        }
        if let Some(port) = r.callback_port {
            oauth.insert("callback_port", value(i64::from(port)));
            if r.client_id.is_some() {
                oauth.insert("callback_url", value(format!("http://localhost:{port}/callback/{}", callback_id(&r.url))));
            }
        }
        t.insert("oauth", Item::Table(oauth));
    }
    t
}

/// Makes `[mcp_servers]` hold `wanted`, touching only names in `owned` (the
/// launcher's from before) or wanted now; a name the person already uses is
/// left as it is and not taken (custom::merge_owned decides). Returns the
/// names the launcher owns afterwards. An empty `[mcp_servers]` left behind
/// is removed. Slack (the built-in connector) is not written here yet: its
/// callback port for Codex needs the portal's agreement first.
fn servers_into(doc: &mut DocumentMut, owned: &[String], wanted: &[Remote]) -> Result<Vec<String>, String> {
    let not_table = || format!("config.toml: '{MCP_SERVERS}' is not a table");
    let mut present: Map<String, Value> = match doc.get(MCP_SERVERS) {
        None => Map::new(),
        Some(item) => item.as_table_like().ok_or_else(not_table)?.iter().map(|(k, _)| (k.to_string(), Value::Null)).collect(),
    };
    let now = custom::merge_owned(&mut present, owned, wanted.iter().map(|r| (r.name.clone(), Value::Null)).collect());
    if doc.get(MCP_SERVERS).is_none() {
        if now.is_empty() {
            return Ok(now);
        }
        let mut t = Table::new();
        t.set_implicit(true);
        doc.insert(MCP_SERVERS, Item::Table(t));
    }
    let servers = doc.get_mut(MCP_SERVERS).and_then(Item::as_table_like_mut).ok_or_else(not_table)?;
    for name in owned.iter().filter(|n| !now.contains(n)) {
        servers.remove(name);
    }
    if !now.is_empty() {
        let servers = doc.get_mut(MCP_SERVERS).and_then(Item::as_table_mut).ok_or_else(not_table)?;
        for r in wanted.iter().filter(|r| now.contains(&r.name)) {
            servers.insert(&r.name, Item::Table(server_table(r)));
        }
    }
    if doc.get(MCP_SERVERS).and_then(Item::as_table_like).is_some_and(|t| t.is_empty()) {
        doc.remove(MCP_SERVERS);
    }
    Ok(now)
}

/// Removes the launcher's keys and leaves everything else; a comment
/// attached to a removed key goes with it. A file with nothing left in it
/// is deleted.
/// `catalog` is the launcher's catalog file: model_catalog_json is removed
/// only when it points there, so a catalog the user set up stays.
pub fn remove_config(home: &Path, catalog: &Path) -> Result<(), String> {
    let path = config_path(home);
    // The launcher's servers first, so a file left with nothing is deleted
    // below; an error is returned after the rest, and the names stay.
    let servers = custom::remove_step(|record| write_connectors(&path, TOOL_ID, &[], record));
    let ours = fs::read_to_string(&path)
        .ok()
        .and_then(|s| s.parse::<DocumentMut>().ok())
        .and_then(|d| d.get("model_catalog_json").and_then(|v| v.as_str()).map(String::from))
        .is_some_and(|v| Path::new(&v) == catalog);
    let settings = remove_config_at(&path, &extra(ours.then_some(catalog)));
    servers.and(settings)
}

/// Whether the user's config holds the launcher's settings, so sign out has
/// something to remove (and ChatGPT, if open, must be closed first).
pub fn has_config(home: &Path) -> bool {
    fs::read_to_string(config_path(home))
        .ok()
        .and_then(|s| s.parse::<DocumentMut>().ok())
        .is_some_and(|d| launcher_wrote(&d))
}

/// Whether the launcher recorded servers of its own in the user's config,
/// which sign out removes even where the person took its provider out
/// (and ChatGPT, if open, must be closed first for that too).
pub fn has_servers() -> bool {
    custom::record_path().is_some_and(|p| custom::Record::load(p).tools.contains_key(TOOL_ID))
}

/// The launcher's mark: its provider, with the key taken from the
/// environment. The same key names in a user's own Codex config are theirs.
fn launcher_wrote(doc: &DocumentMut) -> bool {
    doc.get("model_providers")
        .and_then(|p| p.get("consus"))
        .and_then(|c| c.get("env_http_headers"))
        .and_then(|h| h.get("x-api-key"))
        .and_then(Item::as_str)
        == Some("CONSUS_API_KEY")
}

/// Does nothing to a file the launcher did not write: its provider, with the
/// key taken from the environment, is the launcher's mark. The same key
/// names in a user's own Codex config are theirs. The launcher's servers are
/// removed by write_connectors, before this.
pub fn remove_config_at(path: &Path, extra: &Table) -> Result<(), String> {
    remove_config_on(cfg!(windows), path, extra)
}

fn remove_config_on(windows: bool, path: &Path, extra: &Table) -> Result<(), String> {
    let Ok(existing) = fs::read_to_string(path) else {
        return Ok(());
    };
    let mut doc: DocumentMut = existing
        .parse()
        .map_err(|e| format!("{}: {e}", path.display()))?;
    if !launcher_wrote(&doc) {
        return Ok(());
    }
    // The helper entry is the launcher's too, though not in the template.
    if let Some(consus) = doc
        .get_mut("model_providers")
        .and_then(Item::as_table_like_mut)
        .and_then(|p| p.get_mut("consus"))
        .and_then(Item::as_table_like_mut)
    {
        consus.remove("auth");
    }
    if !windows {
        drop_prefer_mxc(&mut doc);
    }
    strip_from(doc.as_table_mut(), template(windows).as_table());
    strip_from(doc.as_table_mut(), extra);
    doc.as_table_mut().remove("model");
    if doc.as_table().is_empty() {
        return fs::remove_file(path).map_err(|e| e.to_string());
    }
    fs::write(path, doc.to_string()).map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn helper() -> &'static Path {
        Path::new("/Users/x/Library/Application Support/io.consus.launcher/codex-key-helper")
    }

    // Shaped like a real file the app and a user have both written to.
    const EXISTING: &str = r#"# Consus Gateway: compliance baseline
model = "gpt-5.6-sol:itar"
model_provider = "consus"
model_reasoning_effort = "medium"
model_catalog_json = "/Users/x/.codex-gateway/consus-models.json"
web_search = "disabled"
notify = ["/Users/x/Client", "turn-ended"]

[sandbox_workspace_write]
network_access = false

[model_providers.consus]
name = "Consus Gateway"
base_url = "https://api.consus.io/v1"
wire_api = "responses"
http_headers = { "x-api-key" = "REDACTED_KEY" }

[model_providers.other]
name = "Something else"

[features]
computer_use = true
custom_flag = true

[projects."/Users/x/proj"]
trust_level = "trusted"

[desktop]
followUpQueueMode = "steer"
"#;

    fn temp_home(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("consus-launcher-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join(".codex")).unwrap();
        dir
    }

    const MODELS: &str = r#"[
        { "id": "consus/claude-opus-5:itar" },
        { "id": "consus/gpt-5.6-sol:itar" },
        { "id": "consus/gpt-5.6-terra:itar" }
    ]"#;

    fn server(name: &str, blob: Value) -> crate::models::CustomServer {
        crate::models::CustomServer { name: name.into(), claude_code: Some(blob), claude_desktop: None }
    }

    fn with_servers(list: Vec<crate::models::CustomServer>) -> Target {
        Target { custom: list, ..Target::default() }
    }

    fn record_at(home: &Path) -> PathBuf {
        home.join("connectors.json")
    }

    /// A ChatGPT launch's two steps, with the record at `record`.
    fn launch(path: &Path, models: &Value, t: &Target, record: &Path) -> Result<(), String> {
        write_config_at(path, models, &extra(None), t, Some(helper()))?;
        write_connectors(path, TOOL_ID, &Remote::all(&t.custom), record)
    }

    /// ChatGPT's removal, with the record at `record`.
    fn sign_out(path: &Path, record: &Path) -> Result<(), String> {
        let servers = write_connectors(path, TOOL_ID, &[], record);
        servers.and(remove_config_at(path, &extra(None)))
    }

    #[test]
    fn the_copys_config_keeps_tokens_and_work_in_its_own_folders() {
        let home = temp_home("copy");
        let record = record_at(&home);
        let path = config_path(&home);
        let (catalog, work) = (home.join("chatgpt-models.json"), Path::new("/Users/x/Consus/ChatGPT"));
        let t = with_servers(vec![server("issues", json!({ "type": "http", "url": "https://mcp.example.com/mcp" }))]);
        write_config_at(&path, &serde_json::from_str(MODELS).unwrap(), &copy_extra(Some(&catalog), work), &t, Some(helper())).unwrap();
        write_connectors(&path, COPY_ID, &Remote::all(&t.custom), &record).unwrap();
        let doc: DocumentMut = fs::read_to_string(&path).unwrap().parse().unwrap();
        assert_eq!(doc["mcp_oauth_credentials_store"].as_str(), Some("file"));
        assert_eq!(doc["desktop"]["projectlessWorkspaceRoot"].as_str(), Some("/Users/x/Consus/ChatGPT"));
        assert_eq!(doc["model_catalog_json"].as_str(), catalog.to_str());
        assert_eq!(doc["model_providers"]["consus"]["auth"]["command"].as_str(), helper().to_str());
        assert_eq!(doc["mcp_servers"]["issues"]["url"].as_str(), Some("https://mcp.example.com/mcp"));
        let r = custom::Record::load(&record);
        assert_eq!(r.tools[COPY_ID], ["issues"]);
        assert!(!r.tools.contains_key(TOOL_ID), "the person's ~/.codex owns nothing new");
        let text = fs::read_to_string(&path).unwrap();
        assert!(out_of_tables(&text).contains("mcp_oauth_credentials_store"), "a top-level key above the first table");

        // The app saves its own desktop settings beside the launcher's.
        let mut doc = doc;
        doc["desktop"]["followUpQueueMode"] = value("steer");
        fs::write(&path, doc.to_string()).unwrap();
        let servers = write_connectors(&path, COPY_ID, &[], &record);
        servers.and(remove_config_at(&path, &copy_extra(Some(&catalog), work))).unwrap();
        let left: DocumentMut = fs::read_to_string(&path).unwrap().parse().unwrap();
        assert_eq!(left.to_string().trim_start(), "[desktop]\nfollowUpQueueMode = \"steer\"\n", "only what the app saved stays");
        assert!(!custom::Record::load(&record).tools.contains_key(COPY_ID));
        let _ = fs::remove_dir_all(&home);
    }

    /// The part of a config.toml above its first table.
    fn out_of_tables(text: &str) -> &str {
        text.split("\n[").next().unwrap()
    }

    #[test]
    fn the_callback_id_is_codexs() {
        // The value worked out in the connectors write-up for Slack.
        assert_eq!(callback_id("https://mcp.slack.com/mcp"), "lukW65nqn7xj");
        assert_eq!(callback_id("https://MCP.slack.com:443/mcp#x"), "lukW65nqn7xj", "as the url crate writes it");
        assert_eq!(callback_id("https://example.com"), callback_id("https://example.com/"));
    }

    #[test]
    fn a_server_is_its_url_and_with_a_preset_client_its_oauth_table() {
        let plain = Remote { name: "issues".into(), url: "https://mcp.example.com/mcp".into(), client_id: None, callback_port: None };
        let t = server_table(&plain);
        assert_eq!(t["url"].as_str(), Some("https://mcp.example.com/mcp"));
        assert!(t.get("oauth").is_none(), "registers itself: nothing else");

        let preset = Remote { client_id: Some("org-client".into()), callback_port: Some(3118), url: "https://mcp.slack.com/mcp".into(), ..plain };
        let t = server_table(&preset);
        assert_eq!(t["oauth"]["client_id"].as_str(), Some("org-client"));
        assert_eq!(t["oauth"]["callback_port"].as_integer(), Some(3118));
        assert_eq!(t["oauth"]["callback_url"].as_str(), Some("http://localhost:3118/callback/lukW65nqn7xj"));
        assert!(t["oauth"].get("client_secret").is_none());
    }

    #[test]
    fn servers_merge_by_owned_names_and_leave_the_persons_own() {
        let home = temp_home("servers");
        let record = record_at(&home);
        let mine = "[mcp_servers.mine]\ncommand = \"my-server\"\n\n[mcp_servers.docs]\nurl = \"https://mine.example/mcp\"\n";
        fs::write(config_path(&home), mine).unwrap();
        let models: Value = serde_json::from_str(MODELS).unwrap();
        let t = with_servers(vec![
            server("issues", json!({ "type": "http", "url": "https://mcp.example.com/mcp" })),
            server("docs", json!({ "type": "http", "url": "https://org.example/mcp" })),
            server("crm", json!({ "type": "http", "url": "https://crm.example/mcp", "oauth": { "clientId": "c1", "callbackPort": 4000 } })),
        ]);
        let path = config_path(&home);
        launch(&path, &models, &t, &record).unwrap();
        let doc: DocumentMut = fs::read_to_string(&path).unwrap().parse().unwrap();
        assert_eq!(doc["mcp_servers"]["issues"]["url"].as_str(), Some("https://mcp.example.com/mcp"));
        assert_eq!(doc["mcp_servers"]["docs"]["url"].as_str(), Some("https://mine.example/mcp"), "the person's own name is not taken");
        assert_eq!(doc["mcp_servers"]["mine"]["command"].as_str(), Some("my-server"));
        assert_eq!(doc["mcp_servers"]["crm"]["oauth"]["client_id"].as_str(), Some("c1"));
        assert_eq!(custom::Record::load(&record).tools[TOOL_ID], ["issues", "crm"]);

        // The org drops crm: only it goes.
        let t = with_servers(vec![server("issues", json!({ "type": "http", "url": "https://mcp.example.com/v2" }))]);
        launch(&path, &models, &t, &record).unwrap();
        let doc: DocumentMut = fs::read_to_string(&path).unwrap().parse().unwrap();
        assert!(doc["mcp_servers"].get("crm").is_none());
        assert_eq!(doc["mcp_servers"]["issues"]["url"].as_str(), Some("https://mcp.example.com/v2"), "changed in the portal, changed here");
        assert_eq!(custom::Record::load(&record).tools[TOOL_ID], ["issues"]);

        // The org lists none: the launcher's go, the person's stay.
        launch(&path, &models, &Target::default(), &record).unwrap();
        let doc: DocumentMut = fs::read_to_string(&path).unwrap().parse().unwrap();
        assert!(doc["mcp_servers"].get("issues").is_none());
        assert!(doc["mcp_servers"].get("mine").is_some() && doc["mcp_servers"].get("docs").is_some());
        assert!(!custom::Record::load(&record).tools.contains_key(TOOL_ID));
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn sign_out_removes_the_launchers_servers_and_keeps_the_persons() {
        let home = temp_home("servers-out");
        let record = record_at(&home);
        let path = config_path(&home);
        fs::write(&path, "notify = [\"x\"]\n\n[mcp_servers.mine]\nurl = \"https://mine.example/mcp\"\n").unwrap();
        let t = with_servers(vec![server("issues", json!({ "type": "http", "url": "https://mcp.example.com/mcp" }))]);
        launch(&path, &serde_json::from_str(MODELS).unwrap(), &t, &record).unwrap();
        // Another tool's names in the same record are not this tool's.
        custom::update(&record, |r| r.tools.insert("codex-cli".into(), vec!["mine".into()])).unwrap();
        sign_out(&path, &record).unwrap();
        let doc: DocumentMut = fs::read_to_string(&path).unwrap().parse().unwrap();
        assert!(doc["mcp_servers"].get("issues").is_none());
        assert_eq!(doc["mcp_servers"]["mine"]["url"].as_str(), Some("https://mine.example/mcp"));
        assert!(doc.get("model_providers").is_none());
        let r = custom::Record::load(&record);
        assert!(!r.tools.contains_key(TOOL_ID));
        assert_eq!(r.tools["codex-cli"], ["mine"]);
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn the_launchers_servers_go_even_from_a_file_it_no_longer_marks() {
        // The person took the provider out by hand; the servers the launcher
        // recorded are still its own.
        let home = temp_home("servers-unmarked");
        let record = record_at(&home);
        let path = config_path(&home);
        fs::write(&path, "model = \"gpt-5.4\"\n\n[mcp_servers.issues]\nurl = \"https://mcp.example.com/mcp\"\n").unwrap();
        custom::update(&record, |r| r.tools.insert(TOOL_ID.into(), vec!["issues".into()])).unwrap();
        sign_out(&path, &record).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "model = \"gpt-5.4\"\n", "only the server goes; their model stays");
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn a_fresh_machine_with_servers_still_ends_with_no_file() {
        let home = temp_home("servers-fresh");
        let record = record_at(&home);
        let path = config_path(&home);
        let t = Target {
            custom: vec![server("issues", json!({ "type": "http", "url": "https://mcp.example.com/mcp" }))],
            ..Target::default()
        };
        launch(&path, &json!([{ "id": "consus/gpt-5.4:itar" }]), &t, &record).unwrap();
        sign_out(&path, &record).unwrap();
        assert!(!path.exists());
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn mcp_servers_that_is_not_a_table_is_an_error_and_the_record_stays() {
        let home = temp_home("servers-bad");
        let record = record_at(&home);
        let path = config_path(&home);
        fs::write(&path, "mcp_servers = 1\n").unwrap();
        custom::update(&record, |r| r.tools.insert(TOOL_ID.into(), vec!["issues".into()])).unwrap();
        let t = with_servers(vec![server("issues", json!({ "type": "http", "url": "https://mcp.example.com/mcp" }))]);
        let err = launch(&path, &json!([{ "id": "consus/gpt-5.4:itar" }]), &t, &record).unwrap_err();
        assert!(err.contains("mcp_servers"), "{err}");
        assert_eq!(custom::Record::load(&record).tools[TOOL_ID], ["issues"]);
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn merge_keeps_user_content_and_drops_inline_key() {
        let home = temp_home("merge");
        fs::write(config_path(&home), EXISTING).unwrap();
        write_config(&home, &serde_json::from_str(MODELS).unwrap(), &Target::default(), None, helper()).unwrap();
        let out = fs::read_to_string(config_path(&home)).unwrap();

        assert!(out.contains("model = \"gpt-5.6-terra:itar\""));
        assert!(out.contains("env_http_headers"));
        assert!(!out.contains("REDACTED_KEY"));
        assert!(!out.contains("\nhttp_headers"));
        assert!(out.contains("computer_use = false"), "template value wins");
        assert!(out.contains("custom_flag = true"), "app-added key inside a template table survives");
        assert!(out.contains("[model_providers.other]"));
        assert!(out.contains("[projects.\"/Users/x/proj\"]"));
        assert!(out.contains("followUpQueueMode"));
        assert!(out.contains("# Consus Gateway: compliance baseline"));
        assert!(!home.join(".codex/config.toml.consus-bak").exists(), "no snapshot of a key-bearing file");
        assert!(!out.contains("Docs checked"), "the template's own header comment stays in the template");

        let first_table = out.find("\n[").unwrap();
        for key in ["model = ", "model_provider = ", "model_catalog_json", "notify = ["] {
            assert!(out.find(key).unwrap() < first_table, "{key} must sit above the first table");
        }
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn remove_strips_only_the_launchers_keys() {
        let home = temp_home("remove");
        fs::write(config_path(&home), EXISTING).unwrap();
        write_config(&home, &serde_json::from_str(MODELS).unwrap(), &Target::default(), None, helper()).unwrap();
        remove_config(&home, Path::new("/nowhere/chatgpt-models.json")).unwrap();
        let out = fs::read_to_string(config_path(&home)).unwrap();

        for gone in ["model = ", "model_provider = ", "env_http_headers", "[model_providers.consus]", "[sandbox_workspace_write]", "[otel]"] {
            assert!(!out.contains(gone), "{gone} should be removed");
        }
        for kept in ["[model_providers.other]", "custom_flag = true", "[projects.\"/Users/x/proj\"]", "followUpQueueMode", "notify = [", "model_catalog_json"] {
            assert!(out.contains(kept), "{kept} should survive");
        }
        assert!(!out.contains("computer_use"), "template key inside a shared table is removed");
        let _ = fs::remove_dir_all(&home);
    }

    /// The config.toml written for one system over `before`.
    fn written_on(windows: bool, path: &Path, before: &str, extra: &Table) -> String {
        fs::write(path, before).unwrap();
        write_config_on(windows, path, &serde_json::from_str(MODELS).unwrap(), extra, &Target::default(), Some(helper())).unwrap();
        fs::read_to_string(path).unwrap()
    }

    #[test]
    fn the_windows_sandbox_line_is_written_on_windows_only() {
        let home = temp_home("mxc");
        // The call the launcher makes, on the system this test runs on.
        write_config(&home, &serde_json::from_str(MODELS).unwrap(), &Target::default(), None, helper()).unwrap();
        let out = fs::read_to_string(config_path(&home)).unwrap();
        assert_eq!(out.contains("prefer_mxc = true"), cfg!(windows), "{out}");

        // Both systems, for ~/.codex and for the Consus copy: that line is the
        // only difference.
        let path = config_path(&home);
        for extra in [extra(None), copy_extra(None, Path::new("/Users/x/Consus/ChatGPT"))] {
            for before in ["", EXISTING] {
                let win = written_on(true, &path, before, &extra);
                assert_eq!(win.matches("prefer_mxc = true\n").count(), 1, "{win}");
                assert_eq!(written_on(false, &path, before, &extra), win.replace("prefer_mxc = true\n", ""));
            }
        }
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn off_windows_the_line_1_11_0_wrote_goes_at_the_next_launch_or_sign_out() {
        let home = temp_home("mxc-upgrade");
        let path = config_path(&home);
        for before in ["", EXISTING] {
            // Writing as Windows does is what 1.11.0 did on every system.
            let old = written_on(true, &path, before, &extra(None));
            assert_eq!(written_on(false, &path, &old, &extra(None)), written_on(false, &path, before, &extra(None)));

            fs::write(&path, &old).unwrap();
            remove_config_on(false, &path, &extra(None)).unwrap();
            match before {
                "" => assert!(!path.exists(), "no empty [features] left behind"),
                _ => {
                    let left = fs::read_to_string(&path).unwrap();
                    assert!(!left.contains("prefer_mxc") && left.contains("custom_flag = true"), "{left}");
                }
            }
        }
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn off_windows_a_persons_own_false_stays() {
        let home = temp_home("mxc-own");
        let path = config_path(&home);
        let theirs = "[features]\nprefer_mxc = false\n";
        assert!(written_on(false, &path, theirs, &extra(None)).contains("prefer_mxc = false"));
        remove_config_on(false, &path, &extra(None)).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), theirs);
        // On Windows the launcher's value wins, as before.
        assert!(written_on(true, &path, theirs, &extra(None)).contains("prefer_mxc = true"));
        remove_config_on(true, &path, &extra(None)).unwrap();
        assert!(!path.exists());
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn only_the_launchers_settings_count_as_its_config() {
        let home = temp_home("has");
        assert!(!has_config(&home), "no file");
        fs::write(config_path(&home), EXISTING).unwrap();
        assert!(!has_config(&home), "the user's own config");
        write_config(&home, &serde_json::from_str(MODELS).unwrap(), &Target::default(), None, helper()).unwrap();
        assert!(has_config(&home));
        remove_config(&home, Path::new("/nowhere/chatgpt-models.json")).unwrap();
        assert!(!has_config(&home), "gone at sign out");
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn fresh_machine_ends_with_no_file() {
        let home = temp_home("fresh");
        write_config(&home, &json!([{ "id": "consus/gpt-5.4:itar" }]), &Target::default(), None, helper()).unwrap();
        assert!(config_path(&home).exists());
        remove_config(&home, Path::new("/nowhere/chatgpt-models.json")).unwrap();
        assert!(!config_path(&home).exists());
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn a_non_table_in_the_way_is_an_error_not_a_panic() {
        let home = temp_home("conflict");
        fs::write(config_path(&home), "features = 1\n").unwrap();
        let err = write_config(&home, &json!([{ "id": "consus/gpt-5.4:itar" }]), &Target::default(), None, helper()).unwrap_err();
        assert!(err.contains("features"), "{err}");
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn the_agents_network_follows_web_access() {
        let home = std::env::temp_dir().join(format!("consus-launcher-chatgpt-web-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        let models = json!([{ "id": "consus/gpt-5.4:itar" }]);
        write_config(&home, &models, &Target::default(), None, helper()).unwrap();
        let doc: DocumentMut = fs::read_to_string(config_path(&home)).unwrap().parse().unwrap();
        assert_eq!(doc["sandbox_workspace_write"]["network_access"].as_bool(), Some(false));
        assert_eq!(doc["web_search"].as_str(), Some("disabled"));
        let on = Target { web_access: true, ..Target::default() };
        write_config(&home, &models, &on, None, helper()).unwrap();
        let doc: DocumentMut = fs::read_to_string(config_path(&home)).unwrap().parse().unwrap();
        assert_eq!(doc["sandbox_workspace_write"]["network_access"].as_bool(), Some(true));
        assert_eq!(doc["web_search"].as_str(), Some("disabled"), "a hosted tool the gateway strips, whatever the setting");
        remove_config(&home, Path::new("/nowhere/chatgpt-models.json")).unwrap();
        assert!(!config_path(&home).exists());
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn the_anchors_this_writer_sets_are_the_documents_toml_slots() {
        // The keys set_leaf touches beyond the template, as dotted paths.
        let anchors = ["model", "model_providers.consus.auth.command", "model_providers.consus.base_url"];
        let p = crate::policy::policy();
        let mut doc_slots: Vec<&str> = p.base("codex-cli").toml_slot_keys.keys().map(String::as_str).collect();
        doc_slots.sort();
        assert_eq!(doc_slots, anchors);
        assert_eq!(p.base("codex-cli").toml_slot_keys["model_providers.consus.base_url"], "endpoint_v1");
    }

    #[test]
    fn picks_by_preference_and_regime() {
        let m = json!([
            { "id": "consus/gpt-5.1:itar" },
            { "id": "consus/gpt-5.6-sol:fedramp-high" },
            { "id": "consus/gpt-4.1:itar" },
        ]);
        assert_eq!(select_model(&m, &Target::default()).as_deref(), Some("gpt-5.1:itar"));
        assert_eq!(select_model(&json!([{ "id": "consus/claude-opus-5:itar" }]), &Target::default()), None);
    }

    #[test]
    fn points_at_the_target_endpoint() {
        let home = std::env::temp_dir().join(format!("consus-launcher-chatgpt-target-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        let t = Target { endpoint: "https://ai-proxy.acme.example".into(), level: "fedramp-high".into(), ..Target::default() };
        write_config(&home, &json!([{ "id": "consus/gpt-5.4:fedramp-high" }]), &t, None, helper()).unwrap();
        let doc: DocumentMut = fs::read_to_string(config_path(&home)).unwrap().parse().unwrap();
        assert_eq!(doc["model_providers"]["consus"]["base_url"].as_str(), Some("https://ai-proxy.acme.example/v1"));
        assert_eq!(doc["model"].as_str(), Some("gpt-5.4:fedramp-high"));
        remove_config(&home, Path::new("/nowhere/chatgpt-models.json")).unwrap();
        assert!(!config_path(&home).exists());
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn a_codex_config_the_launcher_did_not_write_is_left_alone() {
        let home = std::env::temp_dir().join(format!("consus-launcher-chatgpt-theirs-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        fs::create_dir_all(home.join(".codex")).unwrap();
        let theirs = "model = \"gpt-5.4\"\napproval_policy = \"never\"\n\n[features]\napps = true\n";
        fs::write(config_path(&home), theirs).unwrap();
        remove_config(&home, Path::new("/nowhere/chatgpt-models.json")).unwrap();
        assert_eq!(fs::read_to_string(config_path(&home)).unwrap(), theirs);
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn the_launchers_catalog_is_set_and_removed_on_sign_out() {
        let home = std::env::temp_dir().join(format!("consus-launcher-chatgpt-catalog-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        let catalog = home.join("chatgpt-models.json");
        write_config(&home, &json!([{ "id": "consus/gpt-5.4:itar" }]), &Target::default(), Some(&catalog), helper()).unwrap();
        let doc: DocumentMut = fs::read_to_string(config_path(&home)).unwrap().parse().unwrap();
        assert_eq!(doc["model_catalog_json"].as_str(), Some(catalog.to_str().unwrap()));
        remove_config(&home, &catalog).unwrap();
        assert!(!config_path(&home).exists(), "nothing of the user's was in it, so the file goes");
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn the_app_can_ask_the_key_helper_and_sign_out_removes_that() {
        let home = std::env::temp_dir().join(format!("consus-launcher-chatgpt-helper-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        fs::create_dir_all(home.join(".codex")).unwrap();
        fs::write(config_path(&home), "notify = [\"x\"]\n").unwrap();
        write_config(&home, &json!([{ "id": "consus/gpt-5.4:itar" }]), &Target::default(), None, helper()).unwrap();
        let doc: DocumentMut = fs::read_to_string(config_path(&home)).unwrap().parse().unwrap();
        let consus = &doc["model_providers"]["consus"];
        assert_eq!(consus["auth"]["command"].as_str(), Some(helper().to_str().unwrap()));
        assert_eq!(consus["env_http_headers"]["x-api-key"].as_str(), Some("CONSUS_API_KEY"), "the environment route stays");
        remove_config(&home, Path::new("/nowhere/chatgpt-models.json")).unwrap();
        let left = fs::read_to_string(config_path(&home)).unwrap();
        assert!(!left.contains("auth") && !left.contains("consus"), "{left}");
        assert!(left.contains("notify"), "the user's own keys stay");
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn the_order_picks_the_start_model_among_responses_models() {
        let m = json!([{ "id": "consus/gpt-5.6-terra:itar" }, { "id": "consus/gpt-5.6-sol:itar" }, { "id": "consus/gpt-4.1:itar" }]);
        let with = |list: &[&str], default: Option<&str>| Target { models: Some(models::order(list, default)), ..Target::default() };
        assert_eq!(start_model(&m, &Target::default()).as_deref(), Some("gpt-5.6-terra:itar"), "no order: the preference");
        assert_eq!(start_model(&m, &with(&["gpt-5.6-sol"], None)).as_deref(), Some("gpt-5.6-sol:itar"), "the first of the order");
        assert_eq!(start_model(&m, &with(&["gpt-5.6-sol", "gpt-5.6-terra"], Some("gpt-5.6-terra"))).as_deref(), Some("gpt-5.6-terra:itar"));
        assert_eq!(start_model(&m, &with(&["gpt-4.1"], Some("gpt-4.1"))).as_deref(), Some("gpt-5.6-terra:itar"), "not a Responses model");
        assert_eq!(select_model(&m, &with(&["gpt-5.6-sol"], None)).as_deref(), Some("gpt-5.6-terra:itar"), "Pi's and Factory's fallback never reads it");
    }

    #[test]
    fn gpt_6_2_sol_is_a_responses_model() {
        let only = json!([{ "id": "consus/gpt-6.2-sol:itar" }, { "id": "consus/gpt-4.1:itar" }]);
        assert_eq!(select_model(&only, &Target::default()).as_deref(), Some("gpt-6.2-sol:itar"));
        assert_eq!(no_models(&only, &Target::default()), None);
        // Beside the GPT-5.6 models it changes no one's start model unless the org's order says so.
        let m = json!([{ "id": "consus/gpt-6.2-sol:itar" }, { "id": "consus/gpt-5.6-luna:itar" }]);
        assert_eq!(start_model(&m, &Target::default()).as_deref(), Some("gpt-5.6-luna:itar"));
        let t = Target { models: Some(models::order(&["gpt-6.2-sol", "gpt-5.6-luna"], None)), ..Target::default() };
        assert_eq!(start_model(&m, &t).as_deref(), Some("gpt-6.2-sol:itar"));
    }

    #[test]
    fn a_claude_only_list_leaves_chatgpt_as_it_was() {
        let m = json!([{ "id": "consus/gpt-5.6-terra:itar" }, { "id": "consus/gpt-5.6-sol:itar" }, { "id": "consus/claude-opus-5:itar" }]);
        let t = Target { models: Some(models::order(&["claude-opus-5"], Some("claude-opus-5"))), ..Target::default() };
        assert_eq!(start_model(&m, &t), start_model(&m, &Target::default()));
    }
}
