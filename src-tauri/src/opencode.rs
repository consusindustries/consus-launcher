// OpenCode: the launcher's own config folder at ~/.opencode-consus-gateway,
// set through OPENCODE_CONFIG_DIR. Checked against OpenCode 1.19.6 (tag
// v1.19.6) and 2.5.1 (tag v2.5.1, the V2 line, `@opencode/cli`), source
// only for 2.5.1, 2026-12-11. Paths below are 1.19.6's unless marked V2.
//
// V2's background service. V2's TUI by default starts, or reuses, one
// `opencode serve --service` per user, registered in the state folder
// (~/.local/state/opencode/service.json), whatever config folder started it:
// reuse checks the version only (packages/client/src/effect/service.ts:49-127,
// service-probe.ts:22-32). So the tile would attach to a service the person
// started themselves, on their own config and without the gateway, or start
// one detached (service-contender.ts:24-53) that holds CONSUS_API_KEY and
// outlives the Terminal. The launcher writes `service.json` with
// `"disabled": true` into its own folder on every launch, lock or not:
// V2 reads that file from the config folder, which OPENCODE_CONFIG_DIR sets
// (packages/cli/src/services/service-config.ts:51-54 the name, 118-134 the
// path, 186-207 the read; index.ts:162), and with `disabled` the TUI runs a
// private `serve --stdio` child that ends when the TUI's stdin pipe closes
// (services/server-connection.ts:51-53, services/standalone.ts:17-33). The
// same on Windows (path.join; only the service's port differs). 1.19.6 has
// no service and never reads the file.
//
// What OPENCODE_CONFIG_DIR does in V2: it replaces the global folder
// (packages/util/src/global.ts:79, cli/src/index.ts:162), so the person's
// ~/.config/opencode is not read at all. Project config (opencode.json and
// .opencode found walking up from the working folder, with no stop at home:
// core/src/config/discovery.ts:95-102) loads after it and wins on ordinary
// settings; only the provider allowlist, a policy in V2, is evaluated
// earliest-first, so ours holds (core/src/managed-policy.ts:10-43). The
// launcher starts in the empty ~/Consus, as for Claude Code and Codex, and
// leaves project config on as they do; walking up from ~/Consus, V2 also
// reads ~/opencode.json and ~/.opencode as project config. The switch that
// would drop project config is OPENCODE_DISABLE_PROJECT_CONFIG (V2
// server-process.ts:124-126; 1.19.6 config.ts:420).
//
// What OPENCODE_CONFIG_DIR does in 1.19.6: it adds a layer, it does not
// replace the global one. Config is merged in this order, later wins
// (packages/opencode/src/config/config.ts): the user's global
// ~/.config/opencode (412-413), OPENCODE_CONFIG (415), project opencode.json
// files (420-424), .opencode folders and OPENCODE_CONFIG_DIR (438-446),
// OPENCODE_CONFIG_CONTENT (482-489), a signed-in OpenCode console org's
// config (496-527), the managed folder (530-536), and on macOS the MDM plist
// `ai.opencode.managed` (538-547). So the user's own global config is still
// read beneath ours and never written; ours wins over it, and
// enabled_providers = ["consus"] (provider.ts:1496-1497) limits OpenCode to
// the Consus provider whatever else it names. 1.19.6 has no switch that
// skips the global config: a custom agent the person defined there with its
// own `permission` can re-allow web fetch (see Web access below).
//
// Docs checked: the Consus integration guide for OpenCode, including its
//   Enterprise Rollout section, and the Consus portal's managed-config
//   template (frontend/src/lib/deploy/templates/openCode.ts), whose shape
//   this copies: the model rows (entry()), the start and background models
//   (backgroundModel() in deploy/regime.ts). Schema keys we write, in
//   1.19.6: share, autoupdate, enabled_providers, small_model
//   (packages/core/src/v1/config/config.ts:57-77); model fields name,
//   attachment, reasoning, tool_call, modalities, limit, cost
//   (packages/core/src/v1/config/provider.ts); {env:VAR} substitution
//   (packages/opencode/src/config/variable.ts:33-36). There is no
//   OPENCODE_DISABLE_FREE_MODELS in 1.19.6; the free models belong to the
//   `opencode` provider, which enabled_providers leaves out.
//
// Web access (1.19.6). OpenCode's own web tools are `webfetch`, which
// fetches a URL from this machine (packages/opencode/src/tool/webfetch.ts),
// and `websearch`, which asks Exa or Parallel
// (packages/opencode/src/tool/websearch.ts) and is offered only to the
// `opencode` providers or under OPENCODE_ENABLE_EXA, OPENCODE_EXPERIMENTAL or
// OPENCODE_ENABLE_PARALLEL (tool/registry.ts:58-65,293-295), which the
// launch scrubs. Both obey the config's `permission` object
// (packages/core/src/v1/config/permission.ts:29-30: ask, allow or deny).
// A tool denied there for every pattern is not offered to the model at all
// (Permission.disabled, packages/opencode/src/permission/index.ts:204-214,
// applied at session/llm/request.ts:209-214), and the config's rules come
// after each built-in agent's own, so they also win over the explore
// subagent's `webfetch: allow` (agent/agent.ts:138-215). So, as Claude
// Code's permissions.deny: `websearch` is denied always and `webfetch`
// unless the org turns web access on (by_web_access in the policy
// document). The launcher owns those two keys of `permission` and keeps the
// person's others. The same keys and the tool names are unchanged in 2.5.1
// (packages/core/src/v1/config/permission.ts, core/src/tool/plugin/
// webfetch.ts:13, websearch.ts:13). What this does not reach: an agent the
// person defined in their own ~/.config/opencode with its own `permission`
// (agent.ts:293, merged after the config's), and the shell tool, which has
// no sandbox; the managed config and the network edge are the controls.
//
// Network (1.19.6): see the env in policy/launcher-policy.json and
// seed_npm() below. Autoupdate is set by env as well as the file because
// the update check reads only the global config (cli/upgrade.ts:22-23).
// V2 honours OPENCODE_DISABLE_AUTOUPDATE (cli/src/services/updater.ts:608),
// OPENCODE_DISABLE_MODELS_FETCH (cli/src/server-process.ts:120) and
// OPENCODE_DISABLE_FREE_MODELS (core/src/model.ts:144);
// OPENCODE_DISABLE_LSP_DOWNLOAD and OPENCODE_DISABLE_DEFAULT_PLUGINS are
// read nowhere in V2 (no LSP downloads, no config-folder npm install left),
// so they are kept for 1.19.6 only. Both lines fetch tree-sitter grammars
// from github.com / raw.githubusercontent.com the first time the TUI
// highlights a language (packages/tui/src/parsers-config.ts), with no
// switch. OTEL_* is not scrubbed, as for the other tools: V2 exports
// traces only to an OTEL_EXPORTER_OTLP_ENDPOINT the person set themselves
// (cli/src/index.ts:167-175).
//
// The key: the provider's x-api-key is "{env:CONSUS_API_KEY}", as in the
// guide, and the Terminal script fetches it from the keychain helper into
// OpenCode's environment only, as Codex's does. No key is written to disk.
//
// The lock: the portal deploys a machine-wide managed config that users
// cannot override (lock path in policy/launcher-policy.json). When it
// exists the launcher writes no opencode.json at all, only service.json
// (which is not config and which the managed file cannot set); the launch still puts
// CONSUS_API_KEY in the environment, which is harmless when the managed file
// reads the key from {file:~/.consus/api_key} instead.
//
// opencode.json is merged by key: the launcher owns the policy document's
// static keys, its two `permission` keys, provider.consus, and model /
// small_model while they name a Consus model; a model the user picked in OpenCode survives the next
// launch unless the org names a default.
//
// Why a file and not OPENCODE_CONFIG_CONTENT (Ollama's `ollama launch
// opencode` passes its config inline that way): that layer outranks this
// folder (packages/opencode/src/config/config.ts:482), so OpenCode could not keep a
// person's model pick, and the whole JSON would have to cross Terminal's
// AppleScript and sh quoting. The managed config outranks both either way.
//
// Connectors: the org's own MCP servers (custom::Remote) go under the
// top-level `mcp` key of this same file, one entry per server, by
// write_connectors at the end of write_config (custom::launch_step: a failure
// never stops the launch) and at removal (custom::remove_step), merged with
// custom::merge_owned: only names the launcher wrote, recorded under
// "opencode" in connectors.json, each `consus-` + the org's name for it
// (org_name). The entry is 1.x's
// shape, `{type: "remote", url, enabled: true}` (1.19.6
// packages/core/src/v1/config/mcp.ts:45-60), which 2.5.1 also reads: any
// `mcp.<name>` with `type` "remote" is a legacy server, even one named
// "servers" or "timeout", and its camelCase oauth keys are kept
// (V2 core/src/config/normalize.ts:290-327, 340, 872-874). With the org's
// pre-set client ID it adds `oauth: {clientId, callbackPort, redirectUri:
// http://localhost:<port>/mcp/oauth/callback}` (mcp.ts:27-39); without one,
// no `oauth`, so OpenCode registers itself (DCR). The org's app must allow
// that redirect too. 1.x's callback listener binds 127.0.0.1 only
// (mcp/oauth-callback.ts:6), so a `localhost` redirect relies on the browser
// falling back to IPv4. Run on macOS with 1.19.6 and test servers
// (2026-12-21): both kinds sign in, their tools are called, and removal takes
// the servers and tokens. Not run: 2.x, Windows, a real browser.
// Slack: later (its callback port per tool needs the portal's agreement).
//
// OpenCode's MCP access and refresh tokens are inside the launcher's profile:
// 1.x in <XDG_DATA_HOME>/opencode/mcp-auth.json, keyed by server name
// (packages/opencode/src/mcp/auth.ts:37; XDG_DATA_HOME is xdg_dirs()); the
// launcher drops its names from that file when it stops writing them, at
// sign out and when the org turns OpenCode off, and a sign-in made for
// another address before it writes a new one. 2.x keeps them in the
// `credential` table of OPENCODE_DB (db_path(); V2 cli/src/database-path.ts,
// core/src/credential/sql.ts:5), row integration_id "mcp_" + the first 16 hex
// of sha1(name NUL url) (core/src/mcp/index.ts:599-605). The launcher does not
// delete them (no SQLite, by the Launcher's choice): the 2.x connectors' OAuth
// access tokens and refresh tokens stay in that table, in the launcher's
// OpenCode profile folder, after sign out, and are used again only if a
// server of the same name and URL comes back. Deleting the profile folder
// (the README's uninstall step "Optional, everything else") removes them. `opencode mcp logout <name>`
// cannot reach them once the server is gone from the config (it resolves the
// name through the server list: cli/src/commands/handlers/mcp/resolve.ts);
// deleting the profile's opencode.db does. 2.x serves its callback on the
// redirectUri's path (core/src/mcp/oauth.ts:572-578), so one entry fits both.

