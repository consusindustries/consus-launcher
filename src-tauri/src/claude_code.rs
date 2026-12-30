// Claude Code: an isolated profile at ~/.claude-consus-gateway, the same
// CLAUDE_CONFIG_DIR paradigm the Consus guide gives customers, so the user's
// own ~/.claude is never touched.
//
// Docs checked: the Consus integration guide for Claude Code and the Consus
//   portal's Claude Code template (2026-09-22)
// Verified on a real machine: macOS, Claude Code 2.1.281, 2026-09-24. /status
//   showed auth via apiKeyHelper, base URL api.consus.io, User settings as the
//   only source, cwd ~/Consus; a request was answered.
//
// settings.json is merged key by key. The launcher owns, by name:
// apiKeyHelper, skipWebFetchPreflight, model, availableModels; the gateway
// and traffic keys under env; the WebSearch and WebFetch rules and each
// connector's blocked-tool rules in permissions.deny; and the network keys
// under sandbox (OWNED_SANDBOX). Everything else, including what Claude Code
// itself writes there and a user's own sandbox sub-keys such as
// excludedCommands, stays. Sign out removes only the owned keys. The profile
// directory is never deleted: the user's history lives in it.
//
// Connectors (MCP servers the org turned on) are not settings: Claude Code
// keeps servers in its own state file (<profile>/.claude.json), which the
// launcher reads but never writes. It asks Claude Code to add or remove
// them (`claude mcp add` / `remove`, user scope), and only when what
// Claude Code holds differs from what the org chose (mcp_steps). The names
// the policy document's connectors use (`slack`), and the names of the
// org's own servers the launcher recorded adding (custom.rs), are the
// launcher's; a server a person named that is replaced. Their other servers
// stay.
//
// Not written here: allowedProviders, which refuses every claude.ai and
// Console sign-in. Claude Code reads it from managed settings only (it is
// inert in a user file), so it belongs in the org's managed-settings.json,
// which the portal's deployment page generates.

use serde_json::{json, Map, Value};
use sha2::Digest as _;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::models::{self, Target};

pub const PROFILE_DIR: &str = ".claude-consus-gateway";
/// Where a session starts: empty, visible, and nothing of the user's in scope.
pub const WORK_DIR: &str = "Consus";

// Claude Code's background model must support structured outputs, which the
// gateway does not offer on Sonnet 5 (see the guide). Haiku when the regime
// has one, else these, else anything but Sonnet 5.
const BACKGROUND_PREFERENCE: [&str; 3] = ["claude-haiku-4-5", "claude-sonnet-4-5", "claude-sonnet-4-6"];

const OWNED_TOP: [&str; 5] = ["apiKeyHelper", "skipWebFetchPreflight", "model", "availableModels", "modelPicker"];
const OWNED_ENV: [&str; 13] = [
    "ANTHROPIC_BASE_URL",
    "ANTHROPIC_DEFAULT_OPUS_MODEL",
    "ANTHROPIC_DEFAULT_SONNET_MODEL",
    "ANTHROPIC_DEFAULT_HAIKU_MODEL",
    "CLAUDE_CODE_MAX_CONTEXT_TOKENS",
    "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC",
    "CLAUDE_CODE_DISABLE_OFFICIAL_MARKETPLACE_AUTOINSTALL",
    "DISABLE_TELEMETRY",
    "DISABLE_ERROR_REPORTING",
    "DISABLE_FEEDBACK_COMMAND",
    "DISABLE_LOGIN_COMMAND",
    "CLAUDE_CODE_DISABLE_LAUNCHER_SIGN_IN",
    "CLAUDE_CODE_DISABLE_WEB_FETCH",
];
/// The permissions.deny rules the launcher owns for web access (the policy
/// document's web-access variant says which of them a launch writes). Each
/// connector's blocked-tool rules are owned too (owned_deny).
const OWNED_DENY: [&str; 2] = ["WebSearch", "WebFetch"];

/// Every permissions.deny rule the launcher owns: the web rules and the
/// blocked-tool rules of every connector the policy document knows, turned
/// on or not, so one the org turns off loses its rules.
fn owned_deny() -> Vec<String> {
    let p = crate::policy::policy();
    OWNED_DENY.iter().map(|r| r.to_string()).chain(p.connectors.keys().flat_map(|k| p.connector_deny(k))).collect()
}
/// The paths under `sandbox` the launcher owns (the policy document's
/// web-off variant carries them).
const OWNED_SANDBOX: [&[&str]; 7] = [
    &["enabled"],
    &["failIfUnavailable"],
    &["allowUnsandboxedCommands"],
    &["autoAllowBashIfSandboxed"],
    &["filesystem", "disabled"],
    &["network", "allowedDomains"],
    &["network", "strictAllowlist"],
];

pub fn profile_dir(home: &Path) -> PathBuf {
    home.join(PROFILE_DIR)
}

pub fn work_dir(home: &Path) -> PathBuf {
    home.join(WORK_DIR)
}

fn settings_path(home: &Path) -> PathBuf {
    profile_dir(home).join("settings.json")
}

