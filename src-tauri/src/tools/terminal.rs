// The terminal tools' per-tool part: what each one's Terminal window runs,
// and which inherited variables it must not see. Everything around it
// (finding, placing, tracking the window) stays in tools.rs.

use serde_json::{json, Value};
use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};

use super::*;
use crate::models::Target;
use crate::{claude_code, cline, codex, config, factory, keychain, opencode, pi};

/// Unsets, in shell, every variable whose name matches the pattern, for a
/// Terminal window, whose environment the launcher cannot set directly.
fn scrub(names: &str) -> String {
    format!("for v in $(env | grep -oE \"^({names})=\" | tr -d =); do unset \"$v\"; done;")
}

/// Which variables each terminal tool must not inherit, as prefixes,
/// suffixes and exact names. The macOS shell scrub and the Windows
/// predicates (tools/win.rs) are both built from these, so they cannot
/// disagree.
pub(crate) struct Scrub {
    pub prefixes: &'static [&'static str],
    pub suffixes: &'static [&'static str],
    pub exact: &'static [&'static str],
}

impl Scrub {
    /// The grep -E pattern the shell scrub uses.
    fn pattern(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        if !self.prefixes.is_empty() {
            parts.push(format!("({})[A-Za-z0-9_]*", self.prefixes.join("|")));
        }
        parts.extend(self.suffixes.iter().map(|s| format!("[A-Za-z0-9_]*{s}")));
        parts.extend(self.exact.iter().map(|s| s.to_string()));
        parts.join("|")
    }

    pub fn matches(&self, name: &str) -> bool {
        self.prefixes.iter().any(|p| name.starts_with(p))
            || self.suffixes.iter().any(|s| name.ends_with(s))
            || self.exact.contains(&name)
    }
}

/// The same scrub as inherited_claude_var, for Claude Code.
pub(crate) const CLAUDE_SCRUB: Scrub = Scrub { prefixes: &["CLAUDE", "ANTHROPIC"], suffixes: &[], exact: &[] };
/// Anything that could point Codex at OpenAI directly or at another home.
pub(crate) const CODEX_SCRUB: Scrub = Scrub { prefixes: &["OPENAI", "CODEX"], suffixes: &[], exact: &[] };
/// Every credential Pi would otherwise use to offer another provider's
/// models next to Consus (its env-api-keys list: *_API_KEY, the cloud SDK
/// variables, HF_TOKEN, COPILOT_GITHUB_TOKEN), and the user's own
/// CONSUS_API_KEY, which Pi does not need and the agent's shell should not see.
pub(crate) const PI_SCRUB: Scrub = Scrub {
    prefixes: &["CLAUDE", "ANTHROPIC", "AWS", "GOOGLE", "GCLOUD", "AZURE"],
    suffixes: &["_API_KEY"],
    exact: &["HF_TOKEN", "COPILOT_GITHUB_TOKEN"],
};
/// Anything that could point OpenCode at another config (OPENCODE_CONFIG,
/// OPENCODE_CONFIG_CONTENT, OPENCODE_CONFIG_DIR), loosen its permissions
/// (OPENCODE_PERMISSION, merged over the config's) or turn on its web search
/// (OPENCODE_ENABLE_EXA, OPENCODE_EXPERIMENTAL, OPENCODE_ENABLE_PARALLEL,
/// EXA_API_KEY), which the config also denies. Other providers' credentials
/// need no scrub: the config's enabled_providers loads the gateway alone.
pub(crate) const OPENCODE_SCRUB: Scrub = Scrub { prefixes: &["OPENCODE", "EXA"], suffixes: &[], exact: &[] };
/// Anything that could point Cline at another folder or settings file
/// (CLINE_DIR, CLINE_DATA_DIR, CLINE_PROVIDER_SETTINGS_PATH,
/// CLINE_MCP_SETTINGS_PATH) or another OpenAI endpoint or key; the launcher
/// sets OPENAI_API_KEY itself.
pub(crate) const CLINE_SCRUB: Scrub = Scrub { prefixes: &["CLINE", "OPENAI"], suffixes: &[], exact: &[] };
/// Anything that could point droid at another home, org source, or
/// Factory's own key (FACTORY_API_KEY).
pub(crate) const FACTORY_SCRUB: Scrub = Scrub { prefixes: &["FACTORY"], suffixes: &[], exact: &[] };
/// What VS Code, a GUI app, must not inherit: another Claude or Codex
/// session's variables, which its terminal would hand on to every command,
/// and the variables that change how the binary starts (ELECTRON_RUN_AS_NODE
/// makes it refuse --user-data-dir; VSCODE_* come from a VS Code the
/// launcher itself was started from), and the user's own CONSUS_API_KEY,
/// which the agent's terminal should not see.
pub(crate) const VSCODE_SCRUB: Scrub = Scrub {
    prefixes: &["CLAUDE", "ANTHROPIC", "OPENAI", "CODEX", "VSCODE_"],
    suffixes: &[],
    exact: &["ELECTRON_RUN_AS_NODE", "CONSUS_API_KEY"],
};

