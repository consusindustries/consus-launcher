// The e2e harness's entry point (e2e/README.md). Sets a tool up in a
// throwaway home exactly as the launcher does, with the launcher's own
// functions, and writes what the launcher would start the tool with, so the
// harness runs the real tool against a fake gateway and catches a change in
// the files or the environment. A test module, run only on request, so it is
// never in the app:
//
//   CONSUS_E2E_HOME=<temp home> CONSUS_E2E_ENDPOINT=http://127.0.0.1:<port> \
//   CONSUS_E2E_TOOL=opencode|cline|opencode-desktop \
//   CONSUS_E2E_MODELS=<GET /v1/models body> CONSUS_E2E_OUT=<launch.json> \
//   cargo test --locked --lib e2e_profile -- --ignored
//
// It never sees a key. launch.json names the variable the launcher puts the
// key in (`key_var`); the harness fills it from its own fake key.

use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

use super::*;
use crate::models::Target;

fn var(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set (see e2e/README.md)"))
}

/// The `NAME="value"` words after `export` in a script key_env_script made,
/// in order; a bare NAME (the key's variable, already set) is skipped, and
/// so is PATH, which the harness sets itself.
fn exported(script: &str) -> Vec<(String, String)> {
    let start = script.find(" export ").expect("the script exports its environment") + " export ".len();
    let end = script[start..].find("; clear;").expect("the script ends with clear; exec") + start;
    let mut rest = &script[start..end];
    let mut out = Vec::new();
    while !rest.is_empty() {
        rest = rest.trim_start();
        let name_end = rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(rest.len());
        let name = &rest[..name_end];
        assert!(!name.is_empty(), "a variable name in {script}");
        rest = &rest[name_end..];
        if let Some(after) = rest.strip_prefix("=\"") {
            let close = after.find('"').expect("a closing quote");
            if name != "PATH" {
                out.push((name.to_string(), after[..close].to_string()));
            }
            rest = &after[close + 1..];
        }
    }
    out
}

fn scrub_json(s: &Scrub) -> Value {
    json!({ "prefixes": s.prefixes, "suffixes": s.suffixes, "exact": s.exact })
}

#[test]
fn exported_reads_the_scripts_words_and_skips_path_and_the_key() {
    let p = |s: &str| PathBuf::from(s);
    let home = p("/Users/x y");
    let k = key_env(Tool::Cline, &home).unwrap();
    let script = key_env_script(&p("/w"), k.scrub, k.key_var, &p("/h"), &p("/b"), k.dir_var, &k.profile, &k.env, &p("/c"));
    let env = exported(&script);
    // Joined by the platform's own rule (the tests also run on Windows).
    assert_eq!(env[0], ("CLINE_DIR".to_string(), k.profile.display().to_string()));
    assert!(env.iter().all(|(n, _)| n != "PATH" && n != "OPENAI_API_KEY"), "{env:?}");
    assert!(env.iter().any(|(n, v)| n == "CLINE_SANDBOX" && v == "1"), "{env:?}");
}

#[test]
#[ignore]
fn e2e_profile() {
    let home = PathBuf::from(var("CONSUS_E2E_HOME"));
    let tool = var("CONSUS_E2E_TOOL");
    let body: Value = serde_json::from_str(&std::fs::read_to_string(var("CONSUS_E2E_MODELS")).unwrap()).unwrap();
    // As portal.rs: the listing's `data`.
    let models = body.get("data").cloned().unwrap_or(Value::Array(vec![]));
    let target = Target {
        endpoint: var("CONSUS_E2E_ENDPOINT").trim_end_matches('/').to_string(),
        level: crate::models::DEFAULT_LEVEL.into(),
        web_access: std::env::var("CONSUS_E2E_WEB_ACCESS").is_ok_and(|v| v == "on"),
        connectors: vec![],
        models: None,
        custom: vec![],
    };
    // The machine's real managed config, as the launcher would see it: under
    // it the launcher writes no opencode.json, and the harness says so.
    let lock = Path::new(crate::policy::policy().opencode_lock_path());
    let work = crate::claude_code::work_dir(&home);
    std::fs::create_dir_all(&work).unwrap();

    let mut out = Map::new();
    out.insert("tool".into(), json!(tool));
    out.insert("home".into(), json!(home));
    out.insert("workdir".into(), json!(work));
    out.insert("level".into(), json!(target.level));
    let env: Vec<(String, String)> = match tool.as_str() {
        "opencode" | "cline" => {
            let t = if tool == "opencode" { Tool::OpenCode } else { Tool::Cline };
            let wrote = if t == Tool::OpenCode {
                crate::opencode::write_config(&home, lock, &models, &target).unwrap()
            } else {
                crate::cline::write_config(&home, &models, &target).unwrap();
                true
            };
            out.insert("wrote_config".into(), json!(wrote));
            let k = key_env(t, &home).unwrap();
            // The script the launcher's Terminal window runs, with stand-ins
            // for the helper and the tool; its exported words are the
            // environment.
            let p = PathBuf::from;
            let script = key_env_script(&work, k.scrub, k.key_var, &p("/helper"), &p("/bin"), k.dir_var, &k.profile, &k.env, &p("/tool"));
            out.insert("profile".into(), json!(k.profile));
            out.insert("key_var".into(), json!(k.key_var));
            out.insert("scrub".into(), scrub_json(k.scrub));
            exported(&script)
        }
        "opencode-desktop" => {
            let wrote = crate::opencode_desktop::write_config(&home, lock, &models, &target).unwrap();
            out.insert("wrote_config".into(), json!(wrote));
            out.insert("profile".into(), json!(crate::opencode_desktop::profile_dir(&home)));
            out.insert("key_var".into(), json!("CONSUS_API_KEY"));
            out.insert("scrub".into(), scrub_json(&OPENCODE_DESKTOP_SCRUB));
            out.insert("app_args".into(), json!(crate::opencode_desktop::APP_ARGS));
            out.insert("engine_port".into(), json!(crate::opencode_desktop::PORT));
            opencode_desktop_env(&home).into_iter().map(|(n, v)| (n, v.to_string_lossy().into_owned())).collect()
        }
        other => panic!("unknown tool {other}: opencode, cline or opencode-desktop"),
    };
    out.insert("env".into(), Value::Array(env.into_iter().map(|(n, v)| json!([n, v])).collect()));
    std::fs::write(var("CONSUS_E2E_OUT"), serde_json::to_string_pretty(&Value::Object(out)).unwrap()).unwrap();
}