use serde_json::{json, Map, Value};
use std::fs;
use std::path::{Path, PathBuf};

use crate::claude_code::read_object;
use crate::custom::{self, Remote};
use crate::models::{self, Target};
use crate::pi::{by_maker, write_object};

pub const PROFILE_DIR: &str = ".opencode-consus-gateway";
const PROVIDER: &str = "consus";
/// OpenCode's id in connectors.json's `tools` (custom::Record).
const TOOL_ID: &str = "opencode";

/// The cheap model OpenCode uses for titles and summaries, first found
/// wins: the portal's BACKGROUND_PREFERENCE (deploy/regime.ts). Sonnet 5 is
/// left out there on purpose (no structured outputs at the gateway).
const BACKGROUND_PREFERENCE: [&str; 8] = [
    "claude-haiku-4-5",
    "claude-sonnet-4-5",
    "claude-sonnet-4-6",
    "gpt-5.6-luna",
    "gemini-3-8-flash",
    "gemini-3-5-flash",
    "gemini-3-flash",
    "gpt-4.1-mini",
];

/// The launcher's own OpenCode database, set through OPENCODE_DB (read by
/// 1.19.6 at packages/core/src/database/database.ts:44-46, and by 2.5.1).
/// Without it OpenCode uses ~/.local/share/opencode/opencode.db, shared by
/// every OpenCode on the Mac: a V2 install (the desktop app) migrates that
/// file to a schema V1 refuses ("Database is not empty and has no session
/// table"), and the tile's history would mix with the person's own.
pub fn db_path(home: &Path) -> PathBuf {
    profile_dir(home).join("opencode.db")
}

