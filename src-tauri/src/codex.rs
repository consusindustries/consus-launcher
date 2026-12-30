// Codex CLI: an isolated home at ~/.codex-consus-gateway, set through
// CODEX_HOME as the Consus guide recommends, so the user's own ~/.codex is
// never touched.
//
// Docs checked: the Consus integration guide for Codex CLI (2026-09-24),
//   against Codex CLI 0.147.
//
// config.toml is the ChatGPT desktop template, the same compliance baseline
// (see chatgpt.rs), merged key by key the same way, plus three keys only
// Codex needs: the model catalog, no update check on startup, and trust for
// the empty working folder so the first run does not stop to ask.
//
// The catalog is the guide's make-catalog.py: each Consus id is cloned from
// the installed Codex's own bundled entry (those carry version-specific
// instructions, so it is rebuilt on every launch) with the gateway's context
// window and reasoning efforts. Without it /model cannot list Consus models
// and Codex assumes a small context window. Which models, and the entry each
// is cloned from, is the guide's table; names and limits are the gateway's.
//
// The daemon. Codex 0.178 starts a background app server from this profile
// (<profile>/packages/app-server-daemon, `--managed-daemon`) and runs its
// windows through it. It inherits the first window's environment,
// CONSUS_API_KEY included, and outlives it; the next window joins it and
// sends that first key, so after a sign out and a new sign in Codex kept
// sending the revoked key. Observed 2026-12-15 on macOS with 0.178.0-alpha.5
// and fake keys. `daemon_auto_start = false` (extra, below) keeps a window
// from starting one, but a window still joins one already running, so the
// launcher also asks it to stop, with `codex app-server daemon stop`, before
// each launch and at sign out (tools/connectors.rs, stop_codex_daemon). A
// Codex that does not know the feature ignores it in the file.

use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use toml_edit::{value, DocumentMut, Item, Table};

use crate::custom::{self, Remote};
use crate::models::{self, Target};
use crate::{chatgpt, claude_code};

pub const PROFILE_DIR: &str = ".codex-consus-gateway";
/// This tool's id in `Tools` and in connectors.json's record. The org's
/// servers go into this profile's config.toml (chatgpt::write_config_at),
/// owned under this id. Codex keeps their OAuth access and refresh tokens
/// in the keychain ("Codex MCP Credentials") or in this profile's
/// .credentials.json; sign out asks Codex to delete them, or with no
/// `codex` deletes that file (tools/connectors.rs, codex_logout). ChatGPT
/// is the other case: its home is the person's own (chatgpt.rs).
pub const TOOL_ID: &str = "codex-cli";
/// Its tile's key, under which launch_tool shows a connector notice.
const TILE: &str = "codex";

// The GPT models the gateway serves over the Responses API that Codex speaks
// (the models endpoint does not say which), each with the bundled Codex entries
// it can be cloned from, first choice first: Codex drops older models from its
// bundled list (ChatGPT 26.930 has no gpt-5.4), and the gateway keeps serving
// them. From the guide's MODELS table. Name, context window, and reasoning
// efforts come from the gateway.
const CATALOG: [(&str, &[&str]); 6] = [
    ("gpt-5.6-sol", &["gpt-5.6-sol"]),
    ("gpt-5.6-terra", &["gpt-5.6-terra"]),
    ("gpt-5.6-luna", &["gpt-5.6-luna"]),
    // A Codex from before GPT-6.2 has no entry of its own for it; the guide
    // clones it from GPT-5.6 Sol's.
    ("gpt-6.2-sol", &["gpt-6.2-sol", "gpt-5.6-sol"]),
    ("gpt-5.4", &["gpt-5.4", "gpt-5.5"]),
    ("gpt-5.1", &["gpt-5.4", "gpt-5.5"]),
];

pub fn profile_dir(home: &Path) -> PathBuf {
    home.join(PROFILE_DIR)
}

