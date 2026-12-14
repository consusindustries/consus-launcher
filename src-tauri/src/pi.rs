// Pi: an isolated agent directory at ~/.pi-consus-gateway, set through
// PI_CODING_AGENT_DIR, so the user's own ~/.pi is never touched.
//
// Docs checked: the Consus integration guide for Pi (the provider settings
//   below are its example's), and Pi 0.84.1's own docs/models.md and
//   core/resolve-config-value.js (2026-09-24).
//
// Two changes from the guide. The model list is built from what the gateway
// reports for this key at the org's level (names, limits, reasoning,
// pricing), not copied from the guide's ITAR table. And x-api-key is not
// "$CONSUS_API_KEY" from the environment: it is
// "!<helper>", a command Pi runs at request time, so the key is not in the
// environment every command the agent runs inherits. The agent can still run
// the helper itself, as with Claude Code's apiKeyHelper: this keeps the key
// out of casual reach, it is not a boundary.
//
// models.json is merged by provider: only providers.consus is the launcher's.
// In settings.json the launcher sets defaultProvider and defaultModel, and
// only when the current default is not a Consus model this key still has,
// so a model the user picked in Pi survives the next launch.
//
// Connectors (decision:launcher-connectors-every-tool): the org's own remote
// servers go in mcp.json in the same folder, under `mcpServers`, merged by
// name with custom::merge_owned (owned names recorded under "pi" in
// connectors.json). Pi reads `<agent dir>/mcp.json` since 0.99.0 (its
// docs/mcp.md and extensions/mcp/cli.ts); an older Pi ignores the file.
// Streamable HTTP only, which every custom::Remote is. Slack: later (its
// callback port per tool needs the Portal and the CTO to agree first).
// Pi has no org lock (tools.rs org_policy), so this is always written.

use serde_json::{json, Map, Value};
use std::fs;
use std::path::{Path, PathBuf};

use crate::claude_code::read_object;
use crate::custom::{self, Remote};
use crate::models::{self, Target};

pub const PROFILE_DIR: &str = ".pi-consus-gateway";
const PROVIDER: &str = "consus";
/// The tool's id in connectors.json's per-tool record (tools.rs `key`).
const TOOL_ID: &str = "pi";

pub fn profile_dir(home: &Path) -> PathBuf {
    home.join(PROFILE_DIR)
}

fn models_path(home: &Path) -> PathBuf {
    profile_dir(home).join("models.json")
}

fn settings_path(home: &Path) -> PathBuf {
    profile_dir(home).join("settings.json")
}

fn mcp_path(home: &Path) -> PathBuf {
    profile_dir(home).join("mcp.json")
}

/// Where Pi keeps MCP OAuth state (client registration, access token and
/// refresh token), in plain text: `<agent dir>/mcp-auth.json`, so the
/// launcher's own folder here (Pi's extensions/mcp/oauth.ts:
/// `join(getAgentDir(), "mcp-auth.json")`).
fn mcp_auth_path(home: &Path) -> PathBuf {
    profile_dir(home).join("mcp-auth.json")
}

/// Writes a temp file and renames it over the target, so an interrupted
/// write never leaves a truncated file that would block every later launch.
pub(crate) fn write_object(path: &Path, doc: Map<String, Value>) -> Result<(), String> {
    let text = serde_json::to_string_pretty(&Value::Object(doc)).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, text + "\n")
        .and_then(|_| fs::rename(&tmp, path))
        .map_err(|e| {
            let _ = fs::remove_file(&tmp);
            format!("{}: {e}", path.display())
        })
}

/// Pi's reasoning levels, mapped onto the efforts a model takes; a level the
/// model lacks is null, so Pi does not offer it. "minimal" uses the lowest.
fn thinking_map(efforts: &[String]) -> Value {
    let has = |e: &str| efforts.iter().any(|x| x == e).then(|| e.to_string());
    json!({
        "off": "none",
        "minimal": efforts.first(),
        "low": has("low"),
        "medium": has("medium"),
        "high": has("high"),
        "xhigh": has("xhigh"),
    })
}