/// The tile's own XDG state and data folders. OpenCode keeps its global
/// files under XDG roots only (V2: packages/util/src/global-roots.ts; V1:
/// packages/core/src/global.ts), with no OpenCode switch for them. State
/// holds the TUI's prompt history (prompt-history.jsonl, every prompt typed)
/// and its tabs; data holds logs, V1's auth.json and its repos. Without these,
/// the tile's prompts and logs went to ~/.local/state/opencode and
/// ~/.local/share/opencode, mixed with the person's own OpenCode (seen in the
/// V2 2.5.1 VM run, 2026-12-11). Config (OPENCODE_CONFIG_DIR) and cache
/// (where V1 keeps ripgrep) are left alone. Commands the agent runs inherit
/// both, so a tool that follows XDG on macOS sees the profile's folders.
pub fn xdg_dirs(home: &Path) -> [(&'static str, PathBuf); 2] {
    [("XDG_STATE_HOME", profile_dir(home).join("state")), ("XDG_DATA_HOME", profile_dir(home).join("data"))]
}

pub fn profile_dir(home: &Path) -> PathBuf {
    home.join(PROFILE_DIR)
}

fn config_path(home: &Path) -> PathBuf {
    profile_dir(home).join("opencode.json")
}

/// V2's service settings, read from the config folder (see the header).
fn service_path(home: &Path) -> PathBuf {
    profile_dir(home).join("service.json")
}

/// Turns V2's shared background service off for the launcher's folder:
/// `"disabled": true` in service.json, the person's other keys kept (V2's
/// `opencode service set` writes the same file). 1.19.6 ignores it.
fn write_service(home: &Path) -> Result<(), String> {
    fs::create_dir_all(profile_dir(home)).map_err(|e| e.to_string())?;
    let path = service_path(home);
    let mut doc = read_object(&path)?;
    if doc.get("disabled") == Some(&json!(true)) {
        return Ok(());
    }
    doc.insert("disabled".into(), json!(true));
    write_object(&path, doc)
}

/// Takes the launcher's `disabled` out of service.json, and the file with it
/// when nothing else is left.
fn remove_service(home: &Path) -> Result<(), String> {
    let path = service_path(home);
    if !path.exists() {
        return Ok(());
    }
    let mut doc = read_object(&path)?;
    if doc.remove("disabled").is_none() {
        return Ok(());
    }
    if doc.is_empty() {
        return fs::remove_file(&path).map_err(|e| format!("{}: {e}", path.display()));
    }
    write_object(&path, doc)
}

fn no_models_message(t: &Target) -> String {
    format!("No {} models for OpenCode are available to this key.", t.tag())
}

/// Why OpenCode cannot be set up with this key, if it cannot.
pub fn no_models(models_json: &Value, t: &Target) -> Option<String> {
    models::at_level(models_json, t).is_empty().then(|| no_models_message(t))
}

/// The portal's entry(), plus the guide's cost block from the gateway's
/// pricing.
fn entry(models_json: &Value, id: &str, d: &models::Detail, t: &Target) -> Value {
    let pdf = models::row(models_json, id)
        .and_then(|r| r["input_modalities"].as_array())
        .is_some_and(|a| a.iter().any(|m| m == "pdf"));
    let mut input = vec!["text"];
    if d.image {
        input.push("image");
    }
    if pdf {
        input.push("pdf");
    }
    json!({
        "name": format!("{} ({})", d.name, t.tag()),
        // Without `attachment` OpenCode rejects images client-side.
        "attachment": d.image,
        "reasoning": !d.efforts.is_empty(),
        "tool_call": true,
        "modalities": { "input": input, "output": ["text"] },
        "limit": { "context": d.context, "output": d.max_output },
        "cost": { "input": d.pricing[0], "output": d.pricing[1], "cache_read": d.pricing[2] },
    })
}

/// The guide's provider block, with one entry per model in `list`.
fn provider(models_json: &Value, list: &[(String, models::Detail)], t: &Target) -> Value {
    let rows: Map<String, Value> = list.iter().map(|(id, d)| (id.clone(), entry(models_json, id, d, t))).collect();
    json!({
        "npm": "@ai-sdk/openai-compatible",
        "name": "Consus Gateway",
        "options": {
            "baseURL": t.v1(),
            "headers": { "x-api-key": "{env:CONSUS_API_KEY}" },
        },
        "models": rows,
    })
}

/// The portal's backgroundModel(): the first of the preference the key has,
/// else the first model that is not Sonnet 5, else the first.
fn background(list: &[(String, models::Detail)]) -> String {
    BACKGROUND_PREFERENCE
        .iter()
        .find_map(|b| list.iter().find(|(id, _)| models::base_id(id) == *b))
        .or_else(|| list.iter().find(|(id, _)| models::base_id(id) != "claude-sonnet-5"))
        .unwrap_or(&list[0])
        .0
        .clone()
}

/// A "consus/<id>" value naming one of `ids`.
fn consus_model<'a>(v: Option<&'a Value>, ids: &[String]) -> Option<&'a str> {
    let id = v?.as_str()?.strip_prefix("consus/")?;
    ids.iter().any(|i| i == id).then_some(id)
}

/// Replaces the launcher's keys in `permission` with `ours`, keeping every
/// other rule. A bare action ("allow") is OpenCode's short form of
/// { "*": action }; OpenCode lets the last matching key win, and the
/// launcher's keys come after "*".
fn set_permission(doc: &mut Map<String, Value>, ours: Map<String, Value>) -> Result<(), String> {
    let mut rules = permission_rules(doc)?;
    for k in crate::policy::policy().opencode_owned_permissions() {
        rules.remove(&k);
    }
    rules.extend(ours);
    put_permission_rules(doc, rules);
    Ok(())
}

fn permission_rules(doc: &Map<String, Value>) -> Result<Map<String, Value>, String> {
    match doc.get("permission") {
        None => Ok(Map::new()),
        Some(Value::Object(o)) => Ok(o.clone()),
        Some(Value::String(action)) => Ok(Map::from_iter([("*".to_string(), json!(action))])),
        Some(_) => Err("'permission' is not an object".into()),
    }
}

fn put_permission_rules(doc: &mut Map<String, Value>, rules: Map<String, Value>) {
    if rules.is_empty() {
        doc.remove("permission");
    } else {
        doc.insert("permission".into(), Value::Object(rules));
    }
}

/// The rule for every tool of one server. OpenCode names an MCP tool
/// <server>_<tool> and asks under that name, in 1.x (mcp/catalog.ts:119,
/// session/tools.ts:408, and tool/code-mode.ts:147 for its scripts) and in
/// 2.x (V2 core/src/tool/mcp.ts:30, 105, scripts included).
fn ask_rule(server: &str) -> String {
    format!("{server}_*")
}

/// Sets "ask" for each server in `now` and drops the rules of the ones in
/// `owned` that went, so the person agrees before an org connector's tool
/// runs (decision:connector-tools-ask-first); without a rule OpenCode runs
/// them all. A "deny" there is the person's own and stays: it is stricter.
/// The file's keys are sorted and OpenCode takes the last rule that
/// matches: "*" sorts before every server name, so it never undoes these,
/// while the person's rule for one named tool comes after and wins.
fn set_ask_rules(doc: &mut Map<String, Value>, owned: &[String], now: &[String]) -> Result<(), String> {
    let mut rules = permission_rules(doc)?;
    let deny = json!("deny");
    for name in owned.iter().filter(|n| !now.contains(n)) {
        if rules.get(&ask_rule(name)) != Some(&deny) {
            rules.remove(&ask_rule(name));
        }
    }
    for name in now {
        if rules.get(&ask_rule(name)) != Some(&deny) {
            rules.insert(ask_rule(name), json!("ask"));
        }
    }
    put_permission_rules(doc, rules);
    Ok(())
}

/// The name an org connector gets in OpenCode. 1.x reads the launcher's file
/// over the person's own ~/.config/opencode and merges two servers of one
/// name field by field, so under a shared name the person's headers and
/// client secret would go to the org's address (run with 1.19.6). The prefix
/// keeps the two apart, and the person's own keeps working beside it.
fn org_name(name: &str) -> String {
    format!("consus-{name}")
}

/// One server's entry under `mcp` (see Connectors in the header).
fn mcp_entry(r: &Remote) -> Value {
    let mut e = json!({ "type": "remote", "url": r.url, "enabled": true });
    if let Some(id) = &r.client_id {
        let mut oauth = Map::from_iter([("clientId".to_string(), json!(id))]);
        // A client ID without a port: OpenCode's default port and redirect.
        if let Some(port) = r.callback_port {
            oauth.insert("callbackPort".into(), json!(port));
            oauth.insert("redirectUri".into(), json!(format!("http://localhost:{port}/mcp/oauth/callback")));
        }
        e["oauth"] = Value::Object(oauth);
    }
    e
}

