// Cline CLI: an isolated folder at ~/.cline-consus-gateway, set through
// CLINE_DIR, so the user's own ~/.cline is never touched. Cline's data
// folder is then <CLINE_DIR>/data, and its provider settings
// <data>/settings/providers.json.
//
// Docs checked: the Consus integration guide for Cline (the gateway takes
//   the key as a Bearer token, so the plain OpenAI-compatible apiKey works
//   and no x-api-key header is needed); Cline's docs/cli/cli-reference.mdx
//   (`cline auth`, CLINE_DIR, CLINE_DATA_DIR) and
//   docs/enterprise-solutions/monitoring/telemetry.mdx
//   (CLINE_TELEMETRY_DISABLED), 2026-12-11.
//
// The providers.json shape and the rules for touching it are copied from
// Rapid-MLX's Cline adapter (rapid_mlx/launch/cline.py, Apache-2.0,
// https://github.com/raullenchai/Rapid-MLX): it is exactly what
// `cline auth -p openai -b <url> -k <key> -m <model>` writes; Cline treats a
// file that fails its schema as empty and overwrites it on its next save, so
// the launcher refuses to modify one it cannot parse or validate, keeps the
// shape strict (version 1, an ISO updatedAt in UTC with Z), keeps the
// entry's other fields, and keeps every other provider.
// Ollama's `ollama launch cline` (cmd/launch/cline.go, MIT,
// https://github.com/ollama/ollama) writes the same entry and likewise
// deletes a saved apiKey from it; Rapid-MLX's stricter validation is the
// one kept here.
//
// The key is not on disk. Finding: the openai-compatible provider falls back
// to an environment variable when settings carry no apiKey. Cline's SDK
// declares it with apiKeyEnv: ["OPENAI_API_KEY"]
// (sdk/packages/llms/src/providers/builtins.ts:819); the registry carries
// that into the provider's config when none is set
// (sdk/packages/llms/src/providers/registry.ts:310); the handler resolves
// the key with resolveApiKey (vendors/openai-compatible.ts:234), which reads
// apiKey, then a resolver, then each apiKeyEnv variable
// (sdk/packages/llms/src/providers/http.ts:27); and the CLI counts an
// environment key as configured (apps/cli/src/tui/utils/provider-configured.ts:50).
// So providers.json is written without apiKey (and a stale one in the
// launcher's own folder is removed, since a saved key wins over the
// environment), and the Terminal script fetches the key from the keychain
// helper into OPENAI_API_KEY in Cline's environment only, as Codex's does
// with CONSUS_API_KEY. Unlike Codex, Cline has no shell environment policy:
// commands the agent runs inherit OPENAI_API_KEY.
//
// models.dev. Cline loads the public model catalog from
// https://models.dev/api.json (DEFAULT_MODELS_CATALOG_URL,
// sdk/packages/core/src/services/llms/provider-defaults.ts:116) whenever a
// caller passes modelCatalog.loadLatestOnInit (provider-defaults.ts:953). The
// hub's session start passes it only as a default under the provider's
// stored modelCatalog (session-handlers.ts:462-465, merged with the stored
// value winning at services/local-runtime-bootstrap.ts:197-201; key in the
// schema at llms/provider-settings.ts:130-137,177), so the entry below
// carries modelCatalog.loadLatestOnInit = false. Cline 3.0.76 has no switch
// for the other callers, which hard-code it: interactive start
// (apps/cli/src/main.ts:1017-1028), the model picker
// (tui/hooks/use-model-selector.tsx:63-70, 310-318), onboarding
// (tui/views/onboarding/controller.ts:276-283) and the provider list
// (services/providers/local-provider-service.ts:189-197). Those still fetch
// it: no env variable, file cache (the cache is in memory,
// provider-defaults.ts:121,863) or URL setting reaches them.
//
// global-settings.json (<data>/settings/global-settings.json,
// shared/src/storage/paths.ts:439-444) is the person's file too: Cline's
// own settings screen writes it. The launcher merges its values into the
// file's other keys, records in MARKER what it added, and at sign-out (or
// when the org's setting changes) takes out only that. Its values are the
// policy document's:
// - Telemetry: telemetryOptOut, besides CLINE_TELEMETRY_DISABLED and
//   DO_NOT_TRACK in the environment (all three read at
//   core/src/services/global-settings.ts:230-238).
// - Web fetch: Cline's `fetch_web_content` tool fetches a URL from this
//   machine (extensions/tools/executors/web-fetch.ts:98-150), is on in act
//   and plan mode (presets.ts:29,49) and is approved without asking
//   (apps/cli/src/runtime/tool-policies.ts:3-11). A name in `disabledTools`
//   (schema, global-settings.ts:69) is taken out of every tool list a
//   session builds (filterDisabledTools, global-settings.ts:509-517, at
//   runtime/orchestration/runtime-builder.ts:98-103 and
//   session-runtime-orchestrator.ts:177-182, and for spawned agents at
//   runtime/host/local/spawn-tool.ts:146), so the model is never offered
//   it. As Claude Code's WebFetch: there unless the org turns web access on.
//   Cline 3.0.76 has no environment variable for it, and Cline reads a
//   global-settings.json it cannot parse as its defaults (fetch on), so the
//   launcher refuses to start Cline over one.
// - Web search: Cline's `web_search` is a tool the model provider runs,
//   added only for a provider that declares it (runtime-builder.ts:451-461);
//   openai-compatible declares none (llms/src/providers/builtins.ts:812-824).
//   `tools.web_search.enabled = false` (global-settings.ts:40-45,368-380)
//   turns it off in the file as well, under either web-access value.
//
// The org's label: Cline names a provider from <data>/settings/models.json,
// its registry of custom providers, which Cline's own menus write too. With
// a label the launcher puts one entry there, `openai-compatible` with the
// label as its name (models_entry), records it in MARKER, and takes it out
// when the label goes, at sign-out, or when Cline is turned off. Any other
// provider in the file stays. Without a label and nothing recorded the file
// is not read. Checked on macOS, Cline 3.0.77: /model and /settings show
// the label as the provider, and a request's body is byte for byte the one
// without it.
//
// The hub. Cline 3.0.76 runs sessions through a background "hub" daemon
// when one is up, and starts one, detached, when none is
// (spawnDetachedHubServer, sdk/packages/core/src/hub/daemon/index.ts:521-543:
// detached, unref'd). It is not stopped when the CLI exits, and it inherits
// the starting CLI's whole environment, OPENAI_API_KEY included (:481-495).
// Interactive mode uses it by default (backendMode "auto",
// apps/cli/src/runtime/interactive/session-runtime.ts:167); so a plain
// interactive run leaves a process holding the key, and the next run would
// reuse it with that key. Two switches keep the launcher's Cline out of it.
// CLINE_SESSION_BACKEND_MODE=local keeps non-interactive runs local
// (runtime/host/host.ts:17-31). CLINE_SANDBOX=1 is what Cline's own
// --data-dir sets ("isolated local state", apps/cli/src/main.ts:859-868):
// it forces the local backend for interactive runs too and skips the
// prewarm that starts a hub (session-runtime.ts:165-169,
// apps/cli/src/session/session.ts:38-51, run-agent.ts:175), and it points
// Cline's data folders at CLINE_SANDBOX_DATA_DIR
// (apps/cli/src/utils/helpers.ts:573-605), which the launch sets to this
// profile's own data folder, where they already are (data_dir below), so
// nothing moves. It is not an operating-system sandbox, and its other
// effect is that `--zen`, which hands a task to the hub, is refused
// (run-zen.ts:33). Read in 3.0.76's source, not yet observed running, so
// the launcher still stops a hub it finds, as below, in case one was
// started anyway.
// How a hub is found: the production CLI registers it in
// <CLINE_DATA_DIR or CLINE_DIR/data>/locks/hub/production.json
// (resolveProductionHubOwnerContext, hub/discovery/workspace.ts:38-45),
// a record with url, authToken and pid (hub/discovery/index.ts:24-40). The
// launcher's CLINE_DIR is its own, so that record names only the hub its
// own Cline started; the user's hub registers under ~/.cline/data.
// How it is stopped: as `cline hub stop` does (apps/cli/src/commands/
// hub.ts:59-81, stopLocalHubServerGracefully, hub/client/index.ts:1511),
// POST /shutdown with the record's authToken as a Bearer token
// (hub-websocket-server.ts:586). Only the hub holding that token obeys. If
// it is still running after that, the recorded pid is ended, but only when
// its command line is a hub daemon's (`--cline-hub-daemon`, the compiled
// CLI's marker, daemon/index.ts:77,407-409); a pid read from a file may
// have been reused. Then the record is removed.
//
// Connectors (later): Cline's MCP servers live in a separate file,
// <data>/settings/cline_mcp_settings.json (override with
// CLINE_MCP_SETTINGS_PATH); a connector writer would own entries there,
// beside this module's providers.json, through the same profile folder.