/// Claude first, then GPT, Gemini, Grok, and the rest, by name within each.
pub(crate) fn maker_rank(maker: &str) -> usize {
    ["anthropic", "openai", "google", "xai"].iter().position(|m| *m == maker).unwrap_or(4)
}

fn no_models_message(t: &Target) -> String {
    format!("No {} models for Pi are available to this key.", t.tag())
}

/// Why Pi cannot be set up with this key, if it cannot.
pub fn no_models(models_json: &Value, t: &Target) -> Option<String> {
    models::at_level(models_json, t).is_empty().then(|| no_models_message(t))
}

/// Every model this key has at the target level, in Pi's and Factory's own
/// order: by maker (maker_rank), then by name.
pub(crate) fn by_maker(models_json: &Value, t: &Target) -> Vec<(String, models::Detail)> {
    let mut list = models::at_level(models_json, t);
    list.sort_by(|(_, a), (_, b)| maker_rank(&a.maker).cmp(&maker_rank(&b.maker)).then(a.name.cmp(&b.name)));
    list
}

/// The guide's provider block, with one row per model in `list`.
fn provider(helper: &Path, list: &[(String, models::Detail)], t: &Target) -> Value {
    let tag = t.tag();
    let rows: Vec<Value> = list
        .iter()
        .map(|(id, d)| {
            let mut m = json!({
                "id": id,
                "name": format!("{} ({tag})", d.name),
                "reasoning": !d.efforts.is_empty(),
                "input": if d.image { json!(["text", "image"]) } else { json!(["text"]) },
                "contextWindow": d.context,
                "maxTokens": d.max_output,
                "cost": {
                    "input": d.pricing[0],
                    "output": d.pricing[1],
                    "cacheRead": d.pricing[2],
                    "cacheWrite": d.pricing[3],
                },
            });
            if !d.efforts.is_empty() {
                m["thinkingLevelMap"] = thinking_map(&d.efforts);
            }
            m
        })
        .collect();
    json!({
        "baseUrl": t.v1(),
        "api": "openai-completions",
        "apiKey": "consus",
        // Pi runs this through the shell; the path can contain a space.
        "headers": { "x-api-key": format!("!\"{}\"", crate::config::command_path(helper)) },
        "compat": {
            "supportsDeveloperRole": false,
            "supportsReasoningEffort": true,
            "thinkingFormat": "openai",
            "supportsStore": false,
            "supportsStrictMode": false,
            "maxTokensField": "max_tokens",
        },
        "models": rows,
    })
}