/// The org's own connectors in OpenCode, the same step in every tool
/// (decision:launcher-connector-writers-uniform): makes `mcp` in the
/// launcher's opencode.json hold exactly `remotes` among the names the
/// launcher owns (org_name), leaves the person's own servers, and records
/// those names under "opencode". Each comes with a rule that asks before its tools run
/// (set_ask_rules). An empty list removes them (sign out, tool off). The
/// file is written first and the names recorded after, under the record's
/// lock; a server that goes also loses its 1.x tokens (forget_tokens) before
/// its name is forgotten, so a failure is retried at the next run. A file
/// that does not parse, or whose `mcp` is not an object, is left as it is,
/// and so are the recorded names. Nothing is created when there is nothing
/// to write or remove; `mcp` goes when nothing is left in it. Before a new
/// address is written, the sign-in kept for the old one goes
/// (forget_moved); if it cannot, the file keeps the old address.
fn write_connectors(home: &Path, remotes: &[Remote], record: &Path) -> Result<(), String> {
    custom::update(record, |r| {
        let owned = r.tools.get(TOOL_ID).cloned().unwrap_or_default();
        if remotes.is_empty() && owned.is_empty() {
            return Ok(());
        }
        let path = config_path(home);
        let mut doc = read_object(&path)?;
        let before = doc.clone();
        let mut servers = match doc.remove("mcp") {
            None => Map::new(),
            Some(Value::Object(o)) => o,
            Some(_) => return Err(format!("{}: 'mcp' is not an object", path.display())),
        };
        let now = custom::merge_owned(&mut servers, &owned, remotes.iter().map(|r| (org_name(&r.name), mcp_entry(r))).collect());
        forget_moved(home, &remotes.iter().map(|r| (org_name(&r.name), r.url.as_str())).filter(|(n, _)| now.contains(n)).collect::<Vec<_>>())?;
        if !servers.is_empty() {
            doc.insert("mcp".into(), Value::Object(servers));
        }
        set_ask_rules(&mut doc, &owned, &now)?;
        if doc != before {
            fs::create_dir_all(profile_dir(home)).map_err(|e| e.to_string())?;
            write_object(&path, doc)?;
        }
        let gone: Vec<String> = owned.into_iter().filter(|n| !now.contains(n)).collect();
        forget_tokens(home, &gone)?;
        if now.is_empty() {
            r.tools.remove(TOOL_ID);
        } else {
            r.tools.insert(TOOL_ID.into(), now);
        }
        Ok(())
    })?
}

/// 1.x's MCP token file in the launcher's profile (see the header).
fn mcp_auth_path(home: &Path) -> PathBuf {
    profile_dir(home).join("data").join("opencode").join("mcp-auth.json")
}

/// Drops `names` from 1.x's mcp-auth.json (their access and refresh tokens,
/// client registration and pending sign-in), keeping every other entry; the
/// file goes when nothing is left. Written 0600, as OpenCode writes it.
fn forget_tokens(home: &Path, names: &[String]) -> Result<(), String> {
    forget_where(home, |name, _| names.iter().any(|n| n == name))
}

/// Drops the sign-in of each of `servers` (name, address) that was made for
/// another address. OpenCode notes the address with each sign-in
/// (`serverUrl`), but registering at a new one replaces only the note
/// (mcp/auth.ts:113-119), so the old server's refresh token would then go to
/// the new server. A sign-in still under way, with no address yet, stays.
fn forget_moved(home: &Path, servers: &[(String, &str)]) -> Result<(), String> {
    forget_where(home, |name, entry| {
        let Some((_, url)) = servers.iter().find(|(n, _)| n == name) else {
            return false;
        };
        match entry.get("serverUrl").and_then(Value::as_str) {
            Some(made_for) => made_for != *url,
            None => entry.get("tokens").is_some() || entry.get("clientInfo").is_some(),
        }
    })
}

fn forget_where(home: &Path, gone: impl Fn(&str, &Value) -> bool) -> Result<(), String> {
    let path = mcp_auth_path(home);
    if !path.exists() {
        return Ok(());
    }
    // OpenCode reads a file it cannot parse as empty (mcp/auth.ts:65-69); so
    // does this, and leaves it alone rather than failing the launch.
    let Ok(mut doc) = read_object(&path) else {
        return Ok(());
    };
    let before = doc.len();
    doc.retain(|k, v| !gone(k, v));
    if doc.len() == before {
        return Ok(());
    }
    if doc.is_empty() {
        return fs::remove_file(&path).map_err(|e| format!("{}: {e}", path.display()));
    }
    write_private(&path, doc)
}

/// write_object, but the file is readable by its owner only.
fn write_private(path: &Path, doc: Map<String, Value>) -> Result<(), String> {
    use std::io::Write;
    let text = serde_json::to_string_pretty(&Value::Object(doc)).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("json.tmp");
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
    opts.open(&tmp)
        .and_then(|mut f| f.write_all((text + "\n").as_bytes()))
        .and_then(|_| fs::rename(&tmp, path))
        .map_err(|e| {
            let _ = fs::remove_file(&tmp);
            format!("{}: {e}", path.display())
        })
}

/// Writes service.json (always: V2's private server), then the launcher's
/// keys into opencode.json, unless the organization's managed config
/// (`lock`) exists: then no opencode.json is written and this returns false.
pub fn write_config(home: &Path, lock: &Path, models_json: &Value, t: &Target) -> Result<bool, String> {
    write_service(home)?;
    if lock.exists() {
        return Ok(false);
    }
    let own = by_maker(models_json, t);
    if own.is_empty() {
        return Err(no_models_message(t));
    }
    let list = models::ordered(own, t.models.as_ref());
    let ids: Vec<String> = list.iter().map(|(id, _)| id.clone()).collect();
    let named = models::named(&list, t.models.as_ref()).map(|(id, _)| id.clone());

    fs::create_dir_all(profile_dir(home)).map_err(|e| e.to_string())?;
    let path = config_path(home);
    let mut doc = read_object(&path)?;

    doc.insert("$schema".into(), json!("https://opencode.ai/config.json"));
    let policy = crate::policy::policy();
    for (k, v) in policy.opencode_static() {
        doc.insert(k, v);
    }
    set_permission(&mut doc, policy.opencode_permission(t.web_access)).map_err(|e| format!("{}: {e}", path.display()))?;
    doc.entry("provider")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or_else(|| format!("{}: 'provider' is not an object", path.display()))?
        .insert(PROVIDER.into(), provider(models_json, &list, t));

    // The org's named default replaces the person's pick; with none, a pick
    // of theirs that is still a Consus model stays. Else Pi's rule.
    let keep = named.is_none() && consus_model(doc.get("model"), &ids).is_some();
    if !keep {
        let default = named
            .or_else(|| models::start(&list, t.models.as_ref()).map(|(id, _)| id.clone()))
            .or_else(|| models::claude_models(models_json, t).into_iter().map(|m| m.id).find(|id| ids.contains(id)))
            .or_else(|| crate::chatgpt::select_model(models_json, t).filter(|id| ids.contains(id)))
            .unwrap_or_else(|| ids[0].clone());
        doc.insert("model".into(), json!(format!("{PROVIDER}/{default}")));
    }
    if consus_model(doc.get("small_model"), &ids).is_none() {
        doc.insert("small_model".into(), json!(format!("{PROVIDER}/{}", background(&list))));
    }
    write_object(&path, doc)?;
    seed_npm(&profile_dir(home))?;
    // The org's servers, in the same file (decision:launcher-connector-
    // writers-uniform): a failure never stops the launch; the tile says so.
    custom::launch_step(TOOL_ID, |record| write_connectors(home, &Remote::all(&t.custom), record));
    Ok(true)
}