use serde_json::{json, Map, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::models::{self, Target};
use crate::pi::{by_maker, write_object};

pub const PROFILE_DIR: &str = ".cline-consus-gateway";
/// The OpenAI-compatible provider's id in Cline's SDK (`cline auth -p openai`
/// stores it under this id).
const PROVIDER: &str = "openai-compatible";
const TOKEN_SOURCES: [&str; 3] = ["manual", "oauth", "migration"];
/// What the launcher, not the person, put in global-settings.json: the
/// top-level keys, the names in `disabledTools`, and the names under `tools`.
const MARKER: &str = ".consus-launcher.json";
/// The record's list of the providers the launcher put in models.json.
const MODELS_KEY: &str = "models";

pub fn profile_dir(home: &Path) -> PathBuf {
    home.join(PROFILE_DIR)
}

/// Cline's data folder under CLINE_DIR, which the launch also names in
/// CLINE_SANDBOX_DATA_DIR (see the hub above).
pub fn data_dir(home: &Path) -> PathBuf {
    profile_dir(home).join("data")
}

fn settings_dir(home: &Path) -> PathBuf {
    data_dir(home).join("settings")
}

fn providers_path(home: &Path) -> PathBuf {
    settings_dir(home).join("providers.json")
}

fn global_settings_path(home: &Path) -> PathBuf {
    settings_dir(home).join("global-settings.json")
}

/// Cline's own registry of providers and their names, beside providers.json
/// (resolveModelsRegistryPath, local-provider-registry.ts:127-129).
fn models_path(home: &Path) -> PathBuf {
    settings_dir(home).join("models.json")
}

/// global-settings.json as an object, empty when it is missing or blank.
/// An error for anything else: Cline reads a file it cannot parse as its
/// defaults, web fetch on, and would overwrite it on its next save.
fn read_global(path: &Path) -> Result<Map<String, Value>, String> {
    let refuse = || format!("{} is not a Cline settings file the launcher understands, so it was left as it is.", path.display());
    match fs::read_to_string(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Map::new()),
        Err(e) => Err(format!("{}: {e}", path.display())),
        Ok(t) if t.trim().is_empty() => Ok(Map::new()),
        Ok(t) => match serde_json::from_str::<Value>(&t) {
            Ok(Value::Object(o)) => Ok(o),
            _ => Err(refuse()),
        },
    }
}

/// What the launcher wants in global-settings.json: top-level keys, names
/// in `disabledTools`, and entries under `tools`.
#[derive(Default)]
struct Wanted {
    keys: Map<String, Value>,
    disabled: Vec<String>,
    tools: Map<String, Value>,
}

/// The policy document's values for the org's web-access setting.
fn wanted(web_access: bool) -> Wanted {
    let policy = crate::policy::policy();
    let (disabled, tools) = policy.cline_variant(web_access);
    Wanted { keys: policy.cline_static(), disabled, tools }
}

fn strings(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_array).into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect()
}

/// Brings `doc` to `want` and returns the new record of what the launcher
/// added. A value the person already had is left unrecorded, so it stays
/// theirs; one recorded in `mark` and no longer wanted is taken out.
fn settle(doc: &mut Map<String, Value>, mark: &Map<String, Value>, want: &Wanted) -> Map<String, Value> {
    let mut keys = strings(mark.get("keys"));
    keys.retain(|k| want.keys.contains_key(k) || {
        doc.remove(k);
        false
    });
    for (k, v) in &want.keys {
        if doc.get(k) != Some(v) {
            doc.insert(k.clone(), v.clone());
            if !keys.contains(k) {
                keys.push(k.clone());
            }
        }
    }

    let mut list = strings(doc.get("disabledTools"));
    let mut disabled = strings(mark.get("disabledTools"));
    disabled.retain(|n| want.disabled.contains(n) || {
        list.retain(|x| x != n);
        false
    });
    for n in &want.disabled {
        if !list.contains(n) {
            list.push(n.clone());
            if !disabled.contains(n) {
                disabled.push(n.clone());
            }
        }
    }
    if list.is_empty() {
        doc.remove("disabledTools");
    } else {
        doc.insert("disabledTools".into(), json!(list));
    }

    let mut entries = doc.get("tools").and_then(Value::as_object).cloned().unwrap_or_default();
    let mut tools = strings(mark.get("tools"));
    tools.retain(|n| want.tools.contains_key(n) || {
        entries.remove(n);
        false
    });
    for (n, v) in &want.tools {
        if entries.get(n) != Some(v) {
            entries.insert(n.clone(), v.clone());
            if !tools.contains(n) {
                tools.push(n.clone());
            }
        }
    }
    if entries.is_empty() {
        doc.remove("tools");
    } else {
        doc.insert("tools".into(), Value::Object(entries));
    }

    let mut out = Map::new();
    for (k, names) in [("keys", keys), ("disabledTools", disabled), ("tools", tools)] {
        if !names.is_empty() {
            out.insert(k.into(), json!(names));
        }
    }
    // models.json's part of the record is settle_models', kept as it is.
    if let Some(m) = mark.get(MODELS_KEY) {
        out.insert(MODELS_KEY.into(), m.clone());
    }
    out
}