pub fn write_config(home: &Path, helper: &Path, models_json: &Value, t: &Target) -> Result<(), String> {
    let own = by_maker(models_json, t);
    if own.is_empty() {
        return Err(no_models_message(t));
    }
    let list = models::ordered(own, t.models.as_ref());
    let p = provider(helper, &list, t);
    let ids: Vec<String> = list.iter().map(|(id, _)| id.clone()).collect();
    // The org's named default replaces the person's pick; with none, a pick
    // of theirs that is still a Consus model stays.
    let named = models::named(&list, t.models.as_ref()).map(|(id, _)| id.clone());
    fs::create_dir_all(profile_dir(home)).map_err(|e| e.to_string())?;

    // Read both files before writing either, so a bad one changes nothing.
    let mpath = models_path(home);
    let spath = settings_path(home);
    let mut mdoc = read_object(&mpath)?;
    let mut sdoc = read_object(&spath)?;

    mdoc.entry("providers")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or_else(|| format!("{}: 'providers' is not an object", mpath.display()))?
        .insert(PROVIDER.into(), p);

    let keep = named.is_none()
        && sdoc.get("defaultProvider").and_then(Value::as_str) == Some(PROVIDER)
        && sdoc.get("defaultModel").and_then(Value::as_str).is_some_and(|m| ids.iter().any(|id| id == m));
    if !keep {
        // The org's start model; with no order, the newest Opus when the
        // key has one, else the GPT model ChatGPT would start on, else the
        // first model.
        let default = named
            .or_else(|| models::start(&list, t.models.as_ref()).map(|(id, _)| id.clone()))
            .or_else(|| models::claude_models(models_json, t).into_iter().map(|m| m.id).find(|id| ids.contains(id)))
            .or_else(|| crate::chatgpt::select_model(models_json, t).filter(|id| ids.contains(id)))
            .unwrap_or_else(|| ids[0].clone());
        sdoc.insert("defaultProvider".into(), json!(PROVIDER));
        sdoc.insert("defaultModel".into(), json!(default));
    }

    write_object(&mpath, mdoc)?;
    write_object(&spath, sdoc)?;
    // A connector that cannot be written does not stop Pi from starting.
    if let Some(record) = custom::record_path() {
        if let Err(e) = write_connectors(home, &Remote::all(&t.custom), record) {
            eprintln!("Pi connectors: {e}");
        }
    }
    Ok(())
}

/// Pi's entry for one server. With no client id Pi signs in on its own
/// (its Client ID Metadata Document, else dynamic registration), so the
/// address is enough. With the org's client id and port, the redirect is
/// the one that client was registered with for Claude Code
/// (`http://localhost:<port>/callback`): Pi's `callbackPort` alone would
/// send `http://127.0.0.1:<port>/callback`, so `callbackUrl` names it, and
/// Pi sends it as written. Pi's docs ask the two ports to match.
fn entry(r: &Remote) -> Value {
    let mut e = json!({ "url": r.url });
    if let Some(id) = &r.client_id {
        let mut oauth = json!({ "clientId": id });
        if let Some(port) = r.callback_port {
            oauth["callbackPort"] = json!(port);
            oauth["callbackUrl"] = json!(format!("http://localhost:{port}/callback"));
        }
        e["oauth"] = oauth;
    }
    e
}

/// Makes the launcher's servers in mcp.json what `remotes` says, keeping
/// every server the person added under a name of their own.
fn write_connectors(home: &Path, remotes: &[Remote], record: &Path) -> Result<(), String> {
    let path = mcp_path(home);
    custom::update(record, |r| {
        let owned = r.tools.get(TOOL_ID).cloned().unwrap_or_default();
        if owned.is_empty() && remotes.is_empty() {
            return Ok(());
        }
        let mut doc = read_object(&path)?;
        let servers = doc
            .entry("mcpServers")
            .or_insert_with(|| json!({}))
            .as_object_mut()
            .ok_or_else(|| format!("{}: 'mcpServers' is not an object", path.display()))?;
        let wanted = remotes.iter().map(|x| (x.name.clone(), entry(x))).collect();
        let now = custom::merge_owned(servers, &owned, wanted);
        fs::create_dir_all(profile_dir(home)).map_err(|e| e.to_string())?;
        write_object(&path, doc)?;
        if now.is_empty() {
            r.tools.remove(TOOL_ID);
        } else {
            r.tools.insert(TOOL_ID.into(), now);
        }
        Ok(())
    })?
}

/// Removes the launcher's servers from mcp.json and Pi's stored OAuth state
/// for them (mcp-auth.json, the same folder), at sign out and when the org
/// turns Pi off. A server of the person's own, and its sign-in, stay.
fn remove_connectors(home: &Path, record: &Path) -> Result<(), String> {
    let path = mcp_path(home);
    custom::update(record, |r| {
        let owned = r.tools.get(TOOL_ID).cloned().unwrap_or_default();
        if owned.is_empty() {
            return Ok(());
        }
        let mut urls = Vec::new();
        if path.exists() {
            let mut doc = read_object(&path)?;
            if let Some(servers) = doc.get_mut("mcpServers").and_then(Value::as_object_mut) {
                urls = owned.iter().filter_map(|n| servers.get(n)?.get("url")?.as_str().map(str::to_string)).collect();
                custom::merge_owned(servers, &owned, Vec::new());
                write_object(&path, doc)?;
            }
        }
        remove_tokens(home, &owned, &urls)?;
        r.tools.remove(TOOL_ID);
        Ok(())
    })?
}