/// OpenCode 1.19.6 installs `@opencode-ai/plugin` from the npm registry
/// into every config folder it reads, ours included, unless that folder
/// already has `node_modules` and a package-lock.json listing the package
/// (packages/opencode/src/config/config.ts:450-458, packages/core/src/npm.ts:147-195).
/// The package only serves local plugins, which the launcher does not use,
/// so an empty `node_modules` and a lock naming it keep that run offline.
/// A folder OpenCode already filled is left alone.
fn seed_npm(dir: &Path) -> Result<(), String> {
    let modules = dir.join("node_modules");
    if modules.exists() {
        return Ok(());
    }
    fs::create_dir_all(&modules).map_err(|e| e.to_string())?;
    let lock = json!({ "lockfileVersion": 3, "packages": { "": { "dependencies": { "@opencode-ai/plugin": "*" } } } });
    fs::write(dir.join("package-lock.json"), lock.to_string()).map_err(|e| e.to_string())
}

/// Removes the launcher's provider, a Consus model or small model, the
/// provider allowlist it set, its permission keys, its MCP servers and their
/// 1.x tokens, and its key in service.json; leaves everything else,
/// including the profile directory and the user's other keys and servers.
pub fn remove_config(home: &Path) -> Result<(), String> {
    let servers = custom::remove_step(|record| write_connectors(home, &[], record));
    servers.and(remove_service(home)).and(remove_opencode_json(home))
}