/// Writes the record, or removes it when there is nothing left in it.
fn write_mark(home: &Path, mark: Map<String, Value>) -> Result<(), String> {
    let marker = settings_dir(home).join(MARKER);
    if !mark.is_empty() {
        return write_object(&marker, mark);
    }
    match fs::remove_file(&marker) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("{}: {e}", marker.display())),
        _ => Ok(()),
    }
}

/// Whether the record says the launcher's entry is in models.json.
fn models_recorded(mark: &Map<String, Value>) -> bool {
    strings(mark.get(MODELS_KEY)).iter().any(|p| p == PROVIDER)
}

/// models.json as an object, empty when it is missing or blank. An error
/// for anything but Cline's envelope (version 1, a `providers` object):
/// Cline reads such a file as empty and would overwrite it on its next save.
fn read_models(path: &Path) -> Result<Map<String, Value>, String> {
    let refuse = || format!("{} is not a Cline models file (version 1) the launcher understands, so it was left as it is.", path.display());
    match fs::read_to_string(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Map::new()),
        Err(e) => Err(format!("{}: {e}", path.display())),
        Ok(t) if t.trim().is_empty() => Ok(Map::new()),
        Ok(t) => match serde_json::from_str::<Value>(&t) {
            Ok(Value::Object(o)) if o.get("version").is_some_and(|v| v.as_u64() == Some(1)) && o.get("providers").is_some_and(Value::is_object) => Ok(o),
            _ => Err(refuse()),
        },
    }
}

/// models.json, when the launcher has something to do there: a label to
/// show, or an entry it recorded to take out. None otherwise, so without a
/// label the file is not even read.
fn models_to_settle(home: &Path, label: Option<&str>) -> Result<Option<Map<String, Value>>, String> {
    if label.is_none() && !models_recorded(&read_mark(home)) {
        return Ok(None);
    }
    read_models(&models_path(home)).map(Some)
}

/// The launcher's entry in models.json: the built-in provider, named with
/// the org's label. Cline uses a stored entry's name only with a baseUrl
/// beside it (isCompleteProviderMetadata, sdk/packages/core/src/services/
/// providers/local-provider-registry.ts:325-332), and the entry then
/// replaces the provider's model list (registerCustomProvider, :590-644; Cline 3.0.77),
/// so it lists this key's models, as Cline's own writer stores them
/// (buildProviderModels, local-provider-service.ts:369-385: id and name
/// only). The CLI's requests take model info from the list it resolves
/// itself and from providers.json, not from this entry
/// (apps/cli/src/main.ts:1100-1118, resolveKnownModelsFromConfig in
/// handler-factory.ts:103-139), so with or without it a request is the
/// same. Limits or capabilities written here would reach only side paths
/// (the compaction summarizer's fallback, summarize-conversation.ts:83-87)
/// and change them, so none are.
fn models_entry(label: &str, t: &Target, ids: &[String]) -> Value {
    let models: Map<String, Value> = ids.iter().map(|id| (id.clone(), json!({ "id": id, "name": id }))).collect();
    json!({ "provider": { "name": label, "baseUrl": t.v1() }, "models": models })
}