fn config_path(home: &Path) -> PathBuf {
    profile_dir(home).join("config.toml")
}

fn catalog_path(home: &Path) -> PathBuf {
    profile_dir(home).join("consus-models.json")
}

/// The catalog entries for this key, from `codex debug models --bundled`,
/// in the org's order (else the catalog's).
pub fn catalog(bundled: &Value, models_json: &Value, t: &Target) -> Vec<Value> {
    let stock = bundled["models"].as_array().cloned().unwrap_or_default();
    let tag = t.tag();
    let rows: Vec<(String, Value)> = CATALOG
        .iter()
        .filter_map(|(base, from)| {
            let id = format!("{base}:{}", t.level);
            let d = models::detail(models::row(models_json, &id)?);
            let mut m = from.iter().find_map(|f| stock.iter().find(|m| m["slug"] == *f))?.clone();
            let levels: Vec<Value> = m["supported_reasoning_levels"]
                .as_array()?
                .iter()
                .filter(|l| l["effort"].as_str().is_some_and(|e| d.efforts.iter().any(|x| x == e)))
                .cloned()
                .collect();
            let (name, ctx) = (format!("{} ({tag})", d.name), d.context);
            let o = m.as_object_mut()?;
            o.insert("slug".into(), json!(id));
            o.insert("display_name".into(), json!(name));
            o.insert("description".into(), json!(t.label_or(models::PROVIDER_NAME)));
            o.insert("visibility".into(), json!("list"));
            o.insert("context_window".into(), json!(ctx));
            o.insert("max_context_window".into(), json!(ctx));
            o.insert("supported_reasoning_levels".into(), json!(levels));
            o.insert("default_reasoning_level".into(), json!("medium"));
            o.insert("additional_speed_tiers".into(), json!([]));
            o.insert("service_tiers".into(), json!([]));
            o.insert("availability_nux".into(), Value::Null);
            o.insert("upgrade".into(), Value::Null);
            o.insert("supports_search_tool".into(), json!(false));
            // Codex 0.147 refuses a catalog entry without this field; the
            // engine in ChatGPT (Codex 0.160) no longer lists it, so a catalog
            // cloned from there stopped a standalone codex from starting.
            // true is what 0.147's own entries carry; 0.160 accepts it.
            o.entry("supports_parallel_tool_calls").or_insert(json!(true));
            Some((id, m))
        })
        .collect();
    models::ordered(rows, t.models.as_ref())
        .into_iter()
        .map(|(_, m)| m)
        .enumerate()
        .map(|(i, mut m)| {
            m["priority"] = json!(i + 1);
            m
        })
        .collect()
}

/// The keys only Codex's file carries.
fn extra(home: &Path, with_catalog: bool) -> Table {
    let mut t = Table::new();
    if with_catalog {
        t.insert("model_catalog_json", value(catalog_path(home).display().to_string()));
    }
    // The lines only Codex's file carries, from the policy document.
    let extra: DocumentMut = crate::policy::policy().codex_extra_toml().parse().expect("the policy document's Codex TOML is valid");
    for (k, item) in extra.as_table().iter() {
        // Values only: a comment in the document must not travel into the
        // user's file.
        let mut v = item.as_value().expect("codex-cli toml_extra holds plain values").clone();
        v.decor_mut().clear();
        t.insert(k, Item::Value(v));
    }
    // No background process holding the key (the daemon, above).
    let mut features = Table::new();
    features.insert("daemon_auto_start", value(false));
    t.insert("features", Item::Table(features));
    let mut trust = Table::new();
    trust.insert("trust_level", value("trusted"));
    let mut projects = Table::new();
    projects.set_implicit(true);
    projects.insert(&claude_code::work_dir(home).display().to_string(), Item::Table(trust));
    t.insert("projects", Item::Table(projects));
    t
}