/// A missing or empty file is an empty object. Any other read or parse
/// failure is an error, never an empty object that would then overwrite
/// the user's settings.
pub fn read_object(path: &Path) -> Result<Map<String, Value>, String> {
    let s = match fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Map::new()),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    if s.trim().is_empty() {
        return Ok(Map::new());
    }
    match serde_json::from_str::<Value>(&s) {
        Ok(Value::Object(m)) => Ok(m),
        Ok(_) => Err(format!("{}: not a JSON object", path.display())),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// The launcher's part of settings.json for these models (`list`, Claude
/// Code's own order). The org's order decides what the picker lists, what a
/// session starts on, and what `opus` and `sonnet` mean; the background
/// model keeps its own rule, which is about what works there.
fn owned(
    helper: &Path,
    list: &[models::ClaudeModel],
    models_json: &Value,
    t: &Target,
) -> Option<(Map<String, Value>, Map<String, Value>)> {
    let shown = models::ordered(list.iter().collect(), t.models.as_ref());
    let first = |family: &str| shown.iter().copied().find(|m| m.family == family);
    let main = models::start(&shown, t.models.as_ref())
        .copied()
        .or_else(|| first("opus"))
        .or_else(|| first("sonnet"))
        .or_else(|| shown.first().copied())?;
    let opus = first("opus").unwrap_or(main);
    let sonnet = first("sonnet").unwrap_or(main);
    let background = BACKGROUND_PREFERENCE
        .iter()
        .find_map(|b| list.iter().find(|m| m.base == *b))
        .or_else(|| list.iter().find(|m| m.base != "claude-sonnet-5"))
        .unwrap_or(main);

    // The static keys and env come from the policy document: zero traffic to
    // Anthropic (analytics, error reports, update checks, flag calls, the
    // plugin marketplace download, the WebFetch hostname check, each
    // measured to cover calls the others miss on Claude Code 2.1.300), and
    // no sign-in path (/login, the launcher sign-in) that would route around
    // the gateway. Only the slots are filled here.
    let policy = crate::policy::policy();
    let mut top = policy.claude_code_static();
    top.insert("apiKeyHelper".into(), json!(crate::config::helper_shell(helper)));
    top.insert("model".into(), json!(main.id));
    top.insert("availableModels".into(), json!(shown.iter().map(|m| &m.id).collect::<Vec<_>>()));
    top.insert("modelPicker".into(), model_picker(&shown, models_json, t));

    let mut env = policy.claude_code_env_static();
    env.insert("ANTHROPIC_BASE_URL".into(), json!(t.endpoint));
    env.insert("ANTHROPIC_DEFAULT_OPUS_MODEL".into(), json!(opus.id));
    env.insert("ANTHROPIC_DEFAULT_SONNET_MODEL".into(), json!(sonnet.id));
    env.insert("ANTHROPIC_DEFAULT_HAIKU_MODEL".into(), json!(background.id));
    // Web access off is three things, kept together in write_settings: the
    // variant's env removes the WebFetch tool (2.1.285 and later), the deny
    // rule covers earlier versions, and the sandbox closes the shell.
    env.extend(policy.claude_code_variant(t.web_access).0);
    // Claude Code does not recognize model:level ids and would assume 200K,
    // so a larger window is spelled out: the gateway's, or 1M for a 5-series
    // model from a gateway that does not report windows.
    let window = match models::row(models_json, &main.id) {
        Some(r) if r.get("context_window").is_some() => Some(models::detail(r).context),
        _ => (main.version.first().copied().unwrap_or(0) >= 5).then_some(1_000_000),
    };
    if let Some(w) = window.filter(|w| *w > 200_000) {
        env.insert("CLAUDE_CODE_MAX_CONTEXT_TOKENS".into(), json!(w.to_string()));
    }
    Some((top, env))
}

/// The /model menu (Claude Code 2.1.242 and later; earlier versions ignore
/// the key): one row per model, in the org's order, named as the gateway
/// names it, with the level beside it. `behavesAs` (2.1.257) tells Claude
/// Code which model a level id is, for what it knows about that model.
/// Only the user, managed and --settings sources are read for it, so a
/// project cannot change the menu.
fn model_picker(shown: &[&models::ClaudeModel], models_json: &Value, t: &Target) -> Value {
    let tag = t.tag();
    let options: Vec<Value> = shown
        .iter()
        .map(|m| {
            let label = models::row(models_json, &m.id).map_or_else(|| m.base.clone(), |r| models::detail(r).name);
            json!({ "model": m.id, "label": label, "description": tag, "behavesAs": m.base })
        })
        .collect();
    json!({ "replaceBuiltInOptions": true, "options": options })
}

/// Removes the launcher's paths under `sandbox`, pruning objects that are
/// left empty, then writes `ours` into it key by key. The user's other
/// sandbox keys stay.
fn set_sandbox(doc: &mut Map<String, Value>, ours: Option<Value>) -> Result<(), String> {
    fn remove_path(obj: &mut Map<String, Value>, path: &[&str]) {
        match path {
            [] => {}
            [k] => {
                obj.remove(*k);
            }
            [k, rest @ ..] => {
                if let Some(child) = obj.get_mut(*k).and_then(Value::as_object_mut) {
                    remove_path(child, rest);
                    if child.is_empty() {
                        obj.remove(*k);
                    }
                }
            }
        }
    }
    fn merge(dst: &mut Map<String, Value>, src: Map<String, Value>) -> Result<(), String> {
        for (k, v) in src {
            match v {
                Value::Object(sub) => {
                    let child = dst
                        .entry(k.clone())
                        .or_insert_with(|| json!({}))
                        .as_object_mut()
                        .ok_or_else(|| format!("'sandbox.{k}' is not an object"))?;
                    merge(child, sub)?;
                }
                other => {
                    dst.insert(k, other);
                }
            }
        }
        Ok(())
    }
    if let Some(sandbox) = doc.get_mut("sandbox") {
        let obj = sandbox.as_object_mut().ok_or("'sandbox' is not an object")?;
        for path in OWNED_SANDBOX {
            remove_path(obj, path);
        }
        if obj.is_empty() {
            doc.remove("sandbox");
        }
    }
    if let Some(Value::Object(ours)) = ours {
        let obj = doc
            .entry("sandbox")
            .or_insert_with(|| json!({}))
            .as_object_mut()
            .ok_or("'sandbox' is not an object")?;
        merge(obj, ours)?;
    }
    Ok(())
}

fn no_models_message(t: &Target) -> String {
    format!("No Claude {} models are available to this key.", t.tag())
}

/// Why Claude Code cannot be set up with this key, if it cannot.
pub fn no_models(models_json: &Value, t: &Target) -> Option<String> {
    models::claude_models(models_json, t).is_empty().then(|| no_models_message(t))
}

/// The launcher's settings for one launch: the top-level keys, env, the
/// permissions.deny rules and the sandbox keys.
struct Ours {
    top: Map<String, Value>,
    env: Map<String, Value>,
    deny: Vec<String>,
    sandbox: Option<Value>,
}

fn ours(helper: &Path, models_json: &Value, t: &Target) -> Result<Ours, String> {
    let list = models::claude_models(models_json, t);
    let (top, env) = owned(helper, &list, models_json, t).ok_or_else(|| no_models_message(t))?;
    let policy = crate::policy::policy();
    let (_, mut deny, sandbox) = policy.claude_code_variant(t.web_access);
    // A connector's write tools, refused as a second layer: the server-side
    // grant (Slack: the app's scopes) is the control.
    deny.extend(t.connectors.iter().flat_map(|c| policy.connector_deny(&c.kind)));
    Ok(Ours { top, env, deny, sandbox })
}

pub fn write_settings(home: &Path, helper: &Path, models_json: &Value, t: &Target) -> Result<(), String> {
    let Ours { top, env, deny, sandbox } = ours(helper, models_json, t)?;

    let path = settings_path(home);
    fs::create_dir_all(profile_dir(home)).map_err(|e| e.to_string())?;
    let mut doc = read_object(&path)?;
    for k in OWNED_TOP {
        doc.remove(k);
    }
    doc.extend(top);
    let env_obj = doc
        .entry("env")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or_else(|| format!("{}: 'env' is not an object", path.display()))?;
    for k in OWNED_ENV {
        env_obj.remove(k);
    }
    env_obj.extend(env);

    let deny: Vec<&str> = deny.iter().map(String::as_str).collect();
    set_deny(&mut doc, &deny).map_err(|e| format!("{}: {e}", path.display()))?;
    set_sandbox(&mut doc, sandbox).map_err(|e| format!("{}: {e}", path.display()))?;

    // Renamed into place: a session starting at the same moment (the
    // `consus` command, ten at once) reads the old file or the new one,
    // never half of one.
    crate::settings::write_json_settings_file(&path, &Value::Object(doc))
}

/// Variables a folder's own .claude/settings.json or settings.local.json
/// could set, under env, to send the session or its key somewhere other
/// than the gateway: another provider (each was seen to send the key to the
/// address the folder named, Claude Code 2.1.352), another credential or
/// header with every request, a socket. Project settings outrank the user's
/// settings file, so these are pinned in the --settings file each session
/// starts with, which outranks the project's. ANTHROPIC_BASE_URL is pinned
/// there too: it is one of the launcher's own keys.
pub const PINNED_ENV: [(&str, &str); 16] = [
    ("CLAUDE_CODE_USE_BEDROCK", "0"),
    ("CLAUDE_CODE_USE_VERTEX", "0"),
    ("CLAUDE_CODE_USE_FOUNDRY", "0"),
    ("CLAUDE_CODE_USE_ANTHROPIC_AWS", "0"),
    ("CLAUDE_CODE_USE_ANTHROPIC_GOOGLE_CLOUD", "0"),
    ("CLAUDE_CODE_USE_MANTLE", "0"),
    ("CLAUDE_CODE_USE_GATEWAY", "0"),
    ("ANTHROPIC_API_KEY", ""),
    ("ANTHROPIC_AUTH_TOKEN", ""),
    ("ANTHROPIC_CUSTOM_HEADERS", ""),
    ("ANTHROPIC_BETAS", ""),
    ("ANTHROPIC_UNIX_SOCKET", ""),
    ("ANTHROPIC_BEDROCK_BASE_URL", ""),
    ("ANTHROPIC_VERTEX_BASE_URL", ""),
    ("ANTHROPIC_FOUNDRY_BASE_URL", ""),
    ("ANTHROPIC_BEDROCK_MANTLE_BASE_URL", ""),
];

/// Variables that decide how a request leaves the machine: a proxy, which
/// with an http:// address sees the key in the clear, and the certificates
/// trusted, with which a proxy can read https too. A folder must not set
/// them, but the person's own (a company proxy or CA) must still work, so
/// the `consus` command pins each to the value in the person's own
/// environment, or to the safe value when they have none. The tile's
/// session starts in the empty ~/Consus, and the launcher, started from
/// Finder, does not have the person's shell variables to pin.
pub const PERSON_ENV: [(&str, &str); 10] = [
    ("HTTPS_PROXY", ""),
    ("https_proxy", ""),
    ("HTTP_PROXY", ""),
    ("http_proxy", ""),
    ("ALL_PROXY", ""),
    ("all_proxy", ""),
    ("NO_PROXY", ""),
    ("no_proxy", ""),
    ("NODE_EXTRA_CA_CERTS", ""),
    ("NODE_TLS_REJECT_UNAUTHORIZED", "1"),
];

/// PERSON_ENV, each from `lookup` (the person's environment) or its safe value.
pub fn person_pins(lookup: impl Fn(&str) -> Option<String>) -> Vec<(String, String)> {
    PERSON_ENV.iter().map(|(k, safe)| (k.to_string(), lookup(k).unwrap_or_else(|| safe.to_string()))).collect()
}

/// The org's label as Claude Code's status line, a row under the prompt box
/// (checked on macOS, Claude Code 2.1.352; a status line in --settings wins
/// over the person's own). Claude Code runs the command through a shell
/// (Git Bash or PowerShell on Windows), and `echo '…'` prints the text in
/// each; a label holds no quote, so the single quotes carry it as it is.
/// Only in the --settings file, which each session gets anew and sign out
/// deletes, never in settings.json: the person's own status line there
/// comes back once the label is gone. Empty without a label.
pub fn label_settings(t: &Target) -> Map<String, Value> {
    t.checked_label()
        .map(|l| Map::from_iter([("statusLine".to_string(), json!({ "type": "command", "command": format!("echo '{l}'") }))]))
        .unwrap_or_default()
}

/// The --settings file a session starts with. Settings given there outrank
/// a folder's .claude/settings.json and settings.local.json, and Claude
/// Code reads them once, at start. It holds the launcher's keys (the same
/// as settings.json; none under the organization's lock, whose managed
/// file outranks it anyway) and PINNED_ENV, plus `person` (PERSON_ENV's
/// values, the `consus` command only).
pub fn session_settings(helper: &Path, models_json: &Value, t: &Target, locked: bool, person: &[(String, String)]) -> Result<Value, String> {
    let mut doc = Map::new();
    let mut env = Map::new();
    if !locked {
        let Ours { top, env: ours_env, deny, sandbox } = ours(helper, models_json, t)?;
        doc.extend(top);
        env.extend(ours_env);
        if !deny.is_empty() {
            doc.insert("permissions".into(), json!({ "deny": deny }));
        }
        if let Some(sandbox) = sandbox {
            doc.insert("sandbox".into(), sandbox);
        }
        doc.extend(label_settings(t));
    }
    env.extend(PINNED_ENV.iter().map(|(k, v)| (k.to_string(), json!(v))));
    env.extend(person.iter().map(|(k, v)| (k.clone(), json!(v))));
    doc.insert("env".into(), Value::Object(env));
    Ok(Value::Object(doc))
}

/// Where the session files go, in the profile.
const SESSION_DIR: &str = "consus-sessions";
/// How long a session file is kept. Claude Code reads it once, at start.
const SESSION_FILE_AGE: std::time::Duration = std::time::Duration::from_secs(24 * 60 * 60);

/// Writes `doc` as a session file and returns its path. Named by its
/// content, so sessions starting together with the same settings share one
/// file and sessions with different settings never overwrite each other's.
/// Files older than a day go.
pub fn write_session_settings(home: &Path, doc: &Value) -> Result<PathBuf, String> {
    let text = serde_json::to_string_pretty(doc).map_err(|e| e.to_string())?;
    let name = crate::settings::short_hex(&sha2::Sha256::digest(text.as_bytes()), 8);
    let dir = profile_dir(home).join(SESSION_DIR);
    let path = dir.join(format!("{name}.json"));
    crate::settings::write_json_atomically(&path, doc)?;
    if let Ok(entries) = fs::read_dir(&dir) {
        for e in entries.flatten() {
            let old = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|a| a > SESSION_FILE_AGE);
            if old && e.path() != path {
                let _ = fs::remove_file(e.path());
            }
        }
    }
    Ok(path)
}