/// Puts `entry` into models.json (`before`, as read), or with None takes the
/// launcher's out, leaving every other provider. The record names the entry
/// before it is written and stops naming it once it is gone, so none is ever
/// left unrecorded. A file left with no provider is removed: the launcher
/// wrote it, or Cline reads its absence the same way.
fn settle_models(home: &Path, before: Map<String, Value>, entry: Option<Value>) -> Result<(), String> {
    let path = models_path(home);
    let adding = entry.is_some();
    // An `openai-compatible` entry the record does not name is the
    // person's (Cline's own menus write it): never overwritten or removed,
    // and Cline goes without the label.
    let theirs = before.get("providers").and_then(|p| p.get(PROVIDER)).is_some();
    if theirs && !models_recorded(&read_mark(home)) {
        if adding {
            eprintln!("cline: label not shown: models.json already has an {PROVIDER} entry the launcher did not write");
        }
        return Ok(());
    }
    let mut doc = before.clone();
    if let Some(e) = entry {
        if doc.is_empty() {
            doc.insert("version".into(), json!(1));
            doc.insert("providers".into(), json!({}));
        }
        doc["providers"].as_object_mut().expect("checked by read_models").insert(PROVIDER.into(), e);
    } else if let Some(p) = doc.get_mut("providers").and_then(Value::as_object_mut) {
        p.remove(PROVIDER);
    }
    let mut mark = read_mark(home);
    if adding && !models_recorded(&mark) {
        mark.insert(MODELS_KEY.into(), json!([PROVIDER]));
        write_mark(home, mark.clone())?;
    }
    if doc != before {
        let empty = doc.get("providers").and_then(Value::as_object).is_some_and(Map::is_empty)
            && doc.keys().all(|k| k == "version" || k == "providers");
        if empty {
            fs::remove_file(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        } else {
            write_object(&path, doc)?;
        }
    }
    if !adding && mark.remove(MODELS_KEY).is_some() {
        write_mark(home, mark)?;
    }
    Ok(())
}

/// The launcher's record of what it added; empty when there is none.
fn read_mark(home: &Path) -> Map<String, Value> {
    fs::read_to_string(settings_dir(home).join(MARKER))
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default()
}

/// Writes global-settings.json and the record, each only when it changed.
/// The record goes first: a value recorded but not yet written is harmless,
/// one written but not recorded would be left behind at sign-out.
fn write_global(home: &Path, before: &Map<String, Value>, doc: Map<String, Value>, old: &Map<String, Value>, mark: Map<String, Value>) -> Result<(), String> {
    let marker = settings_dir(home).join(MARKER);
    if mark != *old && !mark.is_empty() {
        write_object(&marker, mark.clone())?;
    }
    if doc != *before {
        write_object(&global_settings_path(home), doc)?;
    }
    if mark.is_empty() && marker.exists() {
        fs::remove_file(&marker).map_err(|e| format!("{}: {e}", marker.display()))?;
    }
    Ok(())
}

/// Takes out of global-settings.json only what the launcher added.
fn undo_global(home: &Path) -> Result<(), String> {
    let old = read_mark(home);
    if old.is_empty() {
        return Ok(());
    }
    let before = read_global(&global_settings_path(home))?;
    let mut doc = before.clone();
    let mark = settle(&mut doc, &old, &Wanted::default());
    write_global(home, &before, doc, &old, mark)
}

fn no_models_message(t: &Target) -> String {
    format!("No {} models for Cline are available to this key.", t.tag())
}

/// Why Cline cannot be set up with this key, if it cannot.
pub fn no_models(models_json: &Value, t: &Target) -> Option<String> {
    models::at_level(models_json, t).is_empty().then(|| no_models_message(t))
}

/// zod's `z.string().datetime()` default: UTC with a Z, optional fraction.
fn iso_utc(s: &str) -> bool {
    let b = s.as_bytes();
    let digits = |r: std::ops::Range<usize>| b.get(r).is_some_and(|d| d.iter().all(u8::is_ascii_digit));
    let shape = b.len() >= 20
        && digits(0..4)
        && b[4] == b'-'
        && digits(5..7)
        && b[7] == b'-'
        && digits(8..10)
        && b[10] == b'T'
        && digits(11..13)
        && b[13] == b':'
        && digits(14..16)
        && b[16] == b':'
        && digits(17..19)
        && b[b.len() - 1] == b'Z';
    shape && (b.len() == 20 || (b[19] == b'.' && b.len() > 21 && digits(20..b.len() - 1)))
}

/// The structural part of Cline's stored provider settings schema that a
/// rewrite carries forward (Rapid-MLX's is_valid_providers_file).
fn valid(doc: &Map<String, Value>) -> bool {
    if doc.get("version").and_then(Value::as_u64) != Some(1) || !doc["version"].is_u64() {
        return false;
    }
    if doc.get("lastUsedProvider").is_some_and(|v| v.as_str().is_none_or(str::is_empty)) {
        return false;
    }
    if ["modes", "repairs"].iter().any(|k| doc.get(*k).is_some_and(|v| !v.is_object())) {
        return false;
    }
    let Some(providers) = doc.get("providers").and_then(Value::as_object) else {
        return false;
    };
    providers.values().all(|e| {
        e.get("settings").and_then(|s| s.get("provider")).is_some_and(Value::is_string)
            && e.get("updatedAt").and_then(Value::as_str).is_some_and(iso_utc)
            && e.get("tokenSource").is_none_or(|s| s.as_str().is_some_and(|s| TOKEN_SOURCES.contains(&s)))
    })
}

/// providers.json, or an empty object when it is missing or blank. An error
/// for anything Cline's schema would reject, so a file the launcher does not
/// understand is never rewritten (and so wiped).
fn read_providers(path: &Path) -> Result<Map<String, Value>, String> {
    let text = match fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Map::new()),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    if text.trim().is_empty() {
        return Ok(Map::new());
    }
    let refuse = || format!("{} is not a Cline providers file (version 1) the launcher understands, so it was left as it is.", path.display());
    match serde_json::from_str::<Value>(&text) {
        Ok(Value::Object(o)) if valid(&o) => Ok(o),
        _ => Err(refuse()),
    }
}

/// Now, as Cline writes it: 2026-10-06T18:08:54.038Z.
fn now_iso() -> String {
    let d = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    iso_at(d.as_secs(), d.subsec_millis())
}

/// Seconds since the epoch as an ISO time in UTC (Howard Hinnant's
/// civil_from_days).
fn iso_at(secs: u64, millis: u32) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{millis:03}Z", rem / 3600, rem % 3600 / 60, rem % 60)
}

pub fn write_config(home: &Path, models_json: &Value, t: &Target) -> Result<(), String> {
    let own = by_maker(models_json, t);
    if own.is_empty() {
        return Err(no_models_message(t));
    }
    let list = models::ordered(own, t.models.as_ref());
    let ids: Vec<String> = list.iter().map(|(id, _)| id.clone()).collect();
    let named = models::named(&list, t.models.as_ref()).map(|(id, _)| id.clone());

    // Read both files before writing either, so a bad one changes nothing.
    let path = providers_path(home);
    let mut doc = read_providers(&path)?;
    let global_before = read_global(&global_settings_path(home))?;
    let label = t.checked_label();
    let models_before = models_to_settle(home, label)?;
    if doc.is_empty() {
        // A new file follows Cline's own key order.
        doc.insert("version".into(), json!(1));
        doc.insert("lastUsedProvider".into(), json!(PROVIDER));
        doc.insert("modes".into(), json!({}));
        doc.insert("providers".into(), json!({}));
    }
    doc.entry("modes").or_insert_with(|| json!({}));
    let providers = doc["providers"].as_object_mut().expect("checked by valid()");
    let mut entry = providers.remove(PROVIDER).and_then(|e| e.as_object().cloned()).unwrap_or_default();
    let mut settings = entry.get("settings").and_then(Value::as_object).cloned().unwrap_or_default();

    // The org's named default replaces the person's pick; with none, a pick
    // of theirs that is still a Consus model stays. Else Pi's rule.
    let kept = settings.get("model").and_then(Value::as_str).filter(|m| named.is_none() && ids.iter().any(|i| i == m)).map(String::from);
    let model = kept
        .or(named)
        .or_else(|| models::start(&list, t.models.as_ref()).map(|(id, _)| id.clone()))
        .or_else(|| models::claude_models(models_json, t).into_iter().map(|m| m.id).find(|id| ids.contains(id)))
        .or_else(|| crate::chatgpt::select_model(models_json, t).filter(|id| ids.contains(id)))
        .unwrap_or_else(|| ids[0].clone());

    settings.insert("provider".into(), json!(PROVIDER));
    settings.insert("model".into(), json!(model));
    settings.insert("baseUrl".into(), json!(t.v1()));
    // A saved key wins over OPENAI_API_KEY; the key lives in the keychain.
    settings.remove("apiKey");
    // Read by the hub's session start only (see the top of this file).
    settings.insert("modelCatalog".into(), json!({ "loadLatestOnInit": false }));
    let token_source = entry.get("tokenSource").cloned().unwrap_or_else(|| json!("manual"));
    entry.insert("settings".into(), Value::Object(settings));
    entry.insert("updatedAt".into(), json!(now_iso()));
    entry.insert("tokenSource".into(), token_source);
    providers.insert(PROVIDER.into(), Value::Object(entry));
    doc.insert("lastUsedProvider".into(), json!(PROVIDER));

    fs::create_dir_all(settings_dir(home)).map_err(|e| e.to_string())?;
    write_object(&path, doc)?;
    let old = read_mark(home);
    let mut global = global_before.clone();
    let mark = settle(&mut global, &old, &wanted(t.web_access));
    write_global(home, &global_before, global, &old, mark)?;
    // The org's label as the provider's name in /model and /settings; with
    // none, only an entry the launcher recorded is taken out.
    match models_before {
        Some(before) => settle_models(home, before, label.map(|l| models_entry(l, t, &ids))),
        None => Ok(()),
    }
}