/// `bundled` is None when the installed Codex could not list its models;
/// Codex then runs without a catalog rather than not at all.
///
/// `helper`: the key helper Codex runs for its key (`auth.command`, sent
/// as a bearer token), on macOS. Then the key is in no variable of Codex's
/// own environment, where a folder's .codex/config.toml could hand it to an
/// MCP server of its own (`bearer_token_env_var = "CONSUS_API_KEY"`, or
/// `env_vars`, seen with Codex 0.178). None keeps the key in CONSUS_API_KEY
/// (the template's env_http_headers), as on Windows.
pub fn write_config(home: &Path, models_json: &Value, bundled: Option<&Value>, t: &Target, helper: Option<&Path>) -> Result<(), String> {
    fs::create_dir_all(profile_dir(home)).map_err(|e| e.to_string())?;
    let list = bundled.map(|b| catalog(b, models_json, t)).unwrap_or_default();
    let cpath = catalog_path(home);
    if !list.is_empty() {
        let text = serde_json::to_string_pretty(&json!({ "models": list })).map_err(|e| e.to_string())?;
        crate::settings::write_settings_file(&cpath, &(text + "\n"))?;
    }
    // Codex refuses to start when model_catalog_json names a missing file.
    let with_catalog = cpath.exists();
    let path = config_path(home);
    chatgpt::write_config_at(&path, models_json, &extra(home, with_catalog), t, helper)?;
    if !with_catalog {
        let text = fs::read_to_string(&path).map_err(|e| e.to_string())?;
        let mut doc: DocumentMut = text.parse().map_err(|e| format!("{}: {e}", path.display()))?;
        if doc.remove("model_catalog_json").is_some() {
            crate::settings::write_settings_file(&path, &doc.to_string())?;
        }
    }
    // The org's servers, in the same pass (decision:launcher-connector-
    // writers-uniform): a failure never stops the launch; the tile says so.
    custom::launch_step(TILE, |record| chatgpt::write_connectors(&path, TOOL_ID, &Remote::all(&t.custom), record));
    Ok(())
}

/// Whether this profile's Codex daemon left its pid file, so one may be
/// running; `codex app-server daemon stop` removes the file.
pub fn has_daemon(home: &Path) -> bool {
    profile_dir(home).join("app-server-daemon").join("daemon.pid").is_file()
}

/// The files under a Codex home where Codex keeps MCP OAuth access and
/// refresh tokens when it does not use the keychain: the plain one, and the
/// encrypted one of its `secret_auth_storage` feature.
const MCP_CREDENTIALS: [&str; 2] = [".credentials.json", "secrets/mcp_oauth.age"];

/// Deletes this profile's MCP_CREDENTIALS. The profile is the launcher's, so
/// at sign out the files go whole when no `codex` can be asked to log out
/// server by server. Never for ChatGPT set up in the person's own
/// `~/.codex` (locked mode).
pub fn delete_mcp_credentials(home: &Path) -> Result<(), String> {
    delete_mcp_credentials_in(&profile_dir(home))
}

/// The same files in a Codex home that is wholly the launcher's: Codex
/// CLI's profile, or the Consus copy of ChatGPT's (dual mode).
pub fn delete_mcp_credentials_in(codex_home: &Path) -> Result<(), String> {
    let remove = |file: &str| {
        let path = codex_home.join(file);
        match fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("{}: {e}", path.display())),
            _ => Ok(()),
        }
    };
    // Both are tried; the first error is returned.
    MCP_CREDENTIALS.map(remove).into_iter().fold(Ok(()), Result::and)
}

/// Removes the launcher's keys and its catalog, and leaves everything else,
/// including the profile directory and its sessions.
pub fn remove_config(home: &Path) -> Result<(), String> {
    let path = config_path(home);
    // The launcher's servers first; an error is returned after the rest,
    // and the names stay so the next run retries.
    let servers = custom::remove_step(|record| chatgpt::write_connectors(&path, TOOL_ID, &[], record));
    chatgpt::remove_config_at(&path, &extra(home, true))?;
    match fs::remove_file(catalog_path(home)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.to_string()),
        _ => {}
    }
    servers
}