/// What the version check found for the droid binary last checked. It holds
/// until that binary changes (an update). No answer is kept only for this run
/// of the launcher, so a network that blocks Factory costs one wait, not one
/// per launch, and a restart asks again.
static FACTORY_CHECKED: Mutex<Option<(PathBuf, Signature, factory::Check)>> = Mutex::new(None);

const FACTORY_REFUSED: &str = "This droid version ignores the launcher's Factory settings, so web search would be on. Ask IT for Factory's machine-wide lock, or use another tool.";
const FACTORY_UNSURE: &str = "Couldn't confirm that this droid version keeps web search off.";

/// Whether droid reads the launcher's org-level file, asked the way the
/// Terminal window will run it: same home, same file, same folder, droid's
/// folder first on PATH, and none of the FACTORY_ variables the launcher
/// inherited.
fn factory_check(cli: &Path, work: &Path, profile: &Path, org: &Path) -> factory::Check {
    let real = fs::canonicalize(cli).unwrap_or_else(|_| cli.to_path_buf());
    let sig = signature(&real);
    if let Some((p, s, c)) = FACTORY_CHECKED.lock().unwrap().as_ref() {
        if *p == real && Some(*s) == sig {
            return *c;
        }
    }
    let bin = cli.parent().unwrap_or(Path::new("/"));
    let mut cmd = Command::new(cli);
    cmd.args(["exec", "--list-tools", "--output-format", "json"]).current_dir(work);
    for (k, _) in std::env::vars_os() {
        if k.to_str().is_some_and(|k| FACTORY_SCRUB.matches(k)) {
            cmd.env_remove(k);
        }
    }
    cmd.env("FACTORY_HOME_OVERRIDE", profile)
        .env("FACTORY_ORG_MANAGED_SETTINGS_LOCAL_PATH", org)
        .env("FACTORY_DROID_AUTO_UPDATE_ENABLED", "false")
        .env("PATH", format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default()));
    // Measured under a second; the limit is for a network that holds the
    // connection to Factory open.
    let c = factory::check(output_within(&mut cmd, Duration::from_secs(10)).as_deref());
    if let Some(sig) = sig {
        *FACTORY_CHECKED.lock().unwrap() = Some((real, sig, c));
    }
    c
}

/// Factory's Terminal script. `org` is the launcher's org-level file, or
/// None under the organization's lock.
fn factory_script(work: &Path, profile: &Path, org: Option<&Path>, bin: &Path, cli: &Path) -> String {
    let org = org.map(|o| format!(" FACTORY_ORG_MANAGED_SETTINGS_LOCAL_PATH=\"{}\"", o.display())).unwrap_or_default();
    format!(
        "cd \"{}\" || exit 1; {} export PATH=\"{}:$PATH\" FACTORY_HOME_OVERRIDE=\"{}\" FACTORY_DROID_AUTO_UPDATE_ENABLED=\"false\"{org}; clear; exec \"{}\"",
        work.display(),
        scrub(&FACTORY_SCRUB.pattern()),
        bin.display(),
        profile.display(),
        cli.display()
    )
}

/// The policy document's environment for a tool, as `NAME="value"` words
/// (its values carry no quote or dollar: policy.rs checks).
fn policy_env(id: &str) -> String {
    crate::policy::policy().env_of(id).into_iter().map(|(k, v)| format!(" {k}=\"{v}\"")).collect()
}

/// OpenCode's environment: the policy document's, and its own database
/// (opencode.rs, db_path).
fn opencode_env(home: &Path) -> String {
    let xdg: String = opencode::xdg_dirs(home).iter().map(|(k, p)| format!(" {k}=\"{}\"", p.display())).collect();
    format!("{} OPENCODE_DB=\"{}\"{xdg}", policy_env("opencode"), opencode::db_path(home).display())
}

/// Cline's environment: the policy document's, the data folder its
/// CLINE_SANDBOX names, which is the profile's own (cline.rs, the hub), and
/// OPENAI_BASE_URL, the gateway. Cline's key is in OPENAI_API_KEY, which
/// every command its agent runs inherits; an OpenAI SDK in one of them
/// sends that key to OPENAI_BASE_URL, and to api.openai.com when it is
/// unset. Naming the gateway there keeps the key from going to OpenAI.
/// The address can come from the portal's document, so one this script's
/// double quotes cannot carry is left out, not escaped.
fn cline_env(home: &Path, target: &Target) -> String {
    let base = target.v1();
    let plain = !base.chars().any(|c| matches!(c, '"' | '$' | '`' | '\\' | '\'') || c.is_control() || c.is_whitespace());
    let base_url = if plain { format!(" OPENAI_BASE_URL=\"{base}\"") } else { String::new() };
    format!("{} CLINE_SANDBOX_DATA_DIR=\"{}\"{base_url}", policy_env("cline"), cline::data_dir(home).display())
}