/// Removes the launcher's provider entry (and lastUsedProvider when it names
/// it), what it added to global-settings.json, and its entry in models.json
/// (the label); leaves every other
/// provider and setting, and the profile folder with its sessions. A file
/// the launcher cannot read does not keep the other from being cleaned.
pub fn remove_config(home: &Path) -> Result<(), String> {
    // Before the rest of the record goes: a models.json the launcher cannot
    // read keeps its entry recorded for the next try.
    let models = models_to_settle(home, None).and_then(|b| b.map_or(Ok(()), |b| settle_models(home, b, None)));
    let global = undo_global(home).and(models);
    let path = providers_path(home);
    let mut doc = read_providers(&path)?;
    let removed = doc.get_mut("providers").and_then(Value::as_object_mut).and_then(|p| p.remove(PROVIDER)).is_some();
    if removed {
        if doc.get("lastUsedProvider").and_then(Value::as_str) == Some(PROVIDER) {
            doc.remove("lastUsedProvider");
        }
        write_object(&path, doc)?;
    }
    global
}

/// The hub the launcher's Cline registered (see the note on the hub above).
#[derive(Debug, PartialEq)]
pub struct Hub {
    pub host: String,
    pub port: u16,
    pub token: String,
    pub pid: Option<u32>,
}

fn hub_record_path(home: &Path) -> PathBuf {
    data_dir(home).join("locks").join("hub").join("production.json")
}

/// Reads a hub record. Only a loopback hub with a token is one the launcher
/// will talk to.
pub fn parse_hub(text: &str) -> Option<Hub> {
    let v: Value = serde_json::from_str(text).ok()?;
    let host = v.get("host")?.as_str()?.trim().to_string();
    if !matches!(host.as_str(), "127.0.0.1" | "localhost" | "::1") {
        return None;
    }
    let port = u16::try_from(v.get("port")?.as_u64()?).ok().filter(|p| *p > 0)?;
    let token = v.get("authToken")?.as_str()?.trim().to_string();
    if token.is_empty() || token.contains(['\r', '\n']) {
        return None;
    }
    let pid = v.get("pid").and_then(Value::as_u64).and_then(|p| u32::try_from(p).ok()).filter(|p| *p > 1);
    Some(Hub { host, port, token, pid })
}

/// The hub registered in the launcher's profile, if any.
pub fn read_hub(home: &Path) -> Option<Hub> {
    parse_hub(&fs::read_to_string(hub_record_path(home)).ok()?)
}

/// Forgets the hub's record once it is stopped, as `cline hub stop` does.
pub fn forget_hub(home: &Path) {
    let _ = fs::remove_file(hub_record_path(home));
}

/// The request `cline hub stop` sends (requestHubShutdown).
pub fn shutdown_request(hub: &Hub) -> String {
    let host = if hub.host.contains(':') { format!("[{}]", hub.host) } else { hub.host.clone() };
    format!(
        "POST /shutdown HTTP/1.1\r\nHost: {host}:{}\r\nAuthorization: Bearer {}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        hub.port, hub.token
    )
}