fn remove_opencode_json(home: &Path) -> Result<(), String> {
    let path = config_path(home);
    if !path.exists() {
        return Ok(());
    }
    let mut doc = read_object(&path)?;
    let mut changed = doc.get_mut("provider").and_then(Value::as_object_mut).and_then(|p| p.remove(PROVIDER)).is_some();
    for k in ["model", "small_model"] {
        if doc.get(k).and_then(Value::as_str).is_some_and(|m| m.starts_with("consus/")) {
            doc.remove(k);
            changed = true;
        }
    }
    if doc.get("enabled_providers") == Some(&json!([PROVIDER])) {
        doc.remove("enabled_providers");
        changed = true;
    }
    let owned = crate::policy::policy().opencode_owned_permissions();
    if doc.get("permission").and_then(Value::as_object).is_some_and(|p| owned.iter().any(|k| p.contains_key(k))) {
        set_permission(&mut doc, Map::new())?;
        changed = true;
    }
    if changed {
        write_object(&path, doc)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const MODELS: &str = r#"[
        { "id": "consus/claude-opus-5:itar" },
        { "id": "consus/claude-opus-5-5:itar", "input_modalities": ["text", "image", "pdf"] },
        { "id": "consus/claude-haiku-4-5:itar" },
        { "id": "consus/gpt-5.4:itar" },
        { "id": "consus/gemini-3-flash:il4" }
    ]"#;

    fn temp_home(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("consus-launcher-opencode-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn no_lock(home: &Path) -> PathBuf {
        home.join("no-managed-opencode.json")
    }

    fn read(p: &Path) -> Value {
        serde_json::from_str(&fs::read_to_string(p).unwrap()).unwrap()
    }

    fn write(home: &Path, models: &Value, t: &Target) -> Result<bool, String> {
        write_config(home, &no_lock(home), models, t)
    }

    #[test]
    fn writes_the_guide_block_trimmed_to_the_key() {
        let home = temp_home("write");
        assert!(write(&home, &serde_json::from_str(MODELS).unwrap(), &Target::default()).unwrap());
        let doc = read(&config_path(&home));
        assert_eq!(doc["$schema"], "https://opencode.ai/config.json");
        assert_eq!(doc["enabled_providers"], json!(["consus"]));
        assert_eq!(doc["share"], "disabled");
        assert_eq!(doc["autoupdate"], false);
        let dir = profile_dir(&home);
        assert!(dir.join("node_modules").is_dir(), "seeded so OpenCode skips its npm install");
        assert_eq!(read(&dir.join("package-lock.json"))["packages"][""]["dependencies"]["@opencode-ai/plugin"], "*");
        let p = &doc["provider"]["consus"];
        assert_eq!(p["npm"], "@ai-sdk/openai-compatible");
        assert_eq!(p["options"]["baseURL"], "https://api.consus.io/v1");
        assert_eq!(p["options"]["headers"]["x-api-key"], "{env:CONSUS_API_KEY}", "the key comes from the environment, never the file");
        let mut ids: Vec<&String> = p["models"].as_object().unwrap().keys().collect();
        ids.sort();
        assert_eq!(ids, ["claude-haiku-4-5:itar", "claude-opus-5-5:itar", "claude-opus-5:itar", "gpt-5.4:itar"]);
        let opus = &p["models"]["claude-opus-5-5:itar"];
        assert_eq!(opus["modalities"]["input"], json!(["text", "image", "pdf"]));
        assert_eq!(opus["attachment"], true);
        assert_eq!(opus["tool_call"], true);
        assert_eq!(p["models"]["gpt-5.4:itar"]["attachment"], false);
        assert_eq!(doc["model"], "consus/claude-opus-5-5:itar");
        assert_eq!(doc["small_model"], "consus/claude-haiku-4-5:itar");
        assert_eq!(doc["permission"], json!({ "webfetch": "deny", "websearch": "deny" }), "closed by default");
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn web_fetch_follows_web_access_and_web_search_stays_denied() {
        let home = temp_home("web");
        let models: Value = serde_json::from_str(MODELS).unwrap();
        let on = Target { web_access: true, ..Target::default() };
        fs::create_dir_all(profile_dir(&home)).unwrap();
        fs::write(config_path(&home), r#"{ "permission": { "*": "ask", "bash": { "git push *": "deny" }, "webfetch": "allow" } }"#).unwrap();
        write(&home, &models, &Target::default()).unwrap();
        let off = read(&config_path(&home))["permission"].clone();
        assert_eq!(off, json!({ "*": "ask", "bash": { "git push *": "deny" }, "webfetch": "deny", "websearch": "deny" }), "the person's other rules stay");
        // OpenCode lets the last matching key win: ours come after "*".
        let keys: Vec<&String> = off.as_object().unwrap().keys().collect();
        assert!(keys.iter().position(|k| *k == "*") < keys.iter().position(|k| *k == "webfetch"));

        // The org turns web access on, then off again: no stale key either way.
        write(&home, &models, &on).unwrap();
        assert_eq!(read(&config_path(&home))["permission"], json!({ "*": "ask", "bash": { "git push *": "deny" }, "websearch": "deny" }));
        write(&home, &models, &Target::default()).unwrap();
        assert_eq!(read(&config_path(&home))["permission"], off);

        remove_config(&home).unwrap();
        assert_eq!(read(&config_path(&home))["permission"], json!({ "*": "ask", "bash": { "git push *": "deny" } }));

        // OpenCode's short form, one action for everything, keeps its meaning.
        fs::write(config_path(&home), r#"{ "permission": "ask" }"#).unwrap();
        write(&home, &models, &on).unwrap();
        assert_eq!(read(&config_path(&home))["permission"], json!({ "*": "ask", "websearch": "deny" }));
        // Only the launcher's keys: nothing is left behind at sign out.
        fs::write(config_path(&home), "{}").unwrap();
        write(&home, &models, &Target::default()).unwrap();
        remove_config(&home).unwrap();
        assert!(read(&config_path(&home)).get("permission").is_none());
        // A permission value OpenCode's schema rejects changes nothing.
        fs::write(config_path(&home), r#"{ "permission": [] }"#).unwrap();
        assert!(write(&home, &models, &Target::default()).unwrap_err().contains("'permission' is not an object"));
        assert_eq!(fs::read_to_string(config_path(&home)).unwrap(), r#"{ "permission": [] }"#);
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn keeps_other_keys_and_the_users_model_pick() {
        let home = temp_home("merge");
        fs::create_dir_all(profile_dir(&home)).unwrap();
        fs::write(
            config_path(&home),
            r#"{ "theme": "tokyonight", "provider": { "local": { "npm": "x" } }, "model": "consus/gpt-5.4:itar", "mcp": { "a": { "type": "local" } } }"#,
        )
        .unwrap();
        write(&home, &serde_json::from_str(MODELS).unwrap(), &Target::default()).unwrap();
        let doc = read(&config_path(&home));
        assert_eq!(doc["theme"], "tokyonight");
        assert_eq!(doc["provider"]["local"]["npm"], "x");
        assert_eq!(doc["mcp"]["a"]["type"], "local");
        assert_eq!(doc["model"], "consus/gpt-5.4:itar", "the person's pick stays");

        remove_config(&home).unwrap();
        let doc = read(&config_path(&home));
        assert!(doc["provider"].get("consus").is_none());
        assert_eq!(doc["provider"]["local"]["npm"], "x");
        assert!(doc.get("model").is_none() && doc.get("small_model").is_none() && doc.get("enabled_providers").is_none());
        assert_eq!(doc["theme"], "tokyonight");
        assert!(profile_dir(&home).exists());
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn an_unreadable_file_changes_nothing() {
        let home = temp_home("unreadable");
        fs::create_dir_all(profile_dir(&home)).unwrap();
        let bad: &[u8] = b"{ \"theme\": \"dark\xff\" }";
        fs::write(config_path(&home), bad).unwrap();
        assert!(write(&home, &serde_json::from_str(MODELS).unwrap(), &Target::default()).is_err());
        assert!(remove_config(&home).is_err());
        assert_eq!(fs::read(config_path(&home)).unwrap(), bad);
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn no_models_is_an_error() {
        let home = temp_home("empty");
        let err = write(&home, &json!([{ "id": "consus/gemini-3-flash:il4" }]), &Target::default()).unwrap_err();
        assert!(err.contains("No ITAR models for OpenCode"), "{err}");
        assert!(!config_path(&home).exists());
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn follows_the_target_level_and_endpoint() {
        let home = temp_home("target");
        let t = Target { endpoint: "https://ai-proxy.acme.example".into(), level: "fedramp-high".into(), ..Target::default() };
        let models = json!([
            { "id": "consus/claude-opus-5-5:fedramp-high", "display_name": "Claude Opus 5.5" },
            { "id": "consus/claude-opus-5-5:itar", "display_name": "Claude Opus 5.5" }
        ]);
        write(&home, &models, &t).unwrap();
        let doc = read(&config_path(&home));
        let p = &doc["provider"]["consus"];
        assert_eq!(p["options"]["baseURL"], "https://ai-proxy.acme.example/v1");
        assert_eq!(p["models"].as_object().unwrap().len(), 1);
        assert_eq!(p["models"]["claude-opus-5-5:fedramp-high"]["name"], "Claude Opus 5.5 (FedRAMP High)");
        assert_eq!(doc["model"], "consus/claude-opus-5-5:fedramp-high");
        assert_eq!(doc["small_model"], "consus/claude-opus-5-5:fedramp-high", "no preferred background model: the first");
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn a_named_default_replaces_the_pick() {
        let home = temp_home("order");
        fs::create_dir_all(profile_dir(&home)).unwrap();
        fs::write(config_path(&home), r#"{ "model": "consus/gpt-5.4:itar" }"#).unwrap();
        let m: Value = serde_json::from_str(MODELS).unwrap();
        let named = Target { models: Some(models::order(&["gpt-5.4", "claude-opus-5"], Some("claude-opus-5"))), ..Target::default() };
        write(&home, &m, &named).unwrap();
        assert_eq!(read(&config_path(&home))["model"], "consus/claude-opus-5:itar");
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn under_the_managed_lock_only_the_service_switch_is_written() {
        let home = temp_home("locked");
        let lock = home.join("managed-opencode.json");
        fs::write(&lock, "{}").unwrap();
        assert!(!write_config(&home, &lock, &serde_json::from_str(MODELS).unwrap(), &Target::default()).unwrap());
        assert!(!config_path(&home).exists(), "no opencode.json");
        assert!(!profile_dir(&home).join("node_modules").exists());
        assert_eq!(read(&service_path(&home)), json!({ "disabled": true }), "V2's shared service stays off under the lock too");
        let _ = fs::remove_dir_all(&home);
    }

    fn org(servers: &[(&str, Value)]) -> Target {
        let custom = servers
            .iter()
            .map(|(n, b)| models::CustomServer { name: (*n).into(), claude_code: Some(b.clone()), claude_desktop: None })
            .collect();
        Target { custom, ..Target::default() }
    }

    /// A launch: the config, then the connector step launch_step runs.
    fn connect(home: &Path, record: &Path, t: &Target) -> Result<bool, String> {
        let written = write(home, &serde_json::from_str(MODELS).unwrap(), t)?;
        write_connectors(home, &Remote::all(&t.custom), record)?;
        Ok(written)
    }

    /// A removal: the connector step remove_step runs, then the rest.
    fn sign_out(home: &Path, record: &Path) -> Result<(), String> {
        write_connectors(home, &[], record).and(remove_config(home))
    }

    fn recorded(record: &Path) -> Option<Vec<String>> {
        custom::Record::load(record).tools.get(TOOL_ID).cloned()
    }

    #[test]
    fn renders_each_server_in_the_1x_shape() {
        let dcr = Remote { name: "docs".into(), url: "https://d.example/mcp".into(), client_id: None, callback_port: None };
        assert_eq!(mcp_entry(&dcr), json!({ "type": "remote", "url": "https://d.example/mcp", "enabled": true }), "no oauth: OpenCode registers itself");
        let preset = Remote { client_id: Some("abc".into()), callback_port: Some(3119), ..dcr.clone() };
        assert_eq!(
            mcp_entry(&preset)["oauth"],
            json!({ "clientId": "abc", "callbackPort": 3119, "redirectUri": "http://localhost:3119/mcp/oauth/callback" })
        );
        let no_port = Remote { client_id: Some("abc".into()), ..dcr };
        assert_eq!(mcp_entry(&no_port)["oauth"], json!({ "clientId": "abc" }), "no port invented");
    }

    #[test]
    fn connectors_merge_with_the_persons_own_and_go_when_the_org_drops_them() {
        let home = temp_home("mcp");
        let record = home.join("connectors.json");
        fs::create_dir_all(profile_dir(&home)).unwrap();
        fs::write(config_path(&home), r#"{ "mcp": { "mine": { "type": "local", "command": ["x"] }, "docs": { "type": "remote", "url": "https://person.example" }, "consus-wiki": { "type": "remote", "url": "https://person.example" } } }"#).unwrap();
        let t = org(&[
            ("issues", json!({ "type": "http", "url": "https://i.example/mcp", "oauth": { "clientId": "abc", "callbackPort": 3119 } })),
            ("docs", json!({ "type": "http", "url": "https://d.example/mcp" })),
            ("servers", json!({ "type": "http", "url": "https://s.example/mcp" })),
            ("wiki", json!({ "type": "http", "url": "https://w.example/mcp" })),
        ]);
        assert!(connect(&home, &record, &t).unwrap());
        let mcp = read(&config_path(&home))["mcp"].clone();
        assert_eq!(mcp["mine"]["type"], "local");
        assert_eq!(mcp["docs"]["url"], "https://person.example", "the person's own server stays as it is");
        assert_eq!(mcp["consus-docs"], json!({ "type": "remote", "url": "https://d.example/mcp", "enabled": true }), "the org's goes beside it, under a name of its own");
        assert_eq!(mcp["consus-wiki"]["url"], "https://person.example", "a name already in the file is not taken");
        assert_eq!(mcp["consus-issues"]["oauth"]["clientId"], "abc");
        assert_eq!(mcp["consus-servers"]["type"], "remote");
        assert_eq!(recorded(&record), Some(["consus-issues", "consus-docs", "consus-servers"].map(String::from).to_vec()));

        // 1.x signed in to both; the org drops one, then lists none.
        let auth = mcp_auth_path(&home);
        fs::create_dir_all(auth.parent().unwrap()).unwrap();
        fs::write(&auth, r#"{ "consus-issues": { "tokens": { "accessToken": "a" }, "serverUrl": "https://i.example/mcp" }, "consus-servers": {}, "mine": {}, "issues": {} }"#).unwrap();
        connect(&home, &record, &org(&[("issues", json!({ "type": "http", "url": "https://i.example/mcp" }))])).unwrap();
        let mcp = read(&config_path(&home))["mcp"].clone();
        assert!(mcp.get("consus-servers").is_none());
        assert!(mcp["consus-issues"].get("oauth").is_none(), "the client ID went with the org's change");
        assert_eq!(read(&auth), json!({ "consus-issues": { "tokens": { "accessToken": "a" }, "serverUrl": "https://i.example/mcp" }, "mine": {}, "issues": {} }), "the dropped server's tokens go, the person's stay");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&auth).unwrap().permissions().mode() & 0o777, 0o600);
        }
        connect(&home, &record, &Target::default()).unwrap();
        assert_eq!(read(&config_path(&home))["mcp"].as_object().unwrap().keys().collect::<Vec<_>>(), ["consus-wiki", "docs", "mine"]);
        assert_eq!(recorded(&record), None);
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn sign_out_removes_the_servers_and_their_1x_tokens() {
        let home = temp_home("mcp-out");
        let record = home.join("connectors.json");
        connect(&home, &record, &org(&[("issues", json!({ "type": "http", "url": "https://i.example/mcp" }))])).unwrap();
        let auth = mcp_auth_path(&home);
        fs::create_dir_all(auth.parent().unwrap()).unwrap();
        fs::write(&auth, r#"{ "consus-issues": { "tokens": { "accessToken": "a", "refreshToken": "r" } } }"#).unwrap();
        sign_out(&home, &record).unwrap();
        assert!(read(&config_path(&home)).get("mcp").is_none(), "only the launcher's server was there");
        assert!(!auth.exists(), "only its tokens were there");
        assert_eq!(recorded(&record), None);

        // A person's own server and tokens stay.
        connect(&home, &record, &org(&[("issues", json!({ "type": "http", "url": "https://i.example/mcp" }))])).unwrap();
        let mut doc = read(&config_path(&home));
        doc["mcp"]["mine"] = json!({ "type": "local", "command": ["x"] });
        fs::write(config_path(&home), doc.to_string()).unwrap();
        fs::write(&auth, r#"{ "consus-issues": {}, "mine": { "tokens": { "accessToken": "m" } } }"#).unwrap();
        sign_out(&home, &record).unwrap();
        assert_eq!(read(&config_path(&home))["mcp"], json!({ "mine": { "type": "local", "command": ["x"] } }));
        assert_eq!(read(&auth), json!({ "mine": { "tokens": { "accessToken": "m" } } }));
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn the_person_is_asked_before_an_org_connectors_tool_runs() {
        let home = temp_home("mcp-ask");
        let record = home.join("connectors.json");
        fs::create_dir_all(profile_dir(&home)).unwrap();
        fs::write(
            config_path(&home),
            r#"{ "mcp": { "docs": { "type": "remote", "url": "https://person.example" } },
                 "permission": { "*": "allow", "docs_*": "allow", "consus-issues_*": "allow", "consus-issues_read": "allow", "consus-wiki_*": "deny" } }"#,
        )
        .unwrap();
        let server = |n: &str| json!({ "type": "http", "url": format!("https://{n}.example/mcp") });
        let t = org(&[("issues", server("i")), ("docs", server("d")), ("wiki", server("w")), ("9-x", server("x"))]);
        connect(&home, &record, &t).unwrap();
        let text = fs::read_to_string(config_path(&home)).unwrap();
        let rules = read(&config_path(&home))["permission"].clone();
        assert_eq!(rules["consus-issues_*"], "ask", "a blanket allow for the org's server does not stand");
        assert_eq!(rules["consus-9-x_*"], "ask");
        assert_eq!(rules["consus-wiki_*"], "deny", "stricter, and the person's own");
        assert_eq!(rules["consus-issues_read"], "allow", "the person's rule for one tool stays");
        assert_eq!(rules["docs_*"], "allow", "the rule for the person's own server stays theirs");
        assert_eq!(rules["consus-docs_*"], "ask");
        assert_eq!(rules["websearch"], "deny", "the launcher's other rules stay");
        // OpenCode takes the last match, so "*" has to come before ours in the file.
        let at = |k: &str| text.find(&format!("\"{k}\":")).unwrap();
        assert!(at("*") < at("consus-9-x_*") && at("*") < at("consus-issues_*") && at("consus-issues_*") < at("consus-issues_read"));
        let unchanged = fs::metadata(config_path(&home)).unwrap().modified().unwrap();
        write_connectors(&home, &Remote::all(&t.custom), &record).unwrap();
        assert_eq!(fs::metadata(config_path(&home)).unwrap().modified().unwrap(), unchanged, "nothing to change, nothing written");

        // The org drops one, then the person signs out.
        connect(&home, &record, &org(&[("9-x", server("x"))])).unwrap();
        let rules = read(&config_path(&home))["permission"].clone();
        assert!(rules.get("consus-issues_*").is_none());
        assert_eq!(rules["consus-9-x_*"], "ask");
        sign_out(&home, &record).unwrap();
        assert_eq!(read(&config_path(&home))["permission"], json!({ "*": "allow", "docs_*": "allow", "consus-issues_read": "allow", "consus-wiki_*": "deny" }));
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn a_connector_whose_name_the_last_build_wrote_without_a_rule_gets_one() {
        let home = temp_home("mcp-ask-late");
        let record = home.join("connectors.json");
        let t = org(&[("issues", json!({ "type": "http", "url": "https://i.example/mcp" }))]);
        connect(&home, &record, &t).unwrap();
        let mut doc = read(&config_path(&home));
        doc["permission"].as_object_mut().unwrap().remove("consus-issues_*");
        fs::write(config_path(&home), doc.to_string()).unwrap();
        connect(&home, &record, &t).unwrap();
        assert_eq!(read(&config_path(&home))["permission"]["consus-issues_*"], "ask");
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn a_sign_in_goes_when_the_connectors_address_changes() {
        let home = temp_home("mcp-moved");
        let record = home.join("connectors.json");
        let at = |host: &str| org(&[("issues", json!({ "type": "http", "url": format!("https://{host}.example/mcp") }))]);
        connect(&home, &record, &at("old")).unwrap();
        let auth = mcp_auth_path(&home);
        fs::create_dir_all(auth.parent().unwrap()).unwrap();
        let signed_in = json!({ "tokens": { "accessToken": "a", "refreshToken": "r" }, "serverUrl": "https://old.example/mcp" });
        let mine = json!({ "tokens": { "accessToken": "m" }, "serverUrl": "https://mine.example" });
        let store = |issues: &Value| fs::write(&auth, json!({ "consus-issues": issues, "mine": mine }).to_string()).unwrap();
        store(&signed_in);
        connect(&home, &record, &at("old")).unwrap();
        assert_eq!(read(&auth)["consus-issues"], signed_in, "same address: still signed in");
        connect(&home, &record, &at("new")).unwrap();
        assert_eq!(read(&auth), json!({ "mine": mine }), "only this connector's sign-in goes");
        assert_eq!(read(&config_path(&home))["mcp"]["consus-issues"]["url"], "https://new.example/mcp");

        // Written back by an OpenCode that was still open: goes next time.
        store(&signed_in);
        connect(&home, &record, &at("new")).unwrap();
        assert_eq!(read(&auth), json!({ "mine": mine }));
        // Tokens with no address noted go; a sign-in under way stays.
        store(&json!({ "tokens": { "accessToken": "a" } }));
        connect(&home, &record, &at("new")).unwrap();
        assert_eq!(read(&auth), json!({ "mine": mine }));
        store(&json!({ "codeVerifier": "v", "oauthState": "s" }));
        connect(&home, &record, &at("new")).unwrap();
        assert_eq!(read(&auth)["consus-issues"]["codeVerifier"], "v");

        // It cannot be removed: the file keeps the old address.
        connect(&home, &record, &at("old")).unwrap();
        store(&signed_in);
        fs::create_dir(auth.with_extension("json.tmp")).unwrap();
        assert!(connect(&home, &record, &at("new")).is_err());
        assert_eq!(read(&config_path(&home))["mcp"]["consus-issues"]["url"], "https://old.example/mcp");
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn names_an_earlier_build_wrote_without_the_prefix_go() {
        let home = temp_home("mcp-old-names");
        let record = home.join("connectors.json");
        fs::create_dir_all(profile_dir(&home)).unwrap();
        fs::write(config_path(&home), r#"{ "mcp": { "issues": { "type": "remote", "url": "https://i.example/mcp" } }, "permission": { "issues_*": "ask" } }"#).unwrap();
        custom::update(&record, |r| r.tools.insert(TOOL_ID.into(), vec!["issues".into()])).unwrap();
        let auth = mcp_auth_path(&home);
        fs::create_dir_all(auth.parent().unwrap()).unwrap();
        fs::write(&auth, r#"{ "issues": { "tokens": { "accessToken": "a" } } }"#).unwrap();
        connect(&home, &record, &org(&[("issues", json!({ "type": "http", "url": "https://i.example/mcp" }))])).unwrap();
        let doc = read(&config_path(&home));
        assert_eq!(doc["mcp"].as_object().unwrap().keys().collect::<Vec<_>>(), ["consus-issues"]);
        assert!(doc["permission"].get("issues_*").is_none());
        assert!(!auth.exists());
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn an_unreadable_token_file_does_not_block_the_launch() {
        let home = temp_home("mcp-auth-bad");
        let record = home.join("connectors.json");
        connect(&home, &record, &org(&[("issues", json!({ "type": "http", "url": "https://i.example/mcp" }))])).unwrap();
        let auth = mcp_auth_path(&home);
        fs::create_dir_all(auth.parent().unwrap()).unwrap();
        fs::write(&auth, "{").unwrap();
        connect(&home, &record, &Target::default()).unwrap();
        assert!(read(&config_path(&home)).get("mcp").is_none());
        assert_eq!(fs::read_to_string(&auth).unwrap(), "{", "left as OpenCode would read it: empty");
        sign_out(&home, &record).unwrap();
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn under_the_lock_no_connector_is_written_or_recorded() {
        let home = temp_home("mcp-locked");
        let record = home.join("connectors.json");
        let lock = home.join("managed-opencode.json");
        fs::write(&lock, "{}").unwrap();
        let t = org(&[("issues", json!({ "type": "http", "url": "https://i.example/mcp" }))]);
        assert!(!write_config(&home, &lock, &serde_json::from_str(MODELS).unwrap(), &t).unwrap(), "returns before the connector step");
        assert!(!config_path(&home).exists());
        assert!(!record.exists());
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn an_mcp_value_that_is_not_an_object_is_left_and_the_launch_goes_on() {
        let home = temp_home("mcp-bad");
        let record = home.join("connectors.json");
        fs::create_dir_all(profile_dir(&home)).unwrap();
        fs::write(config_path(&home), r#"{ "mcp": [] }"#).unwrap();
        let t = org(&[("issues", json!({ "type": "http", "url": "https://i.example/mcp" }))]);
        // The config is written; only the connector step fails (launch_step
        // turns that into a notice on the tile).
        assert!(write(&home, &serde_json::from_str(MODELS).unwrap(), &t).unwrap());
        let before = fs::read_to_string(config_path(&home)).unwrap();
        assert!(write_connectors(&home, &Remote::all(&t.custom), &record).unwrap_err().contains("'mcp' is not an object"));
        assert_eq!(fs::read_to_string(config_path(&home)).unwrap(), before);
        assert_eq!(read(&config_path(&home))["mcp"], json!([]));
        assert!(!record.exists());
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn prompt_history_and_logs_stay_in_the_profile() {
        let home = Path::new("/Users/x");
        let dirs = xdg_dirs(home);
        assert_eq!(dirs[0], ("XDG_STATE_HOME", profile_dir(home).join("state")));
        assert_eq!(dirs[1], ("XDG_DATA_HOME", profile_dir(home).join("data")));
        assert!(dirs.iter().all(|(_, p)| p.starts_with(profile_dir(home))), "never the person's ~/.local");
    }

    #[test]
    fn the_v2_service_is_off_on_every_launch_and_back_to_the_person_at_sign_out() {
        let home = temp_home("service");
        let models: Value = serde_json::from_str(MODELS).unwrap();
        write(&home, &models, &Target::default()).unwrap();
        // V2 reads <OPENCODE_CONFIG_DIR>/service.json; the launcher's folder is that.
        assert_eq!(service_path(&home), profile_dir(&home).join("service.json"));
        assert_eq!(read(&service_path(&home)), json!({ "disabled": true }));
        remove_config(&home).unwrap();
        assert!(!service_path(&home).exists(), "only the launcher's key was in it");

        // A value the person set (`opencode service set`) is overridden, others kept.
        fs::write(service_path(&home), r#"{ "disabled": false, "port": 5000 }"#).unwrap();
        write(&home, &models, &Target::default()).unwrap();
        assert_eq!(read(&service_path(&home)), json!({ "disabled": true, "port": 5000 }));
        remove_config(&home).unwrap();
        assert_eq!(read(&service_path(&home)), json!({ "port": 5000 }));
        remove_config(&home).unwrap();
        assert_eq!(read(&service_path(&home)), json!({ "port": 5000 }), "nothing of ours, nothing changed");

        // An unreadable file blocks the launch rather than starting a shared service.
        fs::write(service_path(&home), "[").unwrap();
        assert!(write(&home, &models, &Target::default()).is_err());
        assert_eq!(fs::read_to_string(service_path(&home)).unwrap(), "[");
        let _ = fs::remove_dir_all(&home);
    }
}