/// A terminal script that fetches the key from the keychain helper into
/// one variable of the tool's own environment, as Codex's does, and execs
/// the tool. No key, no tool: it would start and fail every request.
#[allow(clippy::too_many_arguments)]
fn key_env_script(work: &Path, scrub_with: &Scrub, key_var: &str, helper: &Path, bin: &Path, dir_var: &str, profile: &Path, env: &str, cli: &Path) -> String {
    format!(
        "cd \"{}\" || exit 1; {} {key_var}=\"$(\"{}\")\" || exit 1; export PATH=\"{}:$PATH\" {key_var} {dir_var}=\"{}\"{env}; clear; exec \"{}\"",
        work.display(),
        scrub(&scrub_with.pattern()),
        helper.display(),
        bin.display(),
        profile.display(),
        cli.display()
    )
}

/// How a Claude Code or Codex session starts: from the tile, in a new
/// window from the tile, or from the `consus` command in the person's own
/// terminal (command.rs). The setup is the same for all three.
pub(crate) struct Start<'a> {
    /// The folder it starts in: ~/Consus for the tile, the folder picked for
    /// a new window; None for the command, which starts where the person is.
    pub work: Option<&'a Path>,
    /// The tile's windows are cleared first; the person's own terminal is not.
    pub clear: bool,
    /// The values of claude_code::PERSON_ENV in the person's environment,
    /// pinned in Claude Code's session file; None leaves them out.
    pub person: Option<Vec<(String, String)>>,
    /// The terminal's title says Consus and the tool, and the tool leaves it
    /// (the command's; the tile's window is the launcher's own).
    pub title: bool,
}

/// `cd` into the work folder, when there is one.
fn cd(work: Option<&Path>) -> String {
    work.map(|w| format!("cd \"{}\" || exit 1; ", w.display())).unwrap_or_default()
}

/// The end of a session's script: clear, the title, and the tool with the
/// person's own arguments ("$@": none from Terminal).
fn finish(how: &Start, t: Tool, exec: &str) -> String {
    let clear = if how.clear { "clear; " } else { "" };
    let title = if how.title { format!("[ -t 1 ] && printf \"\\033]0;%s\\007\" \"Consus · {}\"; ", name(t)) } else { String::new() };
    format!("{clear}{title}exec {exec} \"$@\"")
}

/// A path the session script names in double quotes. A folder picked for a
/// new window can be named anything; one these quotes cannot carry is
/// refused, never escaped.
pub(super) fn quotable(p: &Path) -> bool {
    let s = p.to_string_lossy();
    !s.chars().any(|c| matches!(c, '"' | '$' | '`' | '\\' | '\'') || c.is_control())
}

/// What follows `exec "<pi>"` in Pi's script: ` -e "<extension>"` for the
/// org's label, nothing without one, and nothing (with a log line) for a
/// path the script's quotes cannot carry.
fn pi_label_arg(extension: Option<&Path>) -> String {
    match extension {
        Some(p) if quotable(p) => format!(" -e \"{}\"", p.display()),
        Some(_) => {
            eprintln!("pi: label not shown: the extension's path cannot be quoted in the script");
            String::new()
        }
        None => String::new(),
    }
}