/// Pi's namespace for a server: `mcp__<name>` with `-` as `_` (pi-mcp
/// naming.ts `mcpNamespace`).
fn namespace(name: &str) -> String {
    format!("mcp__{}", name.replace('-', "_"))
}

/// A URL as JavaScript's `String(new URL(u))` writes the common cases: a
/// lowercase scheme and host, and `/` for an empty path.
fn url_key(u: &str) -> String {
    let Some((scheme, rest)) = u.split_once("://") else {
        return u.to_string();
    };
    let (host, path) = rest.find(['/', '?', '#']).map_or((rest, "/"), |i| rest.split_at(i));
    let path = if path.starts_with('/') { path.to_string() } else { format!("/{path}") };
    format!("{}://{}{}", scheme.to_ascii_lowercase(), host.to_ascii_lowercase(), path)
}

/// Drops the stored OAuth state of `names` from mcp-auth.json, as `pi mcp
/// logout` does (oauth.ts `remove`): the key `<namespace>|<url>`, under any
/// URL, and an older Pi's key, the bare URL, for the URLs the launcher wrote.
fn remove_tokens(home: &Path, names: &[String], urls: &[String]) -> Result<(), String> {
    let path = mcp_auth_path(home);
    if !path.exists() {
        return Ok(());
    }
    let mut doc = read_object(&path)?;
    let prefixes: Vec<String> = names.iter().map(|n| format!("{}|", namespace(n))).collect();
    let legacy: Vec<String> = urls.iter().map(|u| url_key(u)).collect();
    let before = doc.len();
    doc.retain(|k, _| !prefixes.iter().any(|p| k.starts_with(p.as_str())) && !legacy.contains(k));
    if doc.len() != before {
        write_object(&path, doc)?;
    }
    Ok(())
}

/// Removes the launcher's provider and a Consus default, and leaves
/// everything else, including the profile directory and its sessions.
pub fn remove_config(home: &Path) -> Result<(), String> {
    let connectors = custom::record_path().map_or(Ok(()), |record| remove_connectors(home, record));
    remove_models(home).and(connectors)
}