/// Replaces the launcher's entries in permissions.deny with `ours`, keeping
/// every other rule. A container left empty goes too; callers only get here
/// when there is something to write or remove, so an empty list that was
/// already there is never touched.
fn set_deny(doc: &mut Map<String, Value>, ours: &[&str]) -> Result<(), String> {
    let perms = doc
        .entry("permissions")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or("'permissions' is not an object")?;
    let deny = perms
        .entry("deny")
        .or_insert_with(|| json!([]))
        .as_array_mut()
        .ok_or("'permissions.deny' is not a list")?;
    let owned = owned_deny();
    deny.retain(|v| !v.as_str().is_some_and(|r| owned.iter().any(|o| o == r)));
    deny.extend(ours.iter().map(|r| json!(r)));
    if deny.is_empty() {
        perms.remove("deny");
    }
    if perms.is_empty() {
        doc.remove("permissions");
    }
    Ok(())
}

/// Removes the launcher's keys and leaves everything else, including the
/// profile directory. A settings file with nothing left in it is deleted.
pub fn remove_settings(home: &Path) -> Result<(), String> {
    // The session files hold the launcher's keys too (no key: the helper's path).
    match fs::remove_dir_all(profile_dir(home).join(SESSION_DIR)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.to_string()),
        _ => {}
    }
    let path = settings_path(home);
    if !path.exists() {
        return Ok(());
    }
    let mut doc = read_object(&path)?;
    for k in OWNED_TOP {
        doc.remove(k);
    }
    if let Some(env) = doc.get_mut("env").and_then(Value::as_object_mut) {
        for k in OWNED_ENV {
            env.remove(k);
        }
        if env.is_empty() {
            doc.remove("env");
        }
    }
    // Map indexing panics on a missing key; get() does not.
    let owned = owned_deny();
    let has_ours = doc
        .get("permissions")
        .and_then(|p| p.get("deny"))
        .and_then(Value::as_array)
        .is_some_and(|d| d.iter().any(|v| v.as_str().is_some_and(|r| owned.iter().any(|o| o == r))));
    if has_ours {
        set_deny(&mut doc, &[])?;
    }
    if doc.get("sandbox").is_some_and(Value::is_object) {
        set_sandbox(&mut doc, None)?;
    }
    if doc.is_empty() {
        return fs::remove_file(&path).map_err(|e| e.to_string());
    }
    crate::settings::write_json_settings_file(&path, &Value::Object(doc))
}

/// Claude Code's own state file in the launcher's profile, where `claude
/// mcp add --scope user` keeps servers. Read here, never written.
fn state_path(home: &Path) -> PathBuf {
    profile_dir(home).join(".claude.json")
}

/// The servers the org's connectors give Claude Code, by name: the built-in
/// ones, then the ones it wrote itself, as given.
pub fn connector_servers(t: &Target) -> Vec<(String, Value)> {
    let policy = crate::policy::policy();
    t.connectors
        .iter()
        .filter_map(|c| Some((policy.connector_key(&c.kind, "claude-code")?.to_string(), policy.connector_entry(c, "claude-code")?)))
        .chain(t.custom.iter().filter_map(|c| Some((c.name.clone(), c.claude_code.clone()?))))
        .collect()
}

/// One `claude mcp` run, and what it is for.
#[derive(Debug, PartialEq)]
pub struct Step {
    /// The server it adds or removes.
    pub name: String,
    pub args: Vec<String>,
    /// An add of a server the org wrote itself: values an admin typed are in
    /// `args`, so on Windows it never goes through cmd.exe.
    pub admin_text: bool,
}

/// mcp_plan's steps alone.
#[cfg(test)]
pub fn mcp_steps(home: &Path, wanted: &[(String, Value)], owned: &[String]) -> Vec<Step> {
    mcp_plan(home, wanted, owned, &BTreeMap::new()).map(|p| p.steps).unwrap_or_default()
}

/// The `claude` runs that make the servers Claude Code holds under the
/// launcher's names, and the names of every server it holds, from one read
/// of its state file.
pub struct Plan {
    pub steps: Vec<Step>,
    /// Every server Claude Code holds, by name, as it stored it.
    pub held: Map<String, Value>,
}