/// Sets up Claude Code or Codex and returns the POSIX script that starts
/// it. The tile, a new window, and the `consus` command all come here.
pub(crate) fn session_script(host: &dyn Host, t: Tool, models: &Value, target: &Target, how: &Start) -> Result<String, String> {
    let home = host.home().ok_or("No home folder.")?;
    let helper_dir = host.config_dir().ok_or("No folder for the launcher's files.")?;
    if let Some(w) = how.work {
        if !quotable(w) {
            return Err("This folder's name has a character the launcher cannot pass to the terminal.".into());
        }
    }
    match t {
        Tool::Code => {
            let cli = cli(host, "claude").ok_or("Claude Code is not installed.")?;
            // Under the organization's policy the launcher writes nothing,
            // and removes the connectors it added before the lock came;
            // the profile folder still keeps the user's own ~/.claude apart.
            let locked = claude_code_policy();
            let helper = helper_path(&helper_dir, CODE_HELPER_NAME);
            if !locked {
                config::write_helper(&helper)?;
                claude_code::write_settings(&home, &helper, models, target)?;
            }
            launch_claude_connectors(host, &home, target, locked);
            // The settings this session starts with, which a folder's own
            // .claude/settings.json cannot override (claude_code.rs,
            // session_settings): under the lock, the pins alone.
            let session = claude_code::session_settings(&helper, models, target, locked, how.person.as_deref().unwrap_or(&[]))?;
            let session = claude_code::write_session_settings(&home, &session)?;
            if let Some(w) = how.work {
                fs::create_dir_all(w).map_err(|e| format!("{}: {e}", w.display()))?;
            }
            // The user's own ~/.claude is never involved: an isolated profile
            // and a scrubbed environment.
            let title = if how.title { " CLAUDE_CODE_DISABLE_TERMINAL_TITLE=\"1\"" } else { "" };
            Ok(format!(
                "{}{} export CLAUDE_CONFIG_DIR=\"{}\"{title}; {}",
                cd(how.work),
                scrub(&CLAUDE_SCRUB.pattern()),
                claude_code::profile_dir(&home).display(),
                finish(how, t, &format!("\"{}\" --settings \"{}\"", cli.display(), session.display()))
            ))
        }
        Tool::Codex => {
            let cli = codex_cli(host).ok_or("Codex is not installed.")?;
            keychain::get_key().ok_or("No key in the keychain. Connect first.")?;
            let helper = helper_path(&helper_dir, CODEX_HELPER_NAME);
            config::write_helper(&helper)?;
            let profile = codex::profile_dir(&home);
            fs::create_dir_all(&profile).map_err(|e| format!("{}: {e}", profile.display()))?;
            // An npm install is a Node script; its node sits next to it, and
            // an app started from Finder has no node on its PATH.
            let bin = cli.parent().ok_or("Codex is not installed.")?;
            let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default());
            // The catalog is cloned from this Codex's own model list.
            let bundled = output_within(
                Command::new(&cli)
                    .args(["debug", "models", "--bundled"])
                    .env("CODEX_HOME", &profile)
                    .env("PATH", path),
                Duration::from_secs(10),
            )
            .and_then(|s| serde_json::from_str::<Value>(&s).ok());
            if bundled.is_none() {
                host.notice(key(t), CODEX_NO_LIST);
            }
            // Codex runs the helper for the key (codex.rs, write_config).
            codex::write_config(&home, models, bundled.as_ref(), target, Some(&helper))?;
            // One left by an earlier run holds the key it started with.
            super::connectors::stop_codex_daemon(host, &home);
            if let Some(w) = how.work {
                fs::create_dir_all(w).map_err(|e| format!("{}: {e}", w.display()))?;
            }
            // Codex names the terminal after the folder; the command's title stays.
            let codex_title = if how.title { " -c \"tui.terminal_title=[]\"" } else { "" };
            // Codex runs the helper itself, so the key is in no variable a
            // folder's config could hand on, and the person's own
            // CONSUS_API_KEY is unset for the same reason. The helper is
            // run once first: no key, no Codex, which would start and fail
            // every request with no reason shown.
            Ok(format!(
                "{}{} unset CONSUS_API_KEY; \"{}\" >/dev/null || exit 1; export PATH=\"{}:$PATH\" CODEX_HOME=\"{}\"; {}",
                cd(how.work),
                scrub(&CODEX_SCRUB.pattern()),
                helper.display(),
                bin.display(),
                profile.display(),
                finish(how, t, &format!("\"{}\"{codex_title}", cli.display()))
            ))
        }
        _ => Err(format!("{} has no session of this kind.", name(t))),
    }
}