fn remove_models(home: &Path) -> Result<(), String> {
    let mpath = models_path(home);
    if mpath.exists() {
        let mut doc = read_object(&mpath)?;
        let removed = doc
            .get_mut("providers")
            .and_then(Value::as_object_mut)
            .and_then(|p| p.remove(PROVIDER))
            .is_some();
        if removed {
            write_object(&mpath, doc)?;
        }
    }
    let spath = settings_path(home);
    if spath.exists() {
        let mut doc = read_object(&spath)?;
        if doc.get("defaultProvider").and_then(Value::as_str) == Some(PROVIDER) {
            doc.remove("defaultProvider");
            doc.remove("defaultModel");
            write_object(&spath, doc)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const MODELS: &str = r#"[
        { "id": "consus/claude-opus-5:itar" },
        { "id": "consus/claude-opus-5-5:itar" },
        { "id": "consus/gpt-5.4:itar" },
        { "id": "consus/gpt-5.4:il5+itar" },
        { "id": "consus/gemini-3-flash:il4" }
    ]"#;

    fn temp_home(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("consus-launcher-pi-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn helper() -> PathBuf {
        PathBuf::from("/Users/x/Library/Application Support/io.consus.launcher/pi-key-helper")
    }

    fn read(p: &Path) -> Value {
        serde_json::from_str(&fs::read_to_string(p).unwrap()).unwrap()
    }

    #[test]
    fn writes_the_guide_block_trimmed_to_the_key() {
        let home = temp_home("write");
        write_config(&home, &helper(), &serde_json::from_str(MODELS).unwrap(), &Target::default()).unwrap();
        let p = &read(&models_path(&home))["providers"]["consus"];
        let ids: Vec<&str> = p["models"].as_array().unwrap().iter().map(|m| m["id"].as_str().unwrap()).collect();
        assert_eq!(ids, ["claude-opus-5:itar", "claude-opus-5-5:itar", "gpt-5.4:itar"]);
        assert_eq!(p["baseUrl"], "https://api.consus.io/v1");
        assert_eq!(p["compat"]["maxTokensField"], "max_tokens");
        assert_eq!(p["headers"]["x-api-key"], "!\"/Users/x/Library/Application Support/io.consus.launcher/pi-key-helper\"");
        let s = read(&settings_path(&home));
        assert_eq!(s["defaultProvider"], "consus");
        assert_eq!(s["defaultModel"], "claude-opus-5-5:itar");
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn keeps_other_providers_and_the_users_model_pick() {
        let home = temp_home("merge");
        fs::create_dir_all(profile_dir(&home)).unwrap();
        fs::write(models_path(&home), r#"{ "providers": { "local": { "baseUrl": "http://localhost" } } }"#).unwrap();
        fs::write(settings_path(&home), r#"{ "theme": "dark", "defaultProvider": "consus", "defaultModel": "gpt-5.4:itar" }"#).unwrap();
        write_config(&home, &helper(), &serde_json::from_str(MODELS).unwrap(), &Target::default()).unwrap();
        let m = read(&models_path(&home));
        assert_eq!(m["providers"]["local"]["baseUrl"], "http://localhost");
        assert!(m["providers"]["consus"].is_object());
        let s = read(&settings_path(&home));
        assert_eq!(s["theme"], "dark");
        assert_eq!(s["defaultModel"], "gpt-5.4:itar");

        remove_config(&home).unwrap();
        assert_eq!(read(&models_path(&home)), json!({ "providers": { "local": { "baseUrl": "http://localhost" } } }));
        assert_eq!(read(&settings_path(&home)), json!({ "theme": "dark" }));
        assert!(profile_dir(&home).exists());
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn an_unreadable_file_changes_nothing() {
        let home = temp_home("unreadable");
        fs::create_dir_all(profile_dir(&home)).unwrap();
        let bad: &[u8] = b"{ \"theme\": \"dark\xff\" }";
        fs::write(settings_path(&home), bad).unwrap();
        assert!(write_config(&home, &helper(), &serde_json::from_str(MODELS).unwrap(), &Target::default()).is_err());
        assert_eq!(fs::read(settings_path(&home)).unwrap(), bad);
        assert!(!models_path(&home).exists(), "models.json must not be written either");
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn no_itar_models_is_an_error() {
        let home = temp_home("empty");
        let err = write_config(&home, &helper(), &json!([{ "id": "consus/gemini-3-flash:il4" }]), &Target::default()).unwrap_err();
        assert!(err.contains("No ITAR models for Pi"));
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
        write_config(&home, &helper(), &models, &t).unwrap();
        let p = &read(&models_path(&home))["providers"]["consus"];
        assert_eq!(p["baseUrl"], "https://ai-proxy.acme.example/v1");
        assert_eq!(p["models"].as_array().unwrap().len(), 1);
        assert_eq!(p["models"][0]["id"], "claude-opus-5-5:fedramp-high");
        assert_eq!(p["models"][0]["name"], "Claude Opus 5.5 (FedRAMP High)");
        assert_eq!(read(&settings_path(&home))["defaultModel"], "claude-opus-5-5:fedramp-high");
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn without_claude_the_default_is_chatgpts_model() {
        let home = temp_home("gpt-default");
        let models = json!([
            { "id": "consus/gpt-oss-120b:itar", "owned_by": "openai", "display_name": "GPT OSS 120B" },
            { "id": "consus/gpt-5.6-terra:itar", "owned_by": "openai", "display_name": "GPT-5.6 Terra" }
        ]);
        write_config(&home, &helper(), &models, &Target::default()).unwrap();
        assert_eq!(read(&settings_path(&home))["defaultModel"], "gpt-5.6-terra:itar");
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn rows_carry_the_gateways_limits_reasoning_and_pricing() {
        let models = json!([
            { "id": "consus/grok-4.6:itar", "owned_by": "xai", "display_name": "Grok 4.6", "context_window": 500000,
              "max_output_tokens": 500000, "input_modalities": ["text", "image"], "reasoning_efforts": ["low", "medium", "high", "xhigh"],
              "pricing": { "input": 2.64, "output": 7.92, "cache_read": 0.66, "cache_write": 0.0 } },
            { "id": "consus/claude-sonnet-4-5:itar", "owned_by": "anthropic", "display_name": "Claude Sonnet 4.5", "context_window": 200000,
              "max_output_tokens": 64000, "input_modalities": ["text", "image", "pdf"], "reasoning_efforts": ["low", "medium", "high"],
              "pricing": { "input": 3.6, "output": 18.0, "cache_read": 0.36, "cache_write": 4.5 } },
            { "id": "consus/gpt-4.1:itar", "owned_by": "openai", "display_name": "GPT-4.1", "context_window": 300000,
              "max_output_tokens": 32768, "input_modalities": ["text", "image"], "reasoning_efforts": [] },
            { "id": "consus/titan-embed-text-v2:itar", "owned_by": "amazon", "max_output_tokens": null }
        ]);
        let p = provider(&helper(), &by_maker(&models, &Target::default()), &Target::default());
        let rows = p["models"].as_array().unwrap();
        let ids: Vec<&str> = rows.iter().map(|m| m["id"].as_str().unwrap()).collect();
        assert_eq!(ids, ["claude-sonnet-4-5:itar", "gpt-4.1:itar", "grok-4.6:itar"], "Claude first, no embeddings");

        let sonnet = &rows[0];
        assert_eq!(sonnet["name"], "Claude Sonnet 4.5 (ITAR)");
        assert_eq!((sonnet["contextWindow"].as_u64(), sonnet["maxTokens"].as_u64()), (Some(200_000), Some(64_000)));
        assert_eq!(sonnet["input"], json!(["text", "image"]));
        assert_eq!(sonnet["cost"], json!({ "input": 3.6, "output": 18.0, "cacheRead": 0.36, "cacheWrite": 4.5 }));
        assert_eq!(
            sonnet["thinkingLevelMap"],
            json!({ "off": "none", "minimal": "low", "low": "low", "medium": "medium", "high": "high", "xhigh": null })
        );
        assert_eq!(rows[2]["thinkingLevelMap"]["xhigh"], "xhigh");
        assert_eq!(rows[2]["maxTokens"].as_u64(), Some(500_000));

        let gpt = &rows[1];
        assert_eq!(gpt["reasoning"], false);
        assert!(gpt.get("thinkingLevelMap").is_none(), "no efforts, no reasoning levels to offer");
    }

    #[test]
    fn the_order_decides_the_rows_and_a_named_default_replaces_the_pick() {
        let home = temp_home("order");
        fs::create_dir_all(profile_dir(&home)).unwrap();
        fs::write(settings_path(&home), r#"{ "defaultProvider": "consus", "defaultModel": "gpt-5.4:itar" }"#).unwrap();
        let m: Value = serde_json::from_str(MODELS).unwrap();
        let named = Target { models: Some(models::order(&["gpt-5.4", "claude-opus-5"], Some("claude-opus-5"))), ..Target::default() };
        write_config(&home, &helper(), &m, &named).unwrap();
        let ids: Vec<String> =
            read(&models_path(&home))["providers"]["consus"]["models"].as_array().unwrap().iter().map(|r| r["id"].as_str().unwrap().into()).collect();
        assert_eq!(ids, ["gpt-5.4:itar", "claude-opus-5:itar", "claude-opus-5-5:itar"]);
        assert_eq!(read(&settings_path(&home))["defaultModel"], "claude-opus-5:itar", "the org's default replaces the pick");

        fs::write(settings_path(&home), r#"{ "defaultProvider": "consus", "defaultModel": "claude-opus-5-5:itar" }"#).unwrap();
        let unnamed = Target { models: Some(models::order(&["gpt-5.4"], None)), ..Target::default() };
        write_config(&home, &helper(), &m, &unnamed).unwrap();
        assert_eq!(read(&settings_path(&home))["defaultModel"], "claude-opus-5-5:itar", "no default named: the person's pick stays");
        fs::remove_file(settings_path(&home)).unwrap();
        write_config(&home, &helper(), &m, &unnamed).unwrap();
        assert_eq!(read(&settings_path(&home))["defaultModel"], "gpt-5.4:itar", "no pick: the first of the order");
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn a_list_that_places_none_of_pis_models_leaves_it_as_it_was() {
        let m: Value = serde_json::from_str(MODELS).unwrap();
        let t = Target { models: Some(models::order(&["gemini-3-flash"], Some("gemini-3-flash"))), ..Target::default() };
        let (a, b) = (temp_home("none-a"), temp_home("none-b"));
        write_config(&a, &helper(), &m, &t).unwrap();
        write_config(&b, &helper(), &m, &Target::default()).unwrap();
        assert_eq!(read(&models_path(&a)), read(&models_path(&b)));
        assert_eq!(read(&settings_path(&a)), read(&settings_path(&b)));
        let _ = (fs::remove_dir_all(&a), fs::remove_dir_all(&b));
    }

    fn remote(name: &str, url: &str, client: Option<(&str, u16)>) -> Remote {
        Remote { name: name.into(), url: url.into(), client_id: client.map(|c| c.0.into()), callback_port: client.map(|c| c.1) }
    }

    #[test]
    fn a_connector_entry_is_the_address_and_the_orgs_client() {
        assert_eq!(entry(&remote("docs", "https://a.example/mcp", None)), json!({ "url": "https://a.example/mcp" }));
        assert_eq!(
            entry(&remote("issues", "https://b.example/mcp", Some(("abc", 3119)))),
            json!({ "url": "https://b.example/mcp",
                    "oauth": { "clientId": "abc", "callbackPort": 3119, "callbackUrl": "http://localhost:3119/callback" } })
        );
        let no_port = Remote { callback_port: None, ..remote("x", "https://c.example/mcp", Some(("id", 1))) };
        assert_eq!(entry(&no_port)["oauth"], json!({ "clientId": "id" }));
    }

    #[test]
    fn connectors_merge_with_the_persons_own_and_go_at_removal() {
        let home = temp_home("connectors");
        let record = home.join("connectors.json");
        fs::create_dir_all(profile_dir(&home)).unwrap();
        fs::write(mcp_path(&home), r#"{ "mcpServers": { "mine": { "url": "https://me.example/mcp" }, "docs": { "url": "https://me.example/docs" } }, "autoEnableCodemode": false }"#).unwrap();

        write_connectors(&home, &[remote("docs", "https://org.example/docs", None), remote("issues", "https://Org.example", Some(("abc", 3119)))], &record).unwrap();
        let m = read(&mcp_path(&home));
        assert_eq!(m["autoEnableCodemode"], false);
        assert_eq!(m["mcpServers"]["mine"]["url"], "https://me.example/mcp");
        assert_eq!(m["mcpServers"]["docs"]["url"], "https://me.example/docs", "a name the person uses stays theirs");
        assert_eq!(m["mcpServers"]["issues"]["oauth"]["clientId"], "abc");
        assert_eq!(custom::Record::load(&record).tools["pi"], ["issues"]);

        // The org drops "issues" and adds "wiki": only owned names change.
        write_connectors(&home, &[remote("wiki-pages", "https://org.example/wiki", None)], &record).unwrap();
        let m = read(&mcp_path(&home));
        assert!(m["mcpServers"].get("issues").is_none());
        assert_eq!(m["mcpServers"]["wiki-pages"]["url"], "https://org.example/wiki");
        assert_eq!(custom::Record::load(&record).tools["pi"], ["wiki-pages"]);

        // Signed in to both; removal drops only the launcher's server's state.
        fs::write(
            mcp_auth_path(&home),
            r#"{ "mcp__wiki_pages|https://org.example/wiki": { "tokens": {} },
                 "https://org.example/wiki": { "tokens": {} },
                 "mcp__mine|https://me.example/mcp": { "tokens": {} } }"#,
        )
        .unwrap();
        remove_connectors(&home, &record).unwrap();
        let m = read(&mcp_path(&home));
        assert_eq!(m["mcpServers"].as_object().unwrap().keys().collect::<Vec<_>>(), ["docs", "mine"]);
        assert_eq!(read(&mcp_auth_path(&home)), json!({ "mcp__mine|https://me.example/mcp": { "tokens": {} } }));
        assert!(!custom::Record::load(&record).tools.contains_key("pi"));
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn an_org_with_no_connectors_writes_no_mcp_json() {
        let home = temp_home("no-connectors");
        let record = home.join("connectors.json");
        write_connectors(&home, &[], &record).unwrap();
        remove_connectors(&home, &record).unwrap();
        assert!(!mcp_path(&home).exists());
        // Once owned, the last name going leaves an empty map, not the file gone.
        write_connectors(&home, &[remote("docs", "https://org.example/docs", None)], &record).unwrap();
        write_connectors(&home, &[], &record).unwrap();
        assert_eq!(read(&mcp_path(&home)), json!({ "mcpServers": {} }));
        assert!(!custom::Record::load(&record).tools.contains_key("pi"));
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn an_unreadable_mcp_json_changes_nothing() {
        let home = temp_home("bad-mcp");
        let record = home.join("connectors.json");
        fs::create_dir_all(profile_dir(&home)).unwrap();
        fs::write(mcp_path(&home), "{ nope").unwrap();
        assert!(write_connectors(&home, &[remote("docs", "https://org.example/docs", None)], &record).is_err());
        assert_eq!(fs::read_to_string(mcp_path(&home)).unwrap(), "{ nope");
        assert!(!record.exists());
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn urls_are_keyed_as_pi_keys_them() {
        assert_eq!(url_key("HTTPS://Org.Example"), "https://org.example/");
        assert_eq!(url_key("https://org.example/MCP?x=1"), "https://org.example/MCP?x=1");
        assert_eq!(url_key("https://org.example?x=1"), "https://org.example/?x=1");
        assert_eq!(namespace("wiki-pages"), "mcp__wiki_pages");
    }

    #[test]
    fn sign_out_keeps_the_record_until_pi_has_removed_its_servers() {
        let home = temp_home("sign-out");
        let record = home.join("connectors.json");
        write_connectors(&home, &[remote("docs", "https://org.example/docs", None)], &record).unwrap();
        custom::sign_out(&record, true).unwrap();
        assert_eq!(custom::Record::load(&record).tools["pi"], ["docs"], "the record stays while Pi still holds names");
        remove_connectors(&home, &record).unwrap();
        assert!(read(&mcp_path(&home))["mcpServers"].get("docs").is_none());
        custom::sign_out(&record, true).unwrap();
        assert!(!record.exists());
        let _ = fs::remove_dir_all(&home);
    }
}