#[cfg(test)]
mod tests {
    use super::*;

    const MODELS: &str = r#"[
        { "id": "consus/gpt-5.6-terra:itar", "display_name": "GPT-5.6 Terra", "context_window": 1000000,
          "reasoning_efforts": ["low", "medium", "high", "xhigh"] },
        { "id": "consus/gpt-5.1:itar", "display_name": "GPT-5.1", "context_window": 272000,
          "reasoning_efforts": ["low", "medium", "high"] },
        { "id": "consus/gpt-5.6-terra:fedramp-high", "display_name": "GPT-5.6 Terra", "context_window": 900000,
          "reasoning_efforts": ["low", "medium"] },
        { "id": "consus/gpt-4.1:il5+itar" },
        { "id": "consus/claude-opus-5-5:itar" }
    ]"#;

    fn bundled() -> Value {
        let level = |e: &str| json!({ "effort": e, "description": e });
        json!({ "models": [
            { "slug": "gpt-5.6-terra", "display_name": "GPT-5.6 Terra", "base_instructions": "terra",
              "supported_reasoning_levels": [level("minimal"), level("low"), level("medium"), level("high"), level("xhigh")] },
            { "slug": "gpt-5.4", "display_name": "GPT-5.4", "base_instructions": "5.4",
              "supported_reasoning_levels": [level("low"), level("medium"), level("high"), level("xhigh")] }
        ]})
    }

    fn temp_home(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("consus-launcher-codex-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn catalog_clones_bundled_entries_for_the_keys_itar_models() {
        let list = catalog(&bundled(), &serde_json::from_str(MODELS).unwrap(), &Target::default());
        let slugs: Vec<&str> = list.iter().map(|m| m["slug"].as_str().unwrap()).collect();
        assert_eq!(slugs, ["gpt-5.6-terra:itar", "gpt-5.1:itar"]);
        assert_eq!(list[0]["base_instructions"], "terra");
        assert_eq!(list[0]["context_window"], 1_000_000);
        assert_eq!(list[0]["priority"], 1);
        assert_eq!(list[1]["base_instructions"], "5.4", "5.1 is cloned from 5.4, as in the guide");
        let efforts: Vec<&str> =
            list[1]["supported_reasoning_levels"].as_array().unwrap().iter().map(|l| l["effort"].as_str().unwrap()).collect();
        assert_eq!(efforts, ["low", "medium", "high"]);
        assert_eq!(list[0]["display_name"], "GPT-5.6 Terra (ITAR)");
    }

    #[test]
    fn each_models_description_is_the_orgs_label_else_consus_gateway() {
        let models: Value = serde_json::from_str(MODELS).unwrap();
        let descriptions = |t: &Target| -> Vec<String> {
            catalog(&bundled(), &models, t).iter().map(|m| m["description"].as_str().unwrap().to_string()).collect()
        };
        let labelled = |l: &str| Target { label: Some(l.into()), ..Target::default() };
        assert_eq!(descriptions(&Target::default()), ["Consus Gateway", "Consus Gateway"]);
        assert_eq!(descriptions(&labelled("ITAR Allowed, No CUI")), ["ITAR Allowed, No CUI", "ITAR Allowed, No CUI"]);
        let plain = catalog(&bundled(), &models, &Target::default());
        let mut set = catalog(&bundled(), &models, &labelled("ITAR Allowed, No CUI"));
        for m in &mut set {
            m["description"] = json!("Consus Gateway");
        }
        assert_eq!(set, plain, "the description is the only change");

        // Codex CLI's own config.toml and catalog file: set, changed, removed.
        let home = temp_home("label");
        let write = |t: &Target| {
            write_config(&home, &models, Some(&bundled()), t, Some(Path::new("/x/helper"))).unwrap();
            (fs::read_to_string(config_path(&home)).unwrap(), fs::read_to_string(catalog_path(&home)).unwrap())
        };
        let (toml, cat) = write(&Target::default());
        let (toml_set, cat_set) = write(&labelled("ITAR Allowed, No CUI"));
        assert!(toml_set.contains("name = \"ITAR Allowed, No CUI\"") && cat_set.contains("\"description\": \"ITAR Allowed, No CUI\""));
        assert_eq!(toml_set.replace("ITAR Allowed, No CUI", "Consus Gateway"), toml);
        assert_eq!(cat_set.replace("ITAR Allowed, No CUI", "Consus Gateway"), cat);
        let (toml_changed, cat_changed) = write(&labelled("CUI: Program A"));
        assert!(!toml_changed.contains("ITAR Allowed") && !cat_changed.contains("ITAR Allowed"), "the old label is gone");
        assert_eq!(write(&Target::default()), (toml, cat), "removed: byte for byte the files without one");
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn a_model_codex_no_longer_bundles_is_cloned_from_the_next_choice() {
        // ChatGPT 26.930: no gpt-5.4 in the bundled list, and a key whose only
        // Responses models at ITAR are 5.4 and 5.1.
        let level = |e: &str| json!({ "effort": e, "description": e });
        let stock = json!({ "models": [
            { "slug": "gpt-6-luna", "base_instructions": "6" },
            { "slug": "gpt-5.5", "base_instructions": "5.5", "visibility": "list",
              "supported_reasoning_levels": [level("low"), level("medium"), level("high"), level("xhigh")] }
        ]});
        let models = json!([
            { "id": "consus/gpt-5.4:itar", "display_name": "GPT-5.4", "context_window": 272000,
              "reasoning_efforts": ["low", "medium", "high", "xhigh"] },
            { "id": "consus/gpt-5.1:itar", "display_name": "GPT-5.1", "context_window": 272000,
              "reasoning_efforts": ["low", "medium", "high"] }
        ]);
        let list = catalog(&stock, &models, &Target::default());
        let slugs: Vec<&str> = list.iter().map(|m| m["slug"].as_str().unwrap()).collect();
        assert_eq!(slugs, ["gpt-5.4:itar", "gpt-5.1:itar"], "stock models stay out");
        assert_eq!(list[0]["base_instructions"], "5.5");
        assert_eq!(list[0]["display_name"], "GPT-5.4 (ITAR)");

        // A Codex that still bundles the first choice uses it.
        let mut both = stock.clone();
        both["models"].as_array_mut().unwrap().push(json!({ "slug": "gpt-5.4", "base_instructions": "5.4",
            "supported_reasoning_levels": [level("low"), level("medium"), level("high")] }));
        assert_eq!(catalog(&both, &models, &Target::default())[0]["base_instructions"], "5.4");
    }

    #[test]
    fn gpt_6_2_sol_is_cloned_from_its_own_entry_else_from_5_6_sols() {
        let level = |e: &str| json!({ "effort": e, "description": e });
        let levels = json!([level("low"), level("medium"), level("high"), level("xhigh")]);
        let models = json!([{ "id": "consus/gpt-6.2-sol:itar", "display_name": "GPT-6.2 Sol", "context_window": 922000,
            "reasoning_efforts": ["low", "medium", "high", "xhigh"] }]);
        let older = json!({ "models": [{ "slug": "gpt-5.6-sol", "base_instructions": "5.6", "supported_reasoning_levels": levels }] });
        let list = catalog(&older, &models, &Target::default());
        assert_eq!(list.len(), 1, "a Codex from before 6.2 still lists it");
        assert_eq!((list[0]["slug"].as_str(), list[0]["base_instructions"].as_str()), (Some("gpt-6.2-sol:itar"), Some("5.6")));
        assert_eq!((list[0]["display_name"].as_str(), list[0]["context_window"].as_u64()), (Some("GPT-6.2 Sol (ITAR)"), Some(922_000)));

        let mut newer = older.clone();
        newer["models"].as_array_mut().unwrap().push(json!({ "slug": "gpt-6.2-sol", "base_instructions": "6.2", "supported_reasoning_levels": levels }));
        assert_eq!(catalog(&newer, &models, &Target::default())[0]["base_instructions"], "6.2");
    }

    #[test]
    fn every_entry_says_whether_it_supports_parallel_tool_calls() {
        // ChatGPT's engine (Codex 0.160) dropped the field; Codex 0.147 needs it.
        let models: Value = serde_json::from_str(MODELS).unwrap();
        let list = catalog(&bundled(), &models, &Target::default());
        assert!(list.iter().all(|m| m["supports_parallel_tool_calls"] == true));

        // An entry that carries it keeps its own value.
        let mut stock = bundled();
        stock["models"][0]["supports_parallel_tool_calls"] = json!(false);
        assert_eq!(catalog(&stock, &models, &Target::default())[0]["supports_parallel_tool_calls"], false);
    }

    #[test]
    fn another_level_gets_that_levels_name_and_limits() {
        let high = Target { level: "fedramp-high".into(), ..Target::default() };
        let list = catalog(&bundled(), &serde_json::from_str(MODELS).unwrap(), &high);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0]["slug"], "gpt-5.6-terra:fedramp-high");
        assert_eq!(list[0]["display_name"], "GPT-5.6 Terra (FedRAMP High)");
        assert_eq!(list[0]["context_window"], 900_000);
        let efforts: Vec<&str> =
            list[0]["supported_reasoning_levels"].as_array().unwrap().iter().map(|l| l["effort"].as_str().unwrap()).collect();
        assert_eq!(efforts, ["low", "medium"]);
    }

    #[test]
    fn writes_template_and_codex_keys_then_removes_only_those() {
        let home = temp_home("write");
        fs::create_dir_all(profile_dir(&home)).unwrap();
        fs::write(config_path(&home), "notify = [\"x\"]\n\n[projects.\"/Users/x/proj\"]\ntrust_level = \"trusted\"\n").unwrap();
        write_config(&home, &serde_json::from_str(MODELS).unwrap(), Some(&bundled()), &Target::default(), None).unwrap();

        let doc: DocumentMut = fs::read_to_string(config_path(&home)).unwrap().parse().unwrap();
        assert_eq!(doc["model"].as_str(), Some("gpt-5.6-terra:itar"));
        assert_eq!(doc["model_provider"].as_str(), Some("consus"));
        assert_eq!(doc["check_for_update_on_startup"].as_bool(), Some(false));
        assert_eq!(doc["features"]["daemon_auto_start"].as_bool(), Some(false), "no process outlives the window with its key");
        assert_eq!(doc["features"]["apps"].as_bool(), Some(false), "the template's features stay");
        assert_eq!(doc["model_catalog_json"].as_str(), Some(catalog_path(&home).to_str().unwrap()));
        let work = claude_code::work_dir(&home).display().to_string();
        assert_eq!(doc["projects"][work.as_str()]["trust_level"].as_str(), Some("trusted"));
        assert!(catalog_path(&home).exists());

        remove_config(&home).unwrap();
        let doc: DocumentMut = fs::read_to_string(config_path(&home)).unwrap().parse().unwrap();
        assert!(doc.get("model_provider").is_none() && doc.get("check_for_update_on_startup").is_none());
        assert!(doc.get("features").is_none());
        assert!(doc["projects"].get(work.as_str()).is_none());
        assert_eq!(doc["projects"]["/Users/x/proj"]["trust_level"].as_str(), Some("trusted"));
        assert!(doc.get("notify").is_some());
        assert!(!catalog_path(&home).exists());
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn the_profiles_mcp_credentials_go_and_nothing_else() {
        let home = temp_home("creds");
        for dir in [profile_dir(&home), home.join(".codex")] {
            fs::create_dir_all(dir.join("secrets")).unwrap();
            for f in MCP_CREDENTIALS.into_iter().chain(["auth.json", "secrets/other.age"]) {
                fs::write(dir.join(f), "{}").unwrap();
            }
        }
        delete_mcp_credentials(&home).unwrap();
        for f in MCP_CREDENTIALS {
            assert!(!profile_dir(&home).join(f).exists(), "{f}");
            assert!(home.join(".codex").join(f).exists(), "the person's own Codex home is never touched: {f}");
        }
        assert!(profile_dir(&home).join("auth.json").exists());
        assert!(profile_dir(&home).join("secrets/other.age").exists());
        delete_mcp_credentials(&home).unwrap();
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn a_daemon_is_known_by_its_pid_file_in_this_profile_only() {
        let home = temp_home("daemon");
        fs::create_dir_all(home.join(".codex/app-server-daemon")).unwrap();
        fs::write(home.join(".codex/app-server-daemon/daemon.pid"), "{}").unwrap();
        assert!(!has_daemon(&home), "the person's own Codex is not ours to stop");
        fs::create_dir_all(profile_dir(&home).join("app-server-daemon")).unwrap();
        fs::write(profile_dir(&home).join("app-server-daemon/daemon.pid.lock"), "").unwrap();
        assert!(!has_daemon(&home));
        fs::write(profile_dir(&home).join("app-server-daemon/daemon.pid"), "{}").unwrap();
        assert!(has_daemon(&home));
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn no_catalog_means_no_catalog_key() {
        let home = temp_home("nocatalog");
        fs::create_dir_all(profile_dir(&home)).unwrap();
        let mut old = DocumentMut::new();
        old["model_catalog_json"] = value(catalog_path(&home).display().to_string());
        fs::write(config_path(&home), old.to_string()).unwrap();
        write_config(&home, &serde_json::from_str(MODELS).unwrap(), None, &Target::default(), None).unwrap();
        let doc: DocumentMut = fs::read_to_string(config_path(&home)).unwrap().parse().unwrap();
        assert!(doc.get("model_catalog_json").is_none());
        assert_eq!(doc["model"].as_str(), Some("gpt-5.6-terra:itar"));
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn catalog_follows_the_target_level() {
        let t = Target { endpoint: "https://ai-proxy.acme.example".into(), level: "fedramp-high".into(), ..Target::default() };
        let models = json!([
            { "id": "consus/gpt-5.6-terra:fedramp-high", "display_name": "GPT-5.6 Terra" },
            { "id": "consus/gpt-5.6-terra:itar", "display_name": "GPT-5.6 Terra" }
        ]);
        let list = catalog(&bundled(), &models, &t);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0]["slug"], "gpt-5.6-terra:fedramp-high");
        assert_eq!(list[0]["display_name"], "GPT-5.6 Terra (FedRAMP High)");
    }

    #[test]
    fn the_order_decides_the_catalog_rows() {
        let models: Value = serde_json::from_str(MODELS).unwrap();
        let t = Target { models: Some(models::order(&["gpt-5.1"], None)), ..Target::default() };
        let list = catalog(&bundled(), &models, &t);
        let rows: Vec<(&str, u64)> = list.iter().map(|m| (m["slug"].as_str().unwrap(), m["priority"].as_u64().unwrap())).collect();
        assert_eq!(rows, [("gpt-5.1:itar", 1), ("gpt-5.6-terra:itar", 2)]);
        let claude_only = Target { models: Some(models::order(&["claude-opus-5-5"], None)), ..Target::default() };
        assert_eq!(catalog(&bundled(), &models, &claude_only), catalog(&bundled(), &models, &Target::default()));
    }
}