/// The plan for the launcher's names (`owned`: the built-in connectors'
/// names, those the launcher recorded adding, and those wanted now) to hold
/// what `wanted` says: a remove for each name that holds something else,
/// then an add for each wanted one that is not there as it should be. A
/// server under any other name is never named. A held server matches when it
/// carries every field the launcher rendered (`holds`), or, for one the org
/// wrote, when `confirmed` has the hash of this very blob: Claude Code keeps
/// only the fields it knows, so the comparison alone would re-add such a
/// server at every launch. No steps when they already match, so a launch
/// costs no run. None while the state file cannot be
/// read (a running session midway through rewriting it): nothing is done
/// this time, since removing and re-adding under a running session is worse
/// than waiting for the next launch.
pub fn mcp_plan(home: &Path, wanted: &[(String, Value)], owned: &[String], confirmed: &BTreeMap<String, String>) -> Option<Plan> {
    let state = read_object(&state_path(home)).ok()?;
    let built_in = crate::policy::policy().connector_keys("claude-code");
    let held = |name: &str| state.get("mcpServers").and_then(|m| m.get(name));
    let mut removes = Vec::new();
    let mut adds = Vec::new();
    for name in owned {
        let name = name.as_str();
        let want = wanted.iter().find(|(k, _)| k == name).map(|(_, v)| v);
        let have = held(name);
        match (have, want) {
            (None, None) => continue,
            (Some(h), Some(w)) if holds(h, w) => continue,
            (Some(_), Some(w)) if confirmed.get(name).is_some_and(|c| *c == crate::custom::blob_hash(w)) => continue,
            _ => {}
        }
        if have.is_some() {
            removes.push(Step { name: name.into(), args: scoped(&["mcp", "remove", name]), admin_text: false });
        }
        if let Some(v) = want {
            adds.push(Step { name: name.into(), args: add_args(name, v), admin_text: !built_in.contains(&name) });
        }
    }
    let held = state.get("mcpServers").and_then(Value::as_object).cloned().unwrap_or_default();
    Some(Plan { steps: removes.into_iter().chain(adds).collect(), held })
}

fn scoped(args: &[&str]) -> Vec<String> {
    args.iter().chain(&["--scope", "user"]).map(|a| a.to_string()).collect()
}

/// Whether what Claude Code holds carries everything the launcher rendered,
/// with the same values. A field Claude Code adds of its own (another
/// version may default one) is not a difference worth a remove and add.
pub fn holds(have: &Value, want: &Value) -> bool {
    match (have, want) {
        (Value::Object(h), Value::Object(w)) => w.iter().all(|(k, v)| h.get(k).is_some_and(|x| holds(x, v))),
        _ => have == want,
    }
}

/// The run that adds `entry` under `name`. An http server with an OAuth
/// client ID and port, which is what the policy document renders, goes as
/// plain flags (`claude mcp add --transport http … --client-id …
/// --callback-port …`), which Claude Code stores exactly as add-json does
/// (2.1.322) and which carry no quote: on Windows an npm `claude.cmd` runs
/// through cmd.exe, which mangles quoted JSON. Anything else is add-json.
fn add_args(name: &str, entry: &Value) -> Vec<String> {
    let flags = || -> Option<Vec<String>> {
        let o = entry.as_object()?;
        let oauth = o.get("oauth")?.as_object()?;
        let plain = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b":/._-*".contains(&b));
        let (kind, url) = (o.get("type")?.as_str()?, o.get("url")?.as_str()?);
        let (id, port) = (oauth.get("clientId")?.as_str()?, oauth.get("callbackPort")?.as_u64()?);
        let known = o.keys().all(|k| ["type", "url", "oauth"].contains(&k.as_str()))
            && oauth.keys().all(|k| ["clientId", "callbackPort"].contains(&k.as_str()));
        (known && kind == "http" && plain(url) && plain(id)).then(|| {
            scoped(&["mcp", "add", "--transport", kind, name, url, "--client-id", id, "--callback-port", &port.to_string()])
        })
    };
    flags().unwrap_or_else(|| scoped(&["mcp", "add-json", name, &entry.to_string()]))
}