/// Configures a terminal tool and returns the POSIX script its Terminal
/// window runs. The per-tool part; everything around it is shared.
pub(super) fn terminal_script(app: &AppHandle, t: Tool, models: &Value, target: &Target, person: Option<Vec<(String, String)>>) -> Result<String, String> {
    let home = app.path().home_dir().map_err(|e| e.to_string())?;
    let helper_dir = app.path().app_config_dir().map_err(|e| e.to_string())?;
    // Both start in the same empty folder, so nothing of the user's is the
    // project: Claude Code would read ~/.claude as project settings from home.
    let work = claude_code::work_dir(&home);
    match t {
        Tool::Code | Tool::Codex => session_script(app, t, models, target, &Start { work: Some(&work), clear: true, person, title: false }),
        Tool::Pi => {
            let cli = cli(app, "pi").ok_or("Pi is not installed.")?;
            let helper = helper_path(&helper_dir, PI_HELPER_NAME);
            config::write_helper(&helper)?;
            pi::write_config(&home, &helper, models, target)?;
            // The org's label in Pi's footer, from an extension beside the
            // helper (pi.rs); without a label, no -e and no file.
            let label = pi_label_arg(pi::write_label_extension(&helper_dir, target)?.as_deref());
            fs::create_dir_all(&work).map_err(|e| format!("{}: {e}", work.display()))?;
            // pi is a Node script; the node it was installed with (nvm, the
            // installer's own) sits next to it. The policy document's PI_
            // switches turn off Pi's calls to pi.dev (install telemetry,
            // update check). Not PI_OFFLINE: that also stops Pi fetching fd
            // and ripgrep, and its find and grep tools fail without them.
            let bin = cli.parent().ok_or("Pi is not installed.")?;
            // Values are quoted like the paths beside them; the document's
            // env values carry no quote or dollar (policy.rs checks).
            let pi_env: Vec<String> =
                crate::policy::policy().pi_env().into_iter().map(|(k, v)| format!("{k}=\"{v}\"")).collect();
            Ok(format!(
                "cd \"{}\" || exit 1; {} export PATH=\"{}:$PATH\" PI_CODING_AGENT_DIR=\"{}\" {}; clear; exec \"{}\"{label}",
                work.display(),
                scrub(&PI_SCRUB.pattern()),
                bin.display(),
                pi::profile_dir(&home).display(),
                pi_env.join(" "),
                cli.display()
            ))
        }
        Tool::OpenCode => {
            let cli = cli(app, "opencode").ok_or("OpenCode is not installed.")?;
            keychain::get_key().ok_or("No key in the keychain. Connect first.")?;
            let helper = helper_path(&helper_dir, OPENCODE_HELPER_NAME);
            config::write_helper(&helper)?;
            // Under the organization's managed config this writes nothing.
            opencode::write_config(&home, Path::new(crate::policy::policy().opencode_lock_path()), models, target)?;
            fs::create_dir_all(&work).map_err(|e| format!("{}: {e}", work.display()))?;
            // An npm install is a Node script; its node sits next to it.
            let bin = cli.parent().ok_or("OpenCode is not installed.")?;
            let profile = opencode::profile_dir(&home);
            Ok(key_env_script(&work, &OPENCODE_SCRUB, "CONSUS_API_KEY", &helper, bin, "OPENCODE_CONFIG_DIR", &profile, &opencode_env(&home), &cli))
        }
        Tool::Cline => {
            let cli = cli(app, "cline").ok_or("Cline is not installed.")?;
            keychain::get_key().ok_or("No key in the keychain. Connect first.")?;
            let helper = helper_path(&helper_dir, CLINE_HELPER_NAME);
            config::write_helper(&helper)?;
            cline::write_config(&home, models, target)?;
            // A hub left by an earlier run holds the key it started with.
            super::stop_cline_hub(&home);
            fs::create_dir_all(&work).map_err(|e| format!("{}: {e}", work.display()))?;
            let bin = cli.parent().ok_or("Cline is not installed.")?;
            let profile = cline::profile_dir(&home);
            // Cline's openai-compatible provider reads the key from
            // OPENAI_API_KEY when providers.json has none (cline.rs).
            Ok(key_env_script(&work, &CLINE_SCRUB, "OPENAI_API_KEY", &helper, bin, "CLINE_DIR", &profile, &cline_env(&home, target), &cli))
        }
        Tool::Factory => {
            let cli = cli(app, "droid").ok_or("Factory is not installed.")?;
            let bin = cli.parent().ok_or("Factory is not installed.")?;
            let profile = factory::profile_dir(&home);
            fs::create_dir_all(&work).map_err(|e| format!("{}: {e}", work.display()))?;
            // Under the organization's lock the launcher writes nothing and
            // names no org-level file: the lock is the whole policy.
            let org = if factory_policy() {
                None
            } else {
                let helper = helper_path(&helper_dir, FACTORY_HELPER_NAME);
                config::write_helper(&helper)?;
                factory::write_config(&home, &helper, models, target)?;
                let org = factory::org_path(&home);
                match factory_check(&cli, &work, &profile, &org) {
                    factory::Check::Refuse => return Err(FACTORY_REFUSED.into()),
                    factory::Check::Unknown => {
                        let _ = app.emit("tool-notice", json!({ "tool": key(t), "message": FACTORY_UNSURE }));
                    }
                    factory::Check::Pass => {}
                }
                Some(org)
            };
            Ok(factory_script(&work, &profile, org.as_deref(), bin, &cli))
        }
        Tool::Desktop | Tool::ChatGpt | Tool::VsCode => Err(format!("{} is not a terminal tool.", name(t))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A home with a stand-in `claude`, as the command or a tile sees it.
    struct FakeHost(PathBuf);
    impl Host for FakeHost {
        fn home(&self) -> Option<PathBuf> {
            Some(self.0.clone())
        }
        fn config_dir(&self) -> Option<PathBuf> {
            Some(self.0.join("conf"))
        }
        fn notice(&self, _tool: &str, _message: &str) {}
    }

    #[test]
    fn pis_script_passes_the_label_extension_only_when_there_is_one() {
        let ext = Path::new("/Users/x/Library/Application Support/io.consus.launcher/pi-label-extension.js");
        assert_eq!(pi_label_arg(Some(ext)), " -e \"/Users/x/Library/Application Support/io.consus.launcher/pi-label-extension.js\"");
        assert_eq!(pi_label_arg(None), "", "no label: the command line is as before");
        assert_eq!(pi_label_arg(Some(Path::new("/Users/$(id)/pi-label-extension.js"))), "", "unquotable: no label rather than a broken line");
    }

    #[test]
    fn a_folder_name_the_script_cannot_quote_is_refused() {
        for ok in ["/Users/x/src/my project", "/Users/x/Документы", "/Users/x/a&b;c"] {
            assert!(quotable(Path::new(ok)), "{ok}");
        }
        for bad in ["/Users/x/a\"b", "/Users/x/$(id)", "/Users/x/`id`", "/Users/x/a\\b", "/Users/x/it's", "/Users/x/a\nb"] {
            assert!(!quotable(Path::new(bad)), "{bad}");
        }
        let home = std::env::temp_dir().join(format!("consus-launcher-quote-{}", std::process::id()));
        let how = Start { work: Some(Path::new("/tmp/$(id)")), clear: true, person: None, title: false };
        let err = session_script(&FakeHost(home), Tool::Code, &json!([]), &Target::default(), &how).unwrap_err();
        assert!(err.contains("cannot pass"), "{err}");
    }

    #[cfg(unix)]
    #[test]
    fn claude_codes_script_starts_with_the_session_file_where_it_is_asked_to() {
        if claude_code_policy() {
            return; // this Mac has the organization's lock; the script differs
        }
        let home = std::env::temp_dir().join(format!("consus-launcher-session-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        fs::create_dir_all(home.join(".local/bin")).unwrap();
        fs::write(home.join(".local/bin/claude"), "").unwrap();
        let models = json!([{ "id": "consus/claude-opus-5-5:itar" }]);
        let host = FakeHost(home.clone());
        let p = |s: &Path| s.display().to_string();
        let profile = claude_code::profile_dir(&home);

        // The command: where the person is, their arguments, a title, no clear.
        let person = Some(claude_code::person_pins(|_| None));
        let cmd = session_script(&host, Tool::Code, &models, &Target::default(), &Start { work: None, clear: false, person, title: true }).unwrap();
        assert!(cmd.starts_with("for v in $(env | grep -oE \"^((CLAUDE|ANTHROPIC)[A-Za-z0-9_]*)=\""), "no cd: {cmd}");
        assert!(cmd.contains(&format!(" export CLAUDE_CONFIG_DIR=\"{}\" CLAUDE_CODE_DISABLE_TERMINAL_TITLE=\"1\"; ", p(&profile))), "{cmd}");
        assert!(cmd.contains("[ -t 1 ] && printf \"\\033]0;%s\\007\" \"Consus · Claude Code\"; "), "{cmd}");
        let session = cmd.split("--settings \"").nth(1).and_then(|r| r.split('"').next()).map(PathBuf::from).unwrap();
        assert!(session.starts_with(profile.join("consus-sessions")) && session.is_file(), "{}", session.display());
        assert!(cmd.ends_with(&format!("exec \"{}\" --settings \"{}\" \"$@\"", p(&home.join(".local/bin/claude")), p(&session))), "{cmd}");
        assert!(!cmd.contains("clear;") && !cmd.contains('\''), "{cmd}");
        let doc: Value = serde_json::from_str(&fs::read_to_string(&session).unwrap()).unwrap();
        assert_eq!(doc["env"]["HTTPS_PROXY"], "", "the command pins the person's proxy variables");

        // The tile: ~/Consus, cleared, no title of its own, nothing from "$@".
        let work = claude_code::work_dir(&home);
        let tile = session_script(&host, Tool::Code, &models, &Target::default(), &Start { work: Some(&work), clear: true, person: None, title: false }).unwrap();
        assert!(tile.starts_with(&format!("cd \"{}\" || exit 1; ", p(&work))), "{tile}");
        assert!(tile.contains("; clear; exec ") && !tile.contains("printf") && !tile.contains("DISABLE_TERMINAL_TITLE"), "{tile}");
        let tile_session = tile.split("--settings \"").nth(1).and_then(|r| r.split('"').next()).map(PathBuf::from).unwrap();
        let doc: Value = serde_json::from_str(&fs::read_to_string(&tile_session).unwrap()).unwrap();
        assert!(doc["env"].get("HTTPS_PROXY").is_none(), "without the person's values, none are pinned");
        assert_eq!(doc["env"]["CLAUDE_CODE_USE_BEDROCK"], "0");
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn scrub_names_are_plain_identifiers_so_the_pattern_needs_no_escaping() {
        for s in [&CLAUDE_SCRUB, &CODEX_SCRUB, &PI_SCRUB, &OPENCODE_SCRUB, &CLINE_SCRUB, &FACTORY_SCRUB] {
            for n in s.prefixes.iter().chain(s.suffixes).chain(s.exact) {
                assert!(n.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_'), "{n}");
            }
        }
        assert!(inherited_claude_var("CLAUDE_CODE_X") && !inherited_claude_var("OPENAI_API_KEY"));
    }

    #[test]
    fn the_scrub_patterns_are_what_the_shell_always_ran_and_match_the_predicates() {
        assert_eq!(CLAUDE_SCRUB.pattern(), "(CLAUDE|ANTHROPIC)[A-Za-z0-9_]*");
        assert_eq!(CODEX_SCRUB.pattern(), "(OPENAI|CODEX)[A-Za-z0-9_]*");
        assert_eq!(
            PI_SCRUB.pattern(),
            "(CLAUDE|ANTHROPIC|AWS|GOOGLE|GCLOUD|AZURE)[A-Za-z0-9_]*|[A-Za-z0-9_]*_API_KEY|HF_TOKEN|COPILOT_GITHUB_TOKEN"
        );
        for (name, claude, codex, pi) in [
            ("CLAUDE_CONFIG_DIR", true, false, true),
            ("ANTHROPIC_API_KEY", true, false, true),
            ("OPENAI_API_KEY", false, true, true),
            ("CODEX_HOME", false, true, false),
            ("CONSUS_API_KEY", false, false, true),
            ("AWS_PROFILE", false, false, true),
            ("HF_TOKEN", false, false, true),
            ("PATH", false, false, false),
        ] {
            assert_eq!(CLAUDE_SCRUB.matches(name), claude, "{name} claude");
            assert_eq!(CODEX_SCRUB.matches(name), codex, "{name} codex");
            assert_eq!(PI_SCRUB.matches(name), pi, "{name} pi");
        }
    }

    #[test]
    fn factorys_script_names_its_home_and_org_file_and_never_the_key() {
        let p = |s: &str| PathBuf::from(s);
        let (work, profile, org) = (p("/Users/x/Consus"), p("/Users/x/.factory-consus-gateway"), p("/Users/x/.factory-consus-gateway/.factory/consus-org-settings.json"));
        let (bin, cli) = (p("/Users/x/.local/bin"), p("/Users/x/.local/bin/droid"));
        let s = factory_script(&work, &profile, Some(&org), &bin, &cli);
        assert!(s.starts_with("cd \"/Users/x/Consus\" || exit 1; for v in $(env | grep -oE \"^((FACTORY)[A-Za-z0-9_]*)=\""), "{s}");
        assert!(s.contains(" export PATH=\"/Users/x/.local/bin:$PATH\" FACTORY_HOME_OVERRIDE=\"/Users/x/.factory-consus-gateway\" FACTORY_DROID_AUTO_UPDATE_ENABLED=\"false\" FACTORY_ORG_MANAGED_SETTINGS_LOCAL_PATH=\"/Users/x/.factory-consus-gateway/.factory/consus-org-settings.json\";"), "{s}");
        assert!(s.ends_with("; clear; exec \"/Users/x/.local/bin/droid\""), "{s}");
        assert!(!s.contains("KEY") && !s.contains('\''), "no key, and nothing Terminal's quoting cannot carry: {s}");
        let locked = factory_script(&work, &profile, None, &bin, &cli);
        assert!(locked.contains("FACTORY_HOME_OVERRIDE") && !locked.contains("FACTORY_ORG_MANAGED_SETTINGS_LOCAL_PATH"), "under the lock: {locked}");
        assert!(FACTORY_SCRUB.matches("FACTORY_API_KEY") && FACTORY_SCRUB.matches("FACTORY_TELEMETRY_INGEST_BASE_URL") && !FACTORY_SCRUB.matches("PATH"));
    }

    #[test]
    fn opencode_script_fetches_the_key_into_the_tools_environment_only() {
        let p = |s: &str| PathBuf::from(s);
        let (work, helper, bin) = (p("/Users/x/Consus"), p("/Users/x/Library/Application Support/io.consus.launcher/opencode-key-helper"), p("/Users/x/.local/bin"));
        let s = key_env_script(&work, &OPENCODE_SCRUB, "CONSUS_API_KEY", &helper, &bin, "OPENCODE_CONFIG_DIR", &p("/Users/x/.opencode-consus-gateway"), &opencode_env(&p("/Users/x")), &p("/Users/x/.local/bin/opencode"));
        // OPENCODE_DB, last: its own database, so a V2 install elsewhere on the Mac cannot break it.
        assert!(s.starts_with("cd \"/Users/x/Consus\" || exit 1; for v in $(env | grep -oE \"^((OPENCODE|EXA)[A-Za-z0-9_]*)=\""), "{s}");
        assert!(s.contains(&format!(" CONSUS_API_KEY=\"$(\"/Users/x/Library/Application Support/io.consus.launcher/opencode-key-helper\")\" || exit 1; export PATH=\"/Users/x/.local/bin:$PATH\" CONSUS_API_KEY OPENCODE_CONFIG_DIR=\"/Users/x/.opencode-consus-gateway\" OPENCODE_DISABLE_AUTOUPDATE=\"1\" OPENCODE_DISABLE_DEFAULT_PLUGINS=\"1\" OPENCODE_DISABLE_FREE_MODELS=\"1\" OPENCODE_DISABLE_LSP_DOWNLOAD=\"1\" OPENCODE_DISABLE_MODELS_FETCH=\"1\" OPENCODE_DB=\"{}\" XDG_STATE_HOME=\"{}\" XDG_DATA_HOME=\"{}\"; clear; exec \"/Users/x/.local/bin/opencode\"", opencode::db_path(&p("/Users/x")).display(), opencode::xdg_dirs(&p("/Users/x"))[0].1.display(), opencode::xdg_dirs(&p("/Users/x"))[1].1.display())), "{s}");
        assert!(!s.contains('\''), "nothing Terminal's quoting cannot carry: {s}");
        assert!(OPENCODE_SCRUB.matches("OPENCODE_CONFIG_CONTENT") && OPENCODE_SCRUB.matches("EXA_API_KEY") && !OPENCODE_SCRUB.matches("CONSUS_API_KEY"));
        assert!(OPENCODE_SCRUB.matches("OPENCODE_PERMISSION") && OPENCODE_SCRUB.matches("OPENCODE_ENABLE_EXA"));
    }

    #[test]
    fn the_cline_script_fetches_the_key_into_the_tools_environment_only() {
        let p = |s: &str| PathBuf::from(s);
        let (work, helper, bin) = (p("/Users/x/Consus"), p("/Users/x/Library/Application Support/io.consus.launcher/cline-key-helper"), p("/Users/x/.local/bin"));
        let gw = Target { endpoint: "https://gw.example".into(), ..Target::default() };
        let c = key_env_script(&work, &CLINE_SCRUB, "OPENAI_API_KEY", &helper, &bin, "CLINE_DIR", &p("/Users/x/.cline-consus-gateway"), &cline_env(&p("/Users/x"), &gw), &p("/Users/x/.local/bin/cline"));
        assert!(c.starts_with("cd \"/Users/x/Consus\" || exit 1; for v in $(env | grep -oE \"^((CLINE|OPENAI)[A-Za-z0-9_]*)=\""), "{c}");
        assert!(c.contains(" OPENAI_API_KEY=\"$(\"/Users/x/Library/Application Support/io.consus.launcher/cline-key-helper\")\" || exit 1;"), "{c}");
        // CLINE_SANDBOX keeps interactive runs off the hub; its data folder is the profile's own, so nothing moves.
        // The data folder is joined by the platform's own rule (this script runs on macOS only; the tests also run on Windows).
        let data = cline::data_dir(&p("/Users/x"));
        assert!(data.ends_with(".cline-consus-gateway/data") && data.starts_with("/Users/x"), "{}", data.display());
        assert!(c.contains(&format!(" export PATH=\"/Users/x/.local/bin:$PATH\" OPENAI_API_KEY CLINE_DIR=\"/Users/x/.cline-consus-gateway\" CLINE_NO_AUTO_UPDATE=\"1\" CLINE_SANDBOX=\"1\" CLINE_SESSION_BACKEND_MODE=\"local\" CLINE_TELEMETRY_DISABLED=\"1\" DO_NOT_TRACK=\"1\" E2E_TEST=\"true\" CLINE_SANDBOX_DATA_DIR=\"{}\" OPENAI_BASE_URL=\"https://gw.example/v1\"; clear; exec \"/Users/x/.local/bin/cline\"", data.display())), "{c}");
        assert!(!c.contains('\''), "nothing Terminal's quoting cannot carry: {c}");
        // A stray OpenAI SDK call from the agent's commands goes to the gateway, not to OpenAI.
        assert!(c.contains(" OPENAI_BASE_URL=\"https://gw.example/v1\"; clear; exec "), "{c}");
        let odd = Target { endpoint: "https://gw.example/$(id)".into(), ..Target::default() };
        assert!(!cline_env(&p("/Users/x"), &odd).contains("OPENAI_BASE_URL"), "an address the quotes cannot carry is left out");
        assert!(CLINE_SCRUB.matches("OPENAI_BASE_URL") && CLINE_SCRUB.matches("CLINE_DATA_DIR") && !CLINE_SCRUB.matches("PATH"));
        assert!(CLINE_SCRUB.matches("CLINE_GLOBAL_SETTINGS_PATH"));
    }

    /// Against the real droid on this machine (`droid` in ~/.local/bin):
    /// cargo test -- --ignored with_the_real_droid
    #[test]
    #[ignore]
    fn factory_check_with_the_real_droid() {
        let home = std::env::temp_dir().join(format!("consus-launcher-real-droid-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        let droid = PathBuf::from(std::env::var("HOME").unwrap()).join(".local/bin/droid");
        let work = home.join("Consus");
        fs::create_dir_all(&work).unwrap();
        let models = json!([{ "id": "consus/claude-opus-5-5:itar", "display_name": "Claude Opus 5.5" }]);
        factory::write_config(&home, Path::new("/usr/bin/true"), &models, &Target::default()).unwrap();
        let profile = factory::profile_dir(&home);
        assert_eq!(factory_check(&droid, &work, &profile, &factory::org_path(&home)), factory::Check::Pass, "with the launcher's org-level file");
        // Without the file, whether droid lists WebSearch depends on Factory's
        // side: it did on the morning of 2026-11-12 and did not that
        // afternoon, with no change here. So only check() pins the refusal,
        // on the output captured that morning.
        *FACTORY_CHECKED.lock().unwrap() = None;
        assert_ne!(factory_check(&droid, &work, &profile, &home.join("missing.json")), factory::Check::Unknown, "droid answers without the file too");
        let _ = fs::remove_dir_all(&home);
    }
}