/// Whether a process command line is a Cline hub daemon's: the compiled
/// CLI rerun with its marker flag.
pub fn is_hub_command(command_line: &str) -> bool {
    command_line.split_whitespace().any(|a| a.trim_matches('"') == "--cline-hub-daemon")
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

    fn temp_home(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("consus-launcher-cline-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn read(p: &Path) -> Value {
        serde_json::from_str(&fs::read_to_string(p).unwrap()).unwrap()
    }

    #[test]
    fn writes_what_cline_auth_writes_without_the_key() {
        let home = temp_home("write");
        write_config(&home, &serde_json::from_str(MODELS).unwrap(), &Target::default()).unwrap();
        let doc = read(&providers_path(&home));
        assert_eq!(doc["version"], 1);
        assert_eq!(doc["lastUsedProvider"], "openai-compatible");
        assert_eq!(doc["modes"], json!({}));
        let e = &doc["providers"]["openai-compatible"];
        assert_eq!(e["settings"], json!({ "provider": "openai-compatible", "model": "claude-opus-5-5:itar", "baseUrl": "https://api.consus.io/v1", "modelCatalog": { "loadLatestOnInit": false } }));
        assert_eq!(e["tokenSource"], "manual");
        assert!(iso_utc(e["updatedAt"].as_str().unwrap()));
        assert!(!fs::read_to_string(providers_path(&home)).unwrap().contains("apiKey"), "no key on disk");
        assert!(valid(doc.as_object().unwrap()), "what the launcher writes passes Cline's schema");
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn keeps_other_providers_and_the_users_model_pick_and_drops_a_saved_key() {
        let home = temp_home("merge");
        fs::create_dir_all(settings_dir(&home)).unwrap();
        fs::write(
            providers_path(&home),
            r#"{ "version": 1, "lastUsedProvider": "anthropic", "modes": { "plan": {} }, "providers": {
                "anthropic": { "settings": { "provider": "anthropic", "model": "x" }, "updatedAt": "2026-10-06T18:08:54.038Z", "tokenSource": "manual" },
                "openai-compatible": { "settings": { "provider": "openai-compatible", "apiKey": "old", "model": "gpt-5.4:itar", "headers": { "a": "b" } },
                    "updatedAt": "2026-10-06T18:08:54Z", "tokenSource": "migration", "extra": 1 } } }"#,
        )
        .unwrap();
        write_config(&home, &serde_json::from_str(MODELS).unwrap(), &Target::default()).unwrap();
        let doc = read(&providers_path(&home));
        assert_eq!(doc["providers"]["anthropic"]["settings"]["model"], "x");
        assert_eq!(doc["modes"], json!({ "plan": {} }));
        let e = &doc["providers"]["openai-compatible"];
        assert_eq!(e["settings"]["model"], "gpt-5.4:itar", "the person's pick stays");
        assert_eq!(e["settings"]["headers"], json!({ "a": "b" }));
        assert!(e["settings"].get("apiKey").is_none(), "a saved key would win over the environment");
        assert_eq!((e["tokenSource"].as_str(), e["extra"].as_i64()), (Some("migration"), Some(1)));
        assert_eq!(doc["lastUsedProvider"], "openai-compatible");

        remove_config(&home).unwrap();
        let doc = read(&providers_path(&home));
        assert!(doc["providers"].get("openai-compatible").is_none());
        assert_eq!(doc["providers"]["anthropic"]["settings"]["model"], "x");
        assert!(doc.get("lastUsedProvider").is_none());
        assert!(valid(doc.as_object().unwrap()));
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn a_file_clines_schema_would_reject_changes_nothing() {
        let home = temp_home("unreadable");
        fs::create_dir_all(settings_dir(&home)).unwrap();
        for bad in [
            &b"{ \"version\": 1, \"providers\": {} \xff"[..],
            br#"{ "version": 2, "providers": {} }"#,
            br#"{ "version": 1, "providers": { "x": { "settings": { "provider": "x" }, "updatedAt": "2026-10-06 18:08:54" } } }"#,
            br#"{ "version": 1, "providers": { "x": { "settings": { "provider": "x" }, "updatedAt": "2026-10-06T18:08:54Z", "tokenSource": "env" } } }"#,
            br#"[]"#,
        ] {
            fs::write(providers_path(&home), bad).unwrap();
            assert!(write_config(&home, &serde_json::from_str(MODELS).unwrap(), &Target::default()).is_err());
            assert!(remove_config(&home).is_err());
            assert_eq!(fs::read(providers_path(&home)).unwrap(), bad);
        }
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn no_models_is_an_error() {
        let home = temp_home("empty");
        let err = write_config(&home, &json!([{ "id": "consus/gemini-3-flash:il4" }]), &Target::default()).unwrap_err();
        assert!(err.contains("No ITAR models for Cline"), "{err}");
        assert!(!providers_path(&home).exists());
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn follows_the_target_level_endpoint_and_named_default() {
        let home = temp_home("target");
        let t = Target {
            endpoint: "https://ai-proxy.acme.example".into(),
            level: "fedramp-high".into(),
            models: Some(models::order(&["gpt-5.4", "claude-opus-5-5"], Some("gpt-5.4"))),
            ..Target::default()
        };
        let models = json!([
            { "id": "consus/claude-opus-5-5:fedramp-high" },
            { "id": "consus/gpt-5.4:fedramp-high" },
            { "id": "consus/claude-opus-5-5:itar" }
        ]);
        write_config(&home, &models, &t).unwrap();
        let s = &read(&providers_path(&home))["providers"]["openai-compatible"]["settings"];
        assert_eq!(s["baseUrl"], "https://ai-proxy.acme.example/v1");
        assert_eq!(s["model"], "gpt-5.4:fedramp-high");
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn times_are_what_cline_writes() {
        assert_eq!(iso_at(0, 0), "1970-01-01T00:00:00.000Z");
        assert_eq!(iso_at(1_791_310_134, 38), "2026-10-06T18:08:54.038Z");
        assert_eq!(iso_at(951_782_400, 5), "2000-02-29T00:00:00.005Z");
        assert!(iso_utc("2026-10-06T18:08:54Z") && iso_utc("2026-10-06T18:08:54.038Z"));
        assert!(!iso_utc("2026-10-06T18:08:54.Z") && !iso_utc("2026-10-06T18:08:54+00:00"));
    }

    #[test]
    fn opts_out_of_telemetry_and_undoes_only_its_own() {
        let home = temp_home("telemetry");
        let models: Value = serde_json::from_str(MODELS).unwrap();
        let on = Target { web_access: true, ..Target::default() };
        fs::create_dir_all(settings_dir(&home)).unwrap();
        fs::write(global_settings_path(&home), r#"{ "tuiTheme": "dark" }"#).unwrap();
        write_config(&home, &models, &on).unwrap();
        assert_eq!(read(&global_settings_path(&home)), json!({ "tuiTheme": "dark", "telemetryOptOut": true, "tools": { "web_search": { "enabled": false } } }));
        write_config(&home, &models, &on).unwrap();
        remove_config(&home).unwrap();
        assert_eq!(read(&global_settings_path(&home)), json!({ "tuiTheme": "dark" }));
        assert!(!settings_dir(&home).join(MARKER).exists());

        // The person's own opt-out stays at sign-out.
        fs::write(global_settings_path(&home), r#"{ "telemetryOptOut": true }"#).unwrap();
        write_config(&home, &models, &on).unwrap();
        remove_config(&home).unwrap();
        assert_eq!(read(&global_settings_path(&home)), json!({ "telemetryOptOut": true }));
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn web_fetch_follows_web_access_and_web_search_stays_off() {
        let home = temp_home("web");
        let models: Value = serde_json::from_str(MODELS).unwrap();
        let (off, on) = (Target::default(), Target { web_access: true, ..Target::default() });
        let global = || read(&global_settings_path(&home));
        let search_off = json!({ "web_search": { "enabled": false } });

        // Closed by default, in a folder Cline has never used.
        write_config(&home, &models, &off).unwrap();
        assert_eq!(global(), json!({ "telemetryOptOut": true, "disabledTools": ["fetch_web_content"], "tools": search_off }));
        // The org turns web access on: fetch comes back, search does not.
        write_config(&home, &models, &on).unwrap();
        assert_eq!(global(), json!({ "telemetryOptOut": true, "tools": search_off }));
        // And off again; the person turning fetch back on in Cline's own
        // settings lasts until the next launch.
        write_config(&home, &models, &off).unwrap();
        fs::write(global_settings_path(&home), r#"{ "telemetryOptOut": true, "tools": { "web_search": { "enabled": true } } }"#).unwrap();
        write_config(&home, &models, &off).unwrap();
        assert_eq!(global(), json!({ "telemetryOptOut": true, "disabledTools": ["fetch_web_content"], "tools": search_off }));
        remove_config(&home).unwrap();
        assert_eq!(global(), json!({}), "sign-out takes out everything the launcher added");

        // The person's own choices are kept, on and at sign-out: a tool they
        // disabled, fetch they disabled themselves, search they turned off.
        let theirs = json!({ "disabledTools": ["editor", "fetch_web_content"], "tools": search_off, "tuiTheme": "dark" });
        fs::write(global_settings_path(&home), theirs.to_string()).unwrap();
        write_config(&home, &models, &off).unwrap();
        write_config(&home, &models, &on).unwrap();
        assert_eq!(global()["disabledTools"], json!(["editor", "fetch_web_content"]), "not the launcher's to re-enable");
        remove_config(&home).unwrap();
        assert_eq!(global(), theirs);

        fs::write(global_settings_path(&home), r#"{ "disabledTools": ["editor"] }"#).unwrap();
        write_config(&home, &models, &off).unwrap();
        assert_eq!(global()["disabledTools"], json!(["editor", "fetch_web_content"]));
        write_config(&home, &models, &on).unwrap();
        assert_eq!(global()["disabledTools"], json!(["editor"]), "only the launcher's entry goes");
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn a_settings_file_cline_would_read_as_defaults_changes_nothing() {
        let home = temp_home("global-unreadable");
        let models: Value = serde_json::from_str(MODELS).unwrap();
        fs::create_dir_all(settings_dir(&home)).unwrap();
        for bad in ["[1]", "{ \"telemetryOptOut\": "] {
            fs::write(global_settings_path(&home), bad).unwrap();
            let err = write_config(&home, &models, &Target::default()).unwrap_err();
            assert!(err.contains("not a Cline settings file"), "web fetch could not be turned off: {err}");
            assert_eq!(fs::read_to_string(global_settings_path(&home)).unwrap(), bad);
            assert!(!providers_path(&home).exists(), "neither file is written");
        }
        // At sign-out the provider entry still goes, and the error is reported.
        fs::write(global_settings_path(&home), "{}").unwrap();
        write_config(&home, &models, &Target::default()).unwrap();
        fs::write(global_settings_path(&home), "[1]").unwrap();
        assert!(remove_config(&home).is_err());
        assert!(read(&providers_path(&home))["providers"].get("openai-compatible").is_none());
        let _ = fs::remove_dir_all(&home);
    }

    /// A file as written, without the time Cline's schema wants in each
    /// provider entry, which differs between any two writes.
    fn timeless(p: &Path) -> Value {
        let mut v = read(p);
        for e in v["providers"].as_object_mut().unwrap().values_mut() {
            e.as_object_mut().unwrap().remove("updatedAt");
        }
        v
    }

    fn labelled(l: &str) -> Target {
        Target { label: Some(l.into()), ..Target::default() }
    }

    #[test]
    fn the_orgs_label_names_the_provider_set_changed_and_removed() {
        let home = temp_home("label");
        let models: Value = serde_json::from_str(MODELS).unwrap();
        let mpath = models_path(&home);
        write_config(&home, &models, &Target::default()).unwrap();
        assert!(!mpath.exists(), "no label: no models.json");
        let (providers, global) = (timeless(&providers_path(&home)), fs::read(global_settings_path(&home)).unwrap());
        let mark = fs::read(settings_dir(&home).join(MARKER)).unwrap();

        write_config(&home, &models, &labelled("ITAR Allowed, No CUI")).unwrap();
        assert_eq!(
            read(&mpath),
            json!({ "version": 1, "providers": { "openai-compatible": {
                "provider": { "name": "ITAR Allowed, No CUI", "baseUrl": "https://api.consus.io/v1" },
                "models": {
                    "claude-opus-5:itar": { "id": "claude-opus-5:itar", "name": "claude-opus-5:itar" },
                    "claude-opus-5-5:itar": { "id": "claude-opus-5-5:itar", "name": "claude-opus-5-5:itar" },
                    "gpt-5.4:itar": { "id": "gpt-5.4:itar", "name": "gpt-5.4:itar" }
                } } } })
        );
        assert_eq!((timeless(&providers_path(&home)), fs::read(global_settings_path(&home)).unwrap()), (providers.clone(), global.clone()), "the rest is as without a label");
        assert_eq!(read_mark(&home)[MODELS_KEY], json!(["openai-compatible"]));

        write_config(&home, &models, &labelled("CUI: Program A")).unwrap();
        assert_eq!(read(&mpath)["providers"]["openai-compatible"]["provider"]["name"], "CUI: Program A");
        assert!(!fs::read_to_string(&mpath).unwrap().contains("ITAR Allowed"));

        write_config(&home, &models, &Target::default()).unwrap();
        assert!(!mpath.exists(), "removed: the file the launcher wrote goes");
        assert_eq!(fs::read(settings_dir(&home).join(MARKER)).unwrap(), mark, "and the record is as without a label");
        assert_eq!(timeless(&providers_path(&home)), providers);

        // Sign out with a label set takes the entry and the record.
        write_config(&home, &models, &labelled("CUI: Program A")).unwrap();
        remove_config(&home).unwrap();
        assert!(!mpath.exists());
        assert!(!settings_dir(&home).join(MARKER).exists());
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn an_openai_compatible_entry_of_the_persons_own_is_never_touched() {
        let home = temp_home("label-their-entry");
        let models: Value = serde_json::from_str(MODELS).unwrap();
        let mpath = models_path(&home);
        fs::create_dir_all(settings_dir(&home)).unwrap();
        let theirs = json!({ "version": 1, "providers": { "openai-compatible": { "provider": { "name": "My Proxy", "baseUrl": "http://localhost:4000/v1" }, "models": { "m": { "id": "m", "name": "m", "contextWindow": 32000 } } } } }).to_string();
        fs::write(&mpath, &theirs).unwrap();
        write_config(&home, &models, &labelled("ITAR Allowed, No CUI")).unwrap();
        assert_eq!(fs::read_to_string(&mpath).unwrap(), theirs, "not overwritten: Cline goes without the label");
        assert!(read_mark(&home).get(MODELS_KEY).is_none(), "and not recorded as the launcher's");
        write_config(&home, &models, &Target::default()).unwrap();
        remove_config(&home).unwrap();
        assert_eq!(fs::read_to_string(&mpath).unwrap(), theirs, "nor removed, with no label or at sign out");
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn a_provider_the_person_added_in_models_json_stays() {
        let home = temp_home("label-theirs");
        let models: Value = serde_json::from_str(MODELS).unwrap();
        let mpath = models_path(&home);
        fs::create_dir_all(settings_dir(&home)).unwrap();
        let theirs = json!({ "version": 1, "providers": { "local": { "provider": { "name": "My Ollama", "baseUrl": "http://localhost:11434/v1" }, "models": { "qwen": { "id": "qwen", "name": "qwen" } } } } });
        fs::write(&mpath, theirs.to_string()).unwrap();

        write_config(&home, &models, &Target::default()).unwrap();
        assert_eq!(fs::read_to_string(&mpath).unwrap(), theirs.to_string(), "no label: not even rewritten");
        write_config(&home, &models, &labelled("ITAR Allowed, No CUI")).unwrap();
        let doc = read(&mpath);
        assert_eq!(doc["providers"]["local"], theirs["providers"]["local"]);
        assert_eq!(doc["providers"]["openai-compatible"]["provider"]["name"], "ITAR Allowed, No CUI");
        write_config(&home, &models, &Target::default()).unwrap();
        assert_eq!(read(&mpath), theirs, "the label removed: theirs alone");
        write_config(&home, &models, &labelled("ITAR Allowed, No CUI")).unwrap();
        remove_config(&home).unwrap();
        assert_eq!(read(&mpath), theirs, "and at sign out");
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn a_label_that_slipped_past_the_check_is_no_label() {
        let home = temp_home("label-bad");
        let models: Value = serde_json::from_str(MODELS).unwrap();
        for bad in ["it's", "a\"b", "x".repeat(61).as_str(), ""] {
            write_config(&home, &models, &labelled(bad)).unwrap();
            assert!(!models_path(&home).exists(), "{bad:?}");
            assert!(read_mark(&home).get(MODELS_KEY).is_none());
        }
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn a_models_file_cline_would_read_as_empty_is_left_as_it_is() {
        let home = temp_home("label-unreadable");
        let models: Value = serde_json::from_str(MODELS).unwrap();
        let mpath = models_path(&home);
        fs::create_dir_all(settings_dir(&home)).unwrap();
        for bad in ["[1]", "{ \"version\": 2, \"providers\": {} }", "{ \"version\": 1 }", "{ torn"] {
            fs::write(&mpath, bad).unwrap();
            // Without a label it is not the launcher's to read.
            write_config(&home, &models, &Target::default()).unwrap();
            let err = write_config(&home, &models, &labelled("ITAR Allowed")).unwrap_err();
            assert!(err.contains("not a Cline models file"), "{err}");
            assert_eq!(fs::read_to_string(&mpath).unwrap(), bad);
            assert!(read_mark(&home).get(MODELS_KEY).is_none());
        }
        // Recorded, then unreadable at sign out: the rest goes, the record
        // keeps the entry for the next try, and the error is reported.
        fs::remove_file(&mpath).unwrap();
        write_config(&home, &models, &labelled("ITAR Allowed")).unwrap();
        fs::write(&mpath, "{ torn").unwrap();
        assert!(remove_config(&home).is_err());
        assert_eq!(read_mark(&home), {
            let mut m = Map::new();
            m.insert(MODELS_KEY.into(), json!(["openai-compatible"]));
            m
        });
        assert!(read(&providers_path(&home))["providers"].get("openai-compatible").is_none());
        assert_eq!(read(&global_settings_path(&home)), json!({}));
        fs::write(&mpath, models_file_with_ours()).unwrap();
        remove_config(&home).unwrap();
        assert!(!mpath.exists() && !settings_dir(&home).join(MARKER).exists(), "and the next try finishes it");
        let _ = fs::remove_dir_all(&home);
    }

    fn models_file_with_ours() -> String {
        json!({ "version": 1, "providers": { "openai-compatible": { "provider": { "name": "ITAR Allowed", "baseUrl": "https://api.consus.io/v1" } } } }).to_string()
    }

    #[test]
    fn reads_only_the_launchers_hub_record() {
        let home = temp_home("hub");
        assert_eq!(read_hub(&home), None);
        let p = home.join(".cline-consus-gateway/data/locks/hub/production.json");
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, r#"{ "hubId": "h", "host": "127.0.0.1", "port": 25463, "url": "ws://127.0.0.1:25463/hub", "authToken": "tok", "pid": 4242 }"#).unwrap();
        let hub = read_hub(&home).unwrap();
        assert_eq!(hub, Hub { host: "127.0.0.1".into(), port: 25463, token: "tok".into(), pid: Some(4242) });
        let req = shutdown_request(&hub);
        assert!(req.starts_with("POST /shutdown HTTP/1.1\r\n") && req.contains("Authorization: Bearer tok\r\n"), "{req}");
        forget_hub(&home);
        assert_eq!(read_hub(&home), None);
        assert!(!home.join(".cline/data/locks/hub/production.json").exists(), "the user's ~/.cline is not read or touched");
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn a_remote_tokenless_or_odd_record_is_not_a_hub() {
        for t in [
            r#"{ "host": "10.0.0.5", "port": 25463, "authToken": "t", "pid": 9 }"#,
            r#"{ "host": "127.0.0.1", "port": 25463, "authToken": "", "pid": 9 }"#,
            r#"{ "host": "127.0.0.1", "port": 25463, "authToken": "t\r\nX: y" }"#,
            r#"{ "host": "127.0.0.1", "port": 0, "authToken": "t" }"#,
            r#"{ "host": "127.0.0.1", "port": 70000, "authToken": "t" }"#,
            "not json",
        ] {
            assert_eq!(parse_hub(t), None, "{t}");
        }
        assert_eq!(parse_hub(r#"{ "host": "127.0.0.1", "port": 1, "authToken": "t", "pid": 1 }"#).unwrap().pid, None, "never pid 1");
    }

    #[test]
    fn only_a_hub_daemons_command_line_matches() {
        assert!(is_hub_command("/opt/homebrew/lib/node_modules/cline/bin/.cline --cline-hub-daemon --cwd /Users/x --port 25463"));
        assert!(is_hub_command(r#""C:\Users\x\AppData\Roaming\npm\node_modules\cline\bin\cline.exe" "--cline-hub-daemon" --cwd C:\x"#));
        assert!(!is_hub_command("/opt/homebrew/lib/node_modules/cline/bin/.cline"));
        assert!(!is_hub_command("cline hub stop"));
        assert!(!is_hub_command("/usr/bin/vim --cline-hub-daemon-notes"));
        assert!(!is_hub_command(""));
    }
}