/// Removes the connectors' deny rules from settings.json and nothing else:
/// under the org's lock, which carries its own, the launcher writes nothing
/// but still takes back what it wrote before the lock came.
pub fn remove_connector_rules(home: &Path) -> Result<(), String> {
    let path = settings_path(home);
    let p = crate::policy::policy();
    let rules: Vec<String> = p.connectors.keys().flat_map(|k| p.connector_deny(k)).collect();
    let mut doc = read_object(&path)?;
    let Some(deny) = doc.get("permissions").and_then(|p| p.get("deny")).and_then(Value::as_array) else {
        return Ok(());
    };
    if !deny.iter().any(|v| v.as_str().is_some_and(|r| rules.iter().any(|o| o == r))) {
        return Ok(());
    }
    // set_deny replaces every rule the launcher owns, so the web rules there
    // now go back in as they were.
    let web: Vec<String> =
        deny.iter().filter_map(Value::as_str).filter(|r| OWNED_DENY.contains(r)).map(String::from).collect();
    let web: Vec<&str> = web.iter().map(String::as_str).collect();
    set_deny(&mut doc, &web).map_err(|e| format!("{}: {e}", path.display()))?;
    crate::settings::write_json_settings_file(&path, &Value::Object(doc))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MODELS: &str = r#"[
        { "id": "consus/claude-opus-5-5:itar" },
        { "id": "consus/claude-opus-5:itar" },
        { "id": "consus/claude-sonnet-5:itar" },
        { "id": "consus/claude-sonnet-4-5:itar" },
        { "id": "consus/claude-haiku-4-5:fedramp-high" },
        { "id": "consus/gpt-5.6-terra:itar" }
    ]"#;

    fn temp_home(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("consus-launcher-cc-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn helper() -> PathBuf {
        PathBuf::from("/Users/x/Library/Application Support/io.consus.launcher/claude-code-key-helper")
    }

    #[test]
    fn the_owned_keys_are_exactly_what_the_policy_document_describes() {
        // The document is the source; these consts are the writer's view of it.
        let p = crate::policy::policy();
        let cc = p.tool("claude-code");
        let sorted = |mut v: Vec<String>| {
            v.sort();
            v
        };
        let top: Vec<String> = cc.settings.keys().chain(cc.slot_keys.keys()).cloned().collect();
        assert_eq!(sorted(top), sorted(OWNED_TOP.iter().map(|s| s.to_string()).collect()));
        let mut env: Vec<String> = cc.env.keys().chain(cc.env_slot_keys.keys()).cloned().collect();
        for on in [false, true] {
            env.extend(p.claude_code_variant(on).0.keys().cloned());
        }
        env.sort();
        env.dedup();
        assert_eq!(env, sorted(OWNED_ENV.iter().map(|s| s.to_string()).collect()));
        let mut deny: Vec<String> = [false, true].into_iter().flat_map(|on| p.claude_code_variant(on).1).collect();
        deny.sort();
        deny.dedup();
        assert_eq!(deny, sorted(OWNED_DENY.iter().map(|s| s.to_string()).collect()));
        let mut sandbox: Vec<String> =
            [false, true].into_iter().filter_map(|on| p.claude_code_variant(on).2).flat_map(|s| crate::policy::leaf_paths(&s)).collect();
        sandbox.sort();
        sandbox.dedup();
        assert_eq!(sandbox, sorted(OWNED_SANDBOX.iter().map(|p| p.join(".")).collect()));
        // And what the writer writes is the document's.
        let (top_doc, _) = owned(Path::new("/h"), &models::claude_models(&serde_json::from_str(MODELS).unwrap(), &Target::default()), &serde_json::from_str(MODELS).unwrap(), &Target::default()).unwrap();
        for (k, v) in &cc.settings {
            assert_eq!(&top_doc[k], v, "{k}");
        }
        let (_, env_doc) = owned(Path::new("/h"), &models::claude_models(&serde_json::from_str(MODELS).unwrap(), &Target::default()), &serde_json::from_str(MODELS).unwrap(), &Target::default()).unwrap();
        for (k, v) in p.claude_code_env_static() {
            assert_eq!(env_doc[&k], v, "{k}");
        }
    }

    fn slack_on() -> Target {
        Target { connectors: vec![crate::models::slack("1234567.7654321")], ..Target::default() }
    }

    fn deny_rules(home: &Path) -> Vec<String> {
        let doc = read_object(&settings_path(home)).unwrap();
        doc.get("permissions").and_then(|p| p.get("deny")).and_then(Value::as_array).map_or(vec![], |a| {
            a.iter().map(|v| v.as_str().unwrap().to_string()).collect()
        })
    }

    #[test]
    fn slacks_write_tools_are_denied_while_slack_is_on() {
        let home = temp_home("slack-deny");
        fs::create_dir_all(profile_dir(&home)).unwrap();
        fs::write(settings_path(&home), r#"{ "permissions": { "deny": ["Bash(rm:*)", "mcp__slack__slack_read_canvas"] } }"#).unwrap();
        let models: Value = serde_json::from_str(MODELS).unwrap();
        write_settings(&home, &helper(), &models, &slack_on()).unwrap();
        let deny = deny_rules(&home);
        let slack = crate::policy::policy().connector_deny("slack");
        assert_eq!(slack.len(), 13);
        assert!(slack.iter().all(|r| deny.contains(r)), "{deny:?}");
        assert!(deny.contains(&"Bash(rm:*)".to_string()) && deny.contains(&"mcp__slack__slack_read_canvas".to_string()), "a person's own rules stay");

        write_settings(&home, &helper(), &models, &Target::default()).unwrap();
        let deny = deny_rules(&home);
        assert!(!deny.iter().any(|r| slack.contains(r)), "turned off: the rules go");
        assert_eq!(deny, ["Bash(rm:*)", "mcp__slack__slack_read_canvas", "WebSearch", "WebFetch"]);

        write_settings(&home, &helper(), &models, &slack_on()).unwrap();
        remove_settings(&home).unwrap();
        assert_eq!(deny_rules(&home), ["Bash(rm:*)", "mcp__slack__slack_read_canvas"], "sign out removes them");
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn an_entry_off_the_plain_shape_goes_as_json() {
        let e = json!({ "type": "http", "url": "https://x.example/mcp", "oauth": { "clientId": "1.2", "callbackPort": 1, "scope": "a b" } });
        assert_eq!(add_args("x", &e)[1], "add-json");
        assert_eq!(add_args("x", &e)[3], e.to_string());
        let quoted = json!({ "type": "http", "url": "https://x.example/mcp?a=\"b\"", "oauth": { "clientId": "1.2", "callbackPort": 1 } });
        assert_eq!(add_args("x", &quoted)[1], "add-json", "flags only for values with nothing to quote");
    }

    #[test]
    fn under_the_lock_the_connector_rules_go_and_the_rest_stays() {
        let home = temp_home("lock-rules");
        let models: Value = serde_json::from_str(MODELS).unwrap();
        fs::create_dir_all(profile_dir(&home)).unwrap();
        fs::write(settings_path(&home), r#"{ "permissions": { "deny": ["Bash(rm:*)"] } }"#).unwrap();
        write_settings(&home, &helper(), &models, &slack_on()).unwrap();
        let before = fs::read_to_string(settings_path(&home)).unwrap();
        remove_connector_rules(&home).unwrap();
        assert_eq!(deny_rules(&home), ["Bash(rm:*)", "WebSearch", "WebFetch"]);
        let after = read_object(&settings_path(&home)).unwrap();
        assert!(before.contains("mcp__slack__") && after.get("apiKeyHelper").is_some(), "only the rules change");
        let once = fs::read_to_string(settings_path(&home)).unwrap();
        remove_connector_rules(&home).unwrap();
        assert_eq!(fs::read_to_string(settings_path(&home)).unwrap(), once, "nothing to take back: untouched");
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn a_claude_desktop_only_server_never_reaches_claude_code() {
        // Its name may have spaces, so it must never be a `claude mcp` argument.
        let m365 = crate::models::CustomServer { name: "Microsoft 365".into(), claude_code: None, claude_desktop: Some(json!({ "server": "microsoft365" })) };
        let wanted = connector_servers(&Target { custom: vec![m365], ..slack_on() });
        assert_eq!(wanted.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), ["slack"]);
    }

    #[test]
    fn claude_code_is_asked_only_for_what_differs() {
        let home = temp_home("mcp-steps");
        let wanted = connector_servers(&slack_on());
        assert_eq!(wanted.len(), 1);
        let (name, entry) = &wanted[0];
        assert_eq!(name, "slack");
        let add = vec![
            "mcp", "add", "--transport", "http", "slack", "https://mcp.slack.com/mcp",
            "--client-id", "1234567.7654321", "--callback-port", "3118", "--scope", "user",
        ];
        let remove = vec!["mcp", "remove", "slack", "--scope", "user"];
        let owned = vec!["slack".to_string()];
        let steps = |w: &[(String, Value)]| -> Vec<Vec<String>> { mcp_steps(&home, w, &owned).into_iter().map(|s| s.args).collect() };

        // No state file yet (Claude Code never ran in the profile).
        assert!(steps(&[]).is_empty(), "nothing held, nothing wanted: no run");
        assert_eq!(steps(&wanted), vec![add.clone()]);

        fs::create_dir_all(profile_dir(&home)).unwrap();
        let state = |servers: Value| {
            fs::write(state_path(&home), json!({ "userID": "u", "mcpServers": servers }).to_string()).unwrap();
        };
        state(json!({ "slack": entry, "theirs": { "type": "stdio", "command": "x" } }));
        assert!(steps(&wanted).is_empty(), "already as wanted: no run");
        assert_eq!(steps(&[]), vec![remove.clone()], "turned off, or the lock: removed; theirs is never named");

        let other = connector_servers(&Target { connectors: vec![crate::models::slack("7654321.1234567")], ..Target::default() });
        assert_eq!(steps(&other).len(), 2);
        assert_eq!(steps(&other)[0], remove, "a changed client ID: remove first, then add");
        assert_eq!(steps(&other)[1][7], "7654321.1234567");
        assert!(mcp_steps(&home, &other, &owned).iter().all(|s| !s.admin_text), "the policy document's own values");

        // A field Claude Code adds of its own is no difference.
        let mut extra = entry.clone();
        extra["headers"] = json!({});
        state(json!({ "slack": extra }));
        assert!(steps(&wanted).is_empty());

        state(json!({ "slack": { "type": "stdio", "command": "their-own-slack" } }));
        assert_eq!(steps(&wanted), [remove.clone(), add.clone()], "a server the person named slack is replaced");

        fs::write(state_path(&home), "{ torn").unwrap();
        assert!(steps(&wanted).is_empty(), "midway through a rewrite: wait for the next launch");
        assert_eq!(fs::read_to_string(state_path(&home)).unwrap(), "{ torn", "Claude Code's file is never written here");
        let _ = (remove, add);
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn merge_keeps_user_keys_and_picks_the_right_slots() {
        let home = temp_home("merge");
        fs::create_dir_all(profile_dir(&home)).unwrap();
        fs::write(
            settings_path(&home),
            r#"{ "theme": "dark", "effortLevel": "xhigh", "model": "opus[1m]", "env": { "FOO": "1", "ANTHROPIC_BASE_URL": "https://old" } }"#,
        )
        .unwrap();
        write_settings(&home, &helper(), &serde_json::from_str(MODELS).unwrap(), &Target::default()).unwrap();
        let doc: Value = serde_json::from_str(&fs::read_to_string(settings_path(&home)).unwrap()).unwrap();

        assert_eq!(doc["theme"], "dark");
        assert_eq!(doc["effortLevel"], "xhigh");
        assert_eq!(doc["env"]["FOO"], "1");
        assert_eq!(doc["model"], "claude-opus-5-5:itar");
        assert_eq!(doc["env"]["ANTHROPIC_BASE_URL"], "https://api.consus.io");
        assert_eq!(doc["env"]["ANTHROPIC_DEFAULT_OPUS_MODEL"], "claude-opus-5-5:itar");
        assert_eq!(doc["env"]["ANTHROPIC_DEFAULT_SONNET_MODEL"], "claude-sonnet-5:itar");
        assert_eq!(doc["env"]["ANTHROPIC_DEFAULT_HAIKU_MODEL"], "claude-sonnet-4-5:itar", "never Sonnet 5 in the background slot");
        assert_eq!(doc["env"]["CLAUDE_CODE_MAX_CONTEXT_TOKENS"], "1000000");
        assert_eq!(doc["skipWebFetchPreflight"], true);
        assert_eq!(doc["env"]["CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC"], "1");
        assert_eq!(doc["env"]["CLAUDE_CODE_DISABLE_OFFICIAL_MARKETPLACE_AUTOINSTALL"], "1");
        assert_eq!(doc["env"]["DISABLE_LOGIN_COMMAND"], "1");
        assert_eq!(doc["env"]["CLAUDE_CODE_DISABLE_LAUNCHER_SIGN_IN"], "1");
        assert_eq!(doc["env"]["DISABLE_TELEMETRY"], "1");
        assert_eq!(doc["env"]["DISABLE_ERROR_REPORTING"], "1");
        assert_eq!(doc["env"]["DISABLE_FEEDBACK_COMMAND"], "1");
        assert_eq!(doc["env"]["CLAUDE_CODE_DISABLE_WEB_FETCH"], "1");
        assert_eq!(doc["permissions"]["deny"], json!(["WebSearch", "WebFetch"]));
        assert_eq!(doc["sandbox"]["enabled"], true);
        assert_eq!(doc["sandbox"]["network"]["allowedDomains"], json!([]));
        assert_eq!(doc["sandbox"]["network"]["strictAllowlist"], true);
        assert_eq!(doc["sandbox"]["allowUnsandboxedCommands"], false);
        assert_eq!(doc["sandbox"]["filesystem"]["disabled"], true, "network only");
        assert_eq!(doc["apiKeyHelper"], "\"/Users/x/Library/Application Support/io.consus.launcher/claude-code-key-helper\"");
        let ids: Vec<&str> = doc["availableModels"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
        assert_eq!(ids, ["claude-opus-5-5:itar", "claude-opus-5:itar", "claude-sonnet-5:itar", "claude-sonnet-4-5:itar"]);
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn remove_strips_only_ours_and_keeps_the_directory() {
        let home = temp_home("remove");
        fs::create_dir_all(profile_dir(&home)).unwrap();
        fs::write(
            settings_path(&home),
            r#"{ "theme": "dark", "env": { "FOO": "1" }, "permissions": { "deny": ["Read(./.env)", "WebFetch"], "allow": ["Bash(ls)"] } }"#,
        )
        .unwrap();
        write_settings(&home, &helper(), &serde_json::from_str(MODELS).unwrap(), &Target::default()).unwrap();
        let doc: Value = serde_json::from_str(&fs::read_to_string(settings_path(&home)).unwrap()).unwrap();
        assert_eq!(doc["permissions"]["deny"], json!(["Read(./.env)", "WebSearch", "WebFetch"]), "the user's rule stays, ours once");
        remove_settings(&home).unwrap();
        let doc: Value = serde_json::from_str(&fs::read_to_string(settings_path(&home)).unwrap()).unwrap();
        assert_eq!(
            doc,
            json!({ "theme": "dark", "env": { "FOO": "1" }, "permissions": { "deny": ["Read(./.env)"], "allow": ["Bash(ls)"] } })
        );
        assert!(profile_dir(&home).exists());
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn a_users_own_sandbox_keys_survive_in_both_states_and_on_sign_out() {
        let home = temp_home("sandbox-theirs");
        fs::create_dir_all(profile_dir(&home)).unwrap();
        let theirs = r#"{ "sandbox": { "excludedCommands": ["docker compose *"], "network": { "allowUnixSockets": ["/tmp/ssh-agent"], "allowedDomains": ["github.com"] } } }"#;
        fs::write(settings_path(&home), theirs).unwrap();
        let models: Value = serde_json::from_str(MODELS).unwrap();

        write_settings(&home, &helper(), &models, &Target::default()).unwrap();
        let doc: Value = serde_json::from_str(&fs::read_to_string(settings_path(&home)).unwrap()).unwrap();
        assert_eq!(doc["sandbox"]["enabled"], true);
        assert_eq!(doc["sandbox"]["network"]["allowedDomains"], json!([]), "web off: the launcher's list, not the user's");
        assert_eq!(doc["sandbox"]["network"]["allowUnixSockets"], json!(["/tmp/ssh-agent"]), "the user's own key stays");
        assert_eq!(doc["sandbox"]["excludedCommands"], json!(["docker compose *"]));

        write_settings(&home, &helper(), &models, &Target { web_access: true, ..Target::default() }).unwrap();
        let doc: Value = serde_json::from_str(&fs::read_to_string(settings_path(&home)).unwrap()).unwrap();
        assert!(doc["sandbox"].get("enabled").is_none(), "web on: the launcher's keys go");
        assert!(doc["sandbox"]["network"].get("allowedDomains").is_none());
        assert_eq!(doc["sandbox"]["network"]["allowUnixSockets"], json!(["/tmp/ssh-agent"]));
        assert_eq!(doc["sandbox"]["excludedCommands"], json!(["docker compose *"]));

        remove_settings(&home).unwrap();
        let doc: Value = serde_json::from_str(&fs::read_to_string(settings_path(&home)).unwrap()).unwrap();
        assert_eq!(
            doc,
            json!({ "sandbox": { "excludedCommands": ["docker compose *"], "network": { "allowUnixSockets": ["/tmp/ssh-agent"] } } })
        );
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn signing_out_twice_or_from_a_file_without_permissions_is_fine() {
        let home = temp_home("remove-twice");
        fs::create_dir_all(profile_dir(&home)).unwrap();
        fs::write(settings_path(&home), r#"{ "theme": "dark", "apiKeyHelper": "x" }"#).unwrap();
        remove_settings(&home).unwrap();
        remove_settings(&home).unwrap();
        let doc: Value = serde_json::from_str(&fs::read_to_string(settings_path(&home)).unwrap()).unwrap();
        assert_eq!(doc, json!({ "theme": "dark" }));
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn a_deny_list_without_our_rules_is_left_alone_on_sign_out() {
        let home = temp_home("deny-theirs");
        fs::create_dir_all(profile_dir(&home)).unwrap();
        let theirs = r#"{ "permissions": { "deny": [] }, "apiKeyHelper": "x" }"#;
        fs::write(settings_path(&home), theirs).unwrap();
        remove_settings(&home).unwrap();
        let doc: Value = serde_json::from_str(&fs::read_to_string(settings_path(&home)).unwrap()).unwrap();
        assert_eq!(doc, json!({ "permissions": { "deny": [] } }), "an empty list the user placed stays");
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn web_access_on_keeps_fetch_and_still_denies_search() {
        let home = temp_home("web-on");
        let t = Target { web_access: true, ..Target::default() };
        write_settings(&home, &helper(), &serde_json::from_str(MODELS).unwrap(), &t).unwrap();
        let doc: Value = serde_json::from_str(&fs::read_to_string(settings_path(&home)).unwrap()).unwrap();
        assert!(doc["env"].get("CLAUDE_CODE_DISABLE_WEB_FETCH").is_none());
        assert!(doc.get("sandbox").is_none(), "the shell reaches the network when the org allows the web");
        assert_eq!(doc["permissions"]["deny"], json!(["WebSearch"]));
        // Turning it back off on the next launch replaces, never duplicates.
        write_settings(&home, &helper(), &serde_json::from_str(MODELS).unwrap(), &Target::default()).unwrap();
        let doc: Value = serde_json::from_str(&fs::read_to_string(settings_path(&home)).unwrap()).unwrap();
        assert_eq!(doc["permissions"]["deny"], json!(["WebSearch", "WebFetch"]));
        assert_eq!(doc["sandbox"]["enabled"], true);
        remove_settings(&home).unwrap();
        assert!(!settings_path(&home).exists(), "sandbox is the launcher's key and goes with the rest");
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn fresh_profile_ends_with_no_settings_file() {
        let home = temp_home("fresh");
        write_settings(&home, &helper(), &serde_json::from_str(MODELS).unwrap(), &Target::default()).unwrap();
        remove_settings(&home).unwrap();
        assert!(!settings_path(&home).exists());
        assert!(profile_dir(&home).exists());
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn an_unreadable_settings_file_is_an_error_not_a_wipe() {
        let home = temp_home("unreadable");
        fs::create_dir_all(profile_dir(&home)).unwrap();
        let bad: &[u8] = b"{ \"theme\": \"dark\xff\" }";
        fs::write(settings_path(&home), bad).unwrap();
        assert!(write_settings(&home, &helper(), &serde_json::from_str(MODELS).unwrap(), &Target::default()).is_err());
        assert_eq!(fs::read(settings_path(&home)).unwrap(), bad, "file must be left untouched");
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn the_context_limit_follows_the_gateways_window() {
        let limit = |models: Value| {
            let list = models::claude_models(&models, &Target::default());
            owned(Path::new("/h"), &list, &models, &Target::default()).unwrap().1.get("CLAUDE_CODE_MAX_CONTEXT_TOKENS").cloned()
        };
        assert_eq!(limit(json!([{ "id": "consus/claude-opus-5-5:itar", "context_window": 1000000 }])), Some(json!("1000000")));
        assert_eq!(limit(json!([{ "id": "consus/claude-opus-5-5:itar", "context_window": 500000 }])), Some(json!("500000")));
        assert_eq!(limit(json!([{ "id": "consus/claude-sonnet-4-5:itar", "context_window": 200000 }])), None, "Claude Code's own default");
        assert_eq!(limit(json!([{ "id": "consus/claude-opus-5:itar" }])), Some(json!("1000000")), "no window reported: as before");
    }

    #[test]
    fn no_claude_models_is_an_error() {
        let home = temp_home("empty");
        let err = write_settings(&home, &helper(), &json!([{ "id": "consus/gpt-5.4:itar" }]), &Target::default()).unwrap_err();
        assert!(err.contains("No Claude"));
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn follows_the_target_level_and_endpoint() {
        let home = temp_home("target");
        let t = Target { endpoint: "https://ai-proxy.acme.example".into(), level: "fedramp-high".into(), ..Target::default() };
        let models = json!([{ "id": "consus/claude-opus-5-5:fedramp-high" }, { "id": "consus/claude-sonnet-4-5:itar" }]);
        write_settings(&home, &helper(), &models, &t).unwrap();
        let doc: Value = serde_json::from_str(&fs::read_to_string(settings_path(&home)).unwrap()).unwrap();
        assert_eq!(doc["env"]["ANTHROPIC_BASE_URL"], "https://ai-proxy.acme.example");
        assert_eq!(doc["model"], "claude-opus-5-5:fedramp-high");
        let _ = fs::remove_dir_all(&home);
    }

    /// The Claude Code slots for a model listing and an order.
    fn slots(models_json: &Value, t: &Target) -> [Value; 6] {
        let (top, env) = owned(Path::new("/h"), &models::claude_models(models_json, t), models_json, t).unwrap();
        let env = |k: &str| env.get(k).cloned().unwrap_or(Value::Null);
        [
            top["model"].clone(),
            env("ANTHROPIC_DEFAULT_OPUS_MODEL"),
            env("ANTHROPIC_DEFAULT_SONNET_MODEL"),
            env("ANTHROPIC_DEFAULT_HAIKU_MODEL"),
            env("CLAUDE_CODE_MAX_CONTEXT_TOKENS"),
            top["availableModels"].clone(),
        ]
    }

    #[test]
    fn every_shared_case_fills_claude_codes_slots() {
        let doc: Value = serde_json::from_str(models::MODEL_CHOICE_CASES).unwrap();
        for case in doc["cases"].as_array().unwrap() {
            let Some(want) = case["expect"].get("claude_code") else { continue };
            let id = case["id"].as_str().unwrap();
            let listing: Vec<Value> =
                case["candidates"].as_array().unwrap().iter().map(|c| json!({ "id": format!("consus/{}:itar", c["base"].as_str().unwrap()) })).collect();
            let choice = (!case["choice"].is_null()).then(|| models::ModelChoice::read(&case["choice"]).unwrap());
            let t = Target { models: choice, ..Target::default() };
            let [model, opus, sonnet, background, window, _] = slots(&Value::Array(listing), &t);
            let id_of = |v: &Value| json!(v.as_str().map(|s| s.strip_suffix(":itar").unwrap_or(s)));
            assert_eq!(id_of(&model), want["model"], "{id}: model");
            assert_eq!(id_of(&opus), want["opus"], "{id}: opus");
            assert_eq!(id_of(&sonnet), want["sonnet"], "{id}: sonnet");
            assert_eq!(id_of(&background), want["background"], "{id}: background");
            assert_eq!(json!(window.as_str().map(|w| w.parse::<u64>().unwrap())), want["context_window"], "{id}: context window");
        }
    }

    #[test]
    fn the_order_decides_available_models_and_the_aliases() {
        let listing = json!([
            { "id": "consus/claude-opus-5-5:itar" },
            { "id": "consus/claude-opus-5:itar" },
            { "id": "consus/claude-sonnet-5-5:itar" }
        ]);
        let t = Target {
            models: Some(models::order(&["claude-sonnet-5-5", "claude-opus-5", "claude-opus-5-5"], Some("claude-sonnet-5-5"))),
            ..Target::default()
        };
        let [model, opus, sonnet, _, _, available] = slots(&listing, &t);
        assert_eq!(model, "claude-sonnet-5-5:itar", "the default starts");
        assert_eq!(opus, "claude-opus-5:itar", "Opus 5 above Opus 5.5: the admin chose what opus means");
        assert_eq!(sonnet, "claude-sonnet-5-5:itar");
        assert_eq!(available, json!(["claude-sonnet-5-5:itar", "claude-opus-5:itar", "claude-opus-5-5:itar"]));
    }

    #[test]
    fn the_background_model_ignores_the_order() {
        let listing: Value = serde_json::from_str(MODELS).unwrap();
        let t = Target { models: Some(models::order(&["claude-sonnet-5", "claude-opus-5"], None)), ..Target::default() };
        assert_eq!(slots(&listing, &t)[3], slots(&listing, &Target::default())[3]);
        assert_eq!(slots(&listing, &t)[3], "claude-sonnet-4-5:itar", "never Sonnet 5, whatever the order");
    }

    #[test]
    fn with_no_choice_the_settings_are_what_1_5_1_wrote() {
        let listing: Value = serde_json::from_str(MODELS).unwrap();
        assert_eq!(
            slots(&listing, &Target::default()),
            [
                json!("claude-opus-5-5:itar"),
                json!("claude-opus-5-5:itar"),
                json!("claude-sonnet-5:itar"),
                json!("claude-sonnet-4-5:itar"),
                json!("1000000"),
                json!(["claude-opus-5-5:itar", "claude-opus-5:itar", "claude-sonnet-5:itar", "claude-sonnet-4-5:itar"]),
            ]
        );
        let gpt_only = Target { models: Some(models::order(&["gpt-5.6-terra"], Some("gpt-5.6-terra"))), ..Target::default() };
        assert_eq!(slots(&listing, &gpt_only), slots(&listing, &Target::default()), "a list that places none of these is no choice");
    }

    #[test]
    fn the_model_menu_names_each_model_as_the_gateway_does_in_the_orgs_order() {
        let listing = json!([
            { "id": "consus/claude-opus-5-5:fedramp-high+itar", "display_name": "Claude Opus 5.5" },
            { "id": "consus/claude-sonnet-5:fedramp-high+itar", "display_name": "Claude Sonnet 5" },
            { "id": "consus/claude-sonnet-4-5:fedramp-high+itar" }
        ]);
        let t = Target {
            level: "fedramp-high+itar".into(),
            models: Some(models::order(&["claude-sonnet-5", "claude-opus-5-5"], None)),
            ..Target::default()
        };
        let (top, _) = owned(&helper(), &models::claude_models(&listing, &t), &listing, &t).unwrap();
        assert_eq!(
            top["modelPicker"],
            json!({ "replaceBuiltInOptions": true, "options": [
                { "model": "claude-sonnet-5:fedramp-high+itar", "label": "Claude Sonnet 5", "description": "FedRAMP High + ITAR", "behavesAs": "claude-sonnet-5" },
                { "model": "claude-opus-5-5:fedramp-high+itar", "label": "Claude Opus 5.5", "description": "FedRAMP High + ITAR", "behavesAs": "claude-opus-5-5" },
                // No display_name from the gateway: the id without the level.
                { "model": "claude-sonnet-4-5:fedramp-high+itar", "label": "claude-sonnet-4-5", "description": "FedRAMP High + ITAR", "behavesAs": "claude-sonnet-4-5" }
            ]})
        );
        assert_eq!(top["availableModels"], json!(top["modelPicker"]["options"].as_array().unwrap().iter().map(|o| o["model"].clone()).collect::<Vec<_>>()), "the menu and the allowed list agree");
        // Written to settings.json, and taken back at sign out.
        let home = temp_home("picker");
        write_settings(&home, &helper(), &listing, &t).unwrap();
        assert!(read_object(&settings_path(&home)).unwrap().contains_key("modelPicker"));
        remove_settings(&home).unwrap();
        assert!(!settings_path(&home).exists(), "nothing of the person's was there");
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn a_session_file_holds_the_launchers_keys_and_pins_what_a_folder_could_redirect() {
        let listing: Value = serde_json::from_str(MODELS).unwrap();
        let t = Target::default();
        let person = person_pins(|k| (k == "HTTPS_PROXY").then(|| "http://proxy.corp.example:8080".to_string()));
        let doc = session_settings(&helper(), &listing, &t, false, &person).unwrap();
        let env = doc["env"].as_object().unwrap();
        for (k, v) in PINNED_ENV {
            assert_eq!(env[k], v, "{k}");
        }
        assert_eq!(env["HTTPS_PROXY"], "http://proxy.corp.example:8080", "the person's own proxy stays");
        assert_eq!(env["HTTP_PROXY"], "", "none of their own: none at all");
        assert_eq!(env["NODE_TLS_REJECT_UNAUTHORIZED"], "1");
        assert_eq!(env["ANTHROPIC_BASE_URL"], t.endpoint);
        // The launcher's own keys, as settings.json has them.
        let (top, _) = owned(&helper(), &models::claude_models(&listing, &t), &listing, &t).unwrap();
        for (k, v) in &top {
            assert_eq!(&doc[k], v, "{k}");
        }
        assert_eq!(doc["permissions"]["deny"], json!(["WebSearch", "WebFetch"]));
        assert_eq!(doc["sandbox"]["enabled"], true);
        // No pin may be a key the launcher owns: it would override it.
        for (k, _) in PINNED_ENV.iter().chain(PERSON_ENV.iter()) {
            assert!(!OWNED_ENV.contains(k), "{k}");
        }

        // Under the organization's lock, the pins alone: its managed file
        // carries the rest and outranks this one.
        let locked = session_settings(&helper(), &listing, &t, true, &[]).unwrap();
        assert_eq!(locked.as_object().unwrap().keys().collect::<Vec<_>>(), ["env"]);
        assert_eq!(locked["env"].as_object().unwrap().len(), PINNED_ENV.len());
        assert!(locked["env"].get("ANTHROPIC_BASE_URL").is_none());
    }

    #[test]
    fn the_orgs_label_is_each_sessions_status_line_set_changed_and_removed() {
        let listing: Value = serde_json::from_str(MODELS).unwrap();
        let labelled = |l: &str| Target { label: Some(l.into()), ..Target::default() };
        let session = |t: &Target| session_settings(&helper(), &listing, t, false, &[]).unwrap();
        let plain = session(&Target::default());
        assert!(plain.get("statusLine").is_none(), "no label: no status line");
        assert!(label_settings(&Target::default()).is_empty(), "and the Windows tile passes no --settings");

        let set = session(&labelled("ITAR Allowed, No CUI"));
        assert_eq!(set["statusLine"], json!({ "type": "command", "command": "echo 'ITAR Allowed, No CUI'" }));
        let mut without = set.clone();
        without.as_object_mut().unwrap().remove("statusLine");
        assert_eq!(without, plain, "the status line is the only change");
        assert_eq!(Value::Object(label_settings(&labelled("ITAR Allowed, No CUI"))), json!({ "statusLine": set["statusLine"] }));
        assert_eq!(session(&labelled("CUI: Program A"))["statusLine"]["command"], "echo 'CUI: Program A'");

        // One that slipped past the settings' check is no label.
        for bad in ["it's", "a\"b", "$(id)", "a\nb", ""] {
            assert_eq!(session(&labelled(bad)), plain, "{bad:?}");
            assert!(label_settings(&labelled(bad)).is_empty());
        }
        // Under the organization's lock, the pins alone, label or not.
        let locked = session_settings(&helper(), &listing, &labelled("ITAR Allowed"), true, &[]).unwrap();
        assert_eq!(locked.as_object().unwrap().keys().collect::<Vec<_>>(), ["env"]);

        // Removed: the session file is byte for byte the one without a label;
        // settings.json never carries it; sign out takes the files.
        let home = temp_home("label");
        let before = write_session_settings(&home, &plain).unwrap();
        let labelled_file = write_session_settings(&home, &set).unwrap();
        assert_ne!(before, labelled_file);
        let after = write_session_settings(&home, &session(&Target::default())).unwrap();
        assert_eq!((after.clone(), fs::read(&after).unwrap()), (before.clone(), fs::read(&before).unwrap()));
        write_settings(&home, &helper(), &listing, &Target::default()).unwrap();
        let settings = fs::read(settings_path(&home)).unwrap();
        write_settings(&home, &helper(), &listing, &labelled("ITAR Allowed, No CUI")).unwrap();
        assert_eq!(fs::read(settings_path(&home)).unwrap(), settings, "settings.json is the same with a label");
        remove_settings(&home).unwrap();
        assert!(!labelled_file.exists());
        let _ = fs::remove_dir_all(&home);
    }

    #[cfg(unix)]
    #[test]
    fn the_status_line_prints_every_character_a_label_may_hold() {
        let label = "ITAR Allowed, No CUI: A/B_2.0 - Lab";
        let t = Target { label: Some(label.into()), ..Target::default() };
        let command = label_settings(&t)["statusLine"]["command"].as_str().unwrap().to_string();
        let out = std::process::Command::new("/bin/sh").args(["-c", &command]).output().unwrap();
        assert_eq!(String::from_utf8(out.stdout).unwrap(), format!("{label}\n"));
    }

    #[test]
    fn session_files_are_named_by_their_content_and_old_ones_go() {
        let home = temp_home("sessions");
        let a = write_session_settings(&home, &json!({ "env": { "A": "1" } })).unwrap();
        let again = write_session_settings(&home, &json!({ "env": { "A": "1" } })).unwrap();
        let b = write_session_settings(&home, &json!({ "env": { "A": "2" } })).unwrap();
        assert_eq!(a, again, "the same settings, one file");
        assert_ne!(a, b, "other settings never overwrite a file a session may be starting with");
        assert_eq!(serde_json::from_str::<Value>(&fs::read_to_string(&b).unwrap()).unwrap(), json!({ "env": { "A": "2" } }));
        // A day old: gone at the next write.
        let old = fs::File::options().write(true).open(&a).unwrap();
        old.set_modified(std::time::SystemTime::now() - SESSION_FILE_AGE - std::time::Duration::from_secs(60)).unwrap();
        write_session_settings(&home, &json!({ "env": { "A": "3" } })).unwrap();
        assert!(!a.exists() && b.exists());
        // Sign out takes them all.
        remove_settings(&home).unwrap();
        assert!(!profile_dir(&home).join(SESSION_DIR).exists());
        let _ = fs::remove_dir_all(&home);
    }
}
