// The launcher without its window: one command, then exit. For tests, for
// scripts, and for a machine nobody is sitting at. No window, no service,
// and nothing is opened.
//
//   consus-launcher setup <app>... | --all [--json]
//   consus-launcher status [--json]
//   consus-launcher key
//   consus-launcher logout
//
// The commands run the window's own code: the same key, settings and
// removal, through tools.rs's Host. Results go to stdout and everything else to
// stderr, so a script can read one without the other. Only `key` prints the
// key, as the key helpers do (keychain.rs).

use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Mutex;
use tauri::async_runtime::block_on;

use crate::portal::ConnectError;
use crate::tools::{self, Host, Listed, SetUp, NO_FOLDER};
use crate::{build_kind, custom, keychain, portal, settings, signin};

const OK: i32 = 0;
const FAILED: i32 = 1;
const USAGE: i32 = 2;
const NOT_SIGNED_IN: i32 = 3;

const HELP: &str = "\
Consus Launcher, without its window.

  setup <app>...   Set apps up for Consus without opening them
  setup --all      The same, for every app that is installed and allowed
  status           Who is signed in, and what can be set up
  key              Print this computer's Consus API key
  logout           Revoke the key and remove the launcher's settings
  help, version

setup and status take --json. Apps are named as in the Consus portal, such
as claude-code or codex-cli; status lists them. Sign in with the window.

Exit codes: 0 done, 1 failed, 2 wrong command, 3 not signed in.
";

#[derive(Debug, PartialEq)]
enum Cmd {
    /// No names: every app.
    SetUp { apps: Vec<String>, json: bool },
    Status { json: bool },
    Key,
    SignOut,
    Help,
    Version,
}

/// The command in the arguments. None opens the window: no arguments, or a
/// first one that is an option, which macOS and Tauri may pass on their own.
fn parse(args: &[String]) -> Option<Result<Cmd, String>> {
    let (first, rest) = args.split_first()?;
    let cmd = match first.as_str() {
        "help" | "--help" | "-h" => Cmd::Help,
        "version" | "--version" | "-V" => Cmd::Version,
        f if f.starts_with('-') => return None,
        "key" => Cmd::Key,
        "logout" => Cmd::SignOut,
        "status" => Cmd::Status { json: rest.iter().any(|a| a == "--json") },
        "setup" => {
            let apps: Vec<String> = rest.iter().filter(|a| !a.starts_with('-')).cloned().collect();
            if apps.is_empty() != rest.iter().any(|a| a == "--all") {
                return Some(Err("setup needs app names, or --all.".into()));
            }
            Cmd::SetUp { apps, json: rest.iter().any(|a| a == "--json") }
        }
        other => return Some(Err(format!("There is no command \"{other}\"."))),
    };
    let takes: &[&str] = match first.as_str() {
        "setup" => &["--all", "--json"],
        "status" => &["--json"],
        _ => &[],
    };
    let names = matches!(cmd, Cmd::SetUp { .. });
    match rest.iter().find(|a| !takes.contains(&a.as_str()) && !(names && !a.starts_with('-'))) {
        Some(a) => Some(Err(format!("{first} does not take \"{a}\"."))),
        None => Some(Ok(cmd)),
    }
}

/// Runs the command in `args` and returns the exit code, or None when the
/// arguments ask for the window.
pub fn run(args: Vec<String>) -> Option<i32> {
    let cmd = parse(&args)?;
    attach_console();
    Some(match cmd {
        Err(e) => {
            eprintln!("{e}\n\n{HELP}");
            USAGE
        }
        Ok(Cmd::Help) => {
            print!("{HELP}");
            OK
        }
        Ok(Cmd::Version) => {
            println!("{}", build_kind::version());
            OK
        }
        Ok(cmd) => with_host(cmd).unwrap_or_else(|e| {
            eprintln!("{e}");
            FAILED
        }),
    })
}

/// No window: one command, then exit. It starts nothing, so it watches
/// nothing.
struct NoWindow {
    home: PathBuf,
    config_dir: PathBuf,
    notices: Mutex<Vec<(String, String)>>,
}

impl NoWindow {
    /// The same folders Tauri gives the window: both ask the `dirs` crate.
    fn new() -> Result<NoWindow, String> {
        let home = dirs::home_dir().ok_or("Could not find your home folder.")?;
        let config_dir = dirs::config_dir().ok_or("Could not find your settings folder.")?.join(build_kind::APP_ID);
        Ok(NoWindow { home, config_dir, notices: Mutex::new(Vec::new()) })
    }

    /// The messages since the last call.
    fn take_notices(&self) -> Vec<(String, String)> {
        std::mem::take(&mut *self.notices.lock().unwrap())
    }
}

impl Host for NoWindow {
    fn home(&self) -> Option<PathBuf> {
        Some(self.home.clone())
    }

    fn config_dir(&self) -> Option<PathBuf> {
        Some(self.config_dir.clone())
    }

    fn notice(&self, tool: &str, message: &str) {
        self.notices.lock().unwrap().push((tool.to_string(), message.to_string()));
    }
}

fn with_host(cmd: Cmd) -> Result<i32, String> {
    let host = NoWindow::new()?;
    // First: a keychain that will not answer (locked, as over SSH) stops the
    // command before anything changes.
    let key = keychain::read_key()?;
    // Before anything reads the settings, as the window does at its start.
    let dir = host.config_dir().ok_or(NO_FOLDER)?;
    custom::init(dir.clone());
    settings::init(dir);
    match cmd {
        Cmd::SetUp { apps, json } => set_up(&host, key, &apps, json),
        Cmd::Status { json } => status(&host, key, json),
        Cmd::SignOut => Ok(sign_out(&host)),
        Cmd::Key => Ok(key.map_or_else(no_key, |k| {
            println!("{k}");
            OK
        })),
        Cmd::Help | Cmd::Version => Ok(OK),
    }
}

/// A released Windows launcher is a window program, which a terminal gives no
/// output. This joins the terminal it was started from. With its output
/// already going somewhere (a pipe, a file), it has nothing to do.
#[cfg(windows)]
fn attach_console() {
    use windows_sys::Win32::System::Console::{AttachConsole, GetStdHandle, ATTACH_PARENT_PROCESS, STD_OUTPUT_HANDLE};
    // SAFETY: both take and return plain values.
    unsafe {
        if GetStdHandle(STD_OUTPUT_HANDLE).is_null() {
            AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
}

#[cfg(not(windows))]
fn attach_console() {}

fn no_key() -> i32 {
    eprintln!("Not signed in. Open Consus Launcher and sign in first.");
    NOT_SIGNED_IN
}

/// What is wrong with the names, if anything.
fn unknown(apps: &[String]) -> Option<String> {
    let ids = tools::ids();
    let bad = apps.iter().find(|a| !ids.contains(&a.as_str()))?;
    Some(format!("There is no app \"{bad}\". The apps are: {}.", ids.join(", ")))
}

/// The apps to set up, by their portal ids, or every one that can be.
fn chosen<'a>(apps: &[String], all: &'a [Listed]) -> Vec<&'a Listed> {
    all.iter()
        .filter(|l| if apps.is_empty() { l.allowed && l.installed } else { apps.iter().any(|a| a == l.id) })
        .collect()
}

fn set_up(host: &NoWindow, key: Option<String>, apps: &[String], as_json: bool) -> Result<i32, String> {
    // A wrong name stops before anything is read or written.
    if let Some(e) = unknown(apps) {
        eprintln!("{e}");
        return Ok(USAGE);
    }
    // As the window does at its start: with no key of its own, the launcher
    // takes over the credential helper's.
    let key = match key {
        Some(k) => k,
        None => match signin::adopt(host)? {
            Some(k) => k,
            None => return Ok(no_key()),
        },
    };
    let (changed, error) = block_on(portal::refresh_device_policy(&key, None));
    if let Some(e) = error {
        eprintln!("{e}");
    }
    if changed {
        tools::remove_turned_off(host);
    }
    // Invalid settings stop here, with who can fix them.
    settings::current()?;
    let all = tools::list(host);
    let chosen = chosen(apps, &all);
    let models = block_on(portal::validate_key(key)).map_err(refusal)?.models;
    tools::write_helpers(host);
    // Not while the `consus` command is setting a session up (command.rs).
    #[cfg(target_os = "macos")]
    let _lock = tools::command::setup_lock(&host.config_dir().ok_or(NO_FOLDER)?)?;
    let mut failed = false;
    let mut results = Vec::new();
    for l in chosen {
        let result = tools::set_up(host, l.tool, &models);
        let notes: Vec<String> = host.take_notices().into_iter().map(|(_, m)| m).collect();
        failed |= result.is_err();
        if !as_json {
            match &result {
                Ok(SetUp::Done) => println!("{}: set up", l.id),
                Ok(SetUp::Managed) => println!("{}: set up by your organization", l.id),
                Err(e) => eprintln!("{}: not set up. {e}", l.id),
            }
            for n in &notes {
                eprintln!("{}: {n}", l.id);
            }
        }
        results.push(outcome(l.id, &result, &notes));
    }
    if as_json {
        println!("{}", json!({ "apps": results }));
    } else if results.is_empty() {
        eprintln!("No app is both installed and allowed, so there was nothing to set up.");
    }
    Ok(if failed { FAILED } else { OK })
}

fn outcome(id: &str, result: &Result<SetUp, String>, notes: &[String]) -> Value {
    let word = match result {
        Ok(SetUp::Done) => "set-up",
        Ok(SetUp::Managed) => "managed",
        Err(_) => "failed",
    };
    json!({ "id": id, "result": word, "error": result.as_ref().err(), "notes": notes })
}

fn refusal(e: ConnectError) -> String {
    match e {
        ConnectError::Revoked => "Consus no longer accepts this computer's key. Sign in again in Consus Launcher.".into(),
        ConnectError::Network { message } => format!("Could not reach Consus: {message}"),
        ConnectError::Rejected { message } => format!("Consus did not answer as expected: {message}"),
    }
}

/// Reads only: no key is adopted, and the org's settings are as last read.
fn status(host: &NoWindow, key: Option<String>, as_json: bool) -> Result<i32, String> {
    let meta = key.as_ref().and_then(|_| signin::meta(host)).unwrap_or_default();
    let works = key.clone().map(|k| block_on(portal::validate_key(k)).map(|_| ()).map_err(refusal));
    let settings_error = settings::current().err();
    let endpoint = settings::endpoint().ok();
    let all = tools::list(host);
    if as_json {
        let apps: Vec<Value> = all
            .iter()
            .map(|l| json!({ "id": l.id, "name": l.name, "allowed": l.allowed, "installed": l.installed, "managed": l.managed }))
            .collect();
        println!(
            "{}",
            json!({
                "version": env!("CARGO_PKG_VERSION"),
                "test_build": build_kind::TEST,
                "signed_in": key.is_some(),
                "owner": meta.owner,
                "expires": meta.expires,
                "key_works": works.as_ref().map(Result::is_ok),
                "key_error": works.as_ref().and_then(|w| w.as_ref().err()),
                "endpoint": endpoint,
                "settings_error": settings_error,
                "apps": apps,
            })
        );
    } else {
        println!("Consus Launcher {}", build_kind::version());
        match &works {
            None => println!("Not signed in"),
            Some(w) => {
                println!("Signed in{}", if meta.owner.is_empty() { String::new() } else { format!(" as {}", meta.owner) });
                if !meta.expires.is_empty() {
                    println!("Key expires {}", meta.expires);
                }
                println!("{}", w.as_ref().map_or_else(Clone::clone, |_| "The key works".to_string()));
            }
        }
        if let Some(e) = &endpoint {
            println!("Gateway {e}");
        }
        if let Some(e) = &settings_error {
            println!("{e}");
        }
        for l in &all {
            println!("  {:<16} {}", l.id, describe(l));
        }
    }
    Ok(if key.is_some() { OK } else { NOT_SIGNED_IN })
}

fn describe(l: &Listed) -> &'static str {
    match (l.allowed, l.installed, l.managed) {
        (false, ..) => "not turned on by your organization",
        (_, false, _) => "not installed",
        (_, _, true) => "managed by your organization",
        _ => "ready to set up",
    }
}

/// The window's sign out: the key, then every app's settings. Claude Desktop
/// or ChatGPT is closed first if it holds the launcher's settings, because
/// it would write them back as it quits.
fn sign_out(host: &NoWindow) -> i32 {
    // A pasted key is the portal's to revoke, never this computer's, so that
    // is a finished sign out; the message says the key still lives.
    let pasted = signin::meta(host).is_some_and(|m| m.source == "pasted");
    let r = block_on(signin::revoke(host));
    let removed = tools::remove_all(host);
    println!("{}", r.message);
    if let Err(e) = &removed {
        eprintln!("{e}");
    }
    if (r.revoked || pasted) && removed.is_ok() {
        OK
    } else {
        FAILED
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(line: &str) -> Option<Result<Cmd, String>> {
        parse(&line.split_whitespace().map(String::from).collect::<Vec<_>>())
    }

    #[test]
    fn only_a_command_keeps_the_window_shut() {
        assert_eq!(p(""), None);
        assert_eq!(p("-psn_0_12345"), None, "macOS adds one");
        assert_eq!(p("--no-sandbox"), None);
        assert_eq!(p("status"), Some(Ok(Cmd::Status { json: false })));
        assert_eq!(p("--help"), Some(Ok(Cmd::Help)));
        assert!(p("statsu").unwrap().is_err(), "a typo is said, not opened");
    }

    #[test]
    fn setup_needs_names_or_all_and_not_both() {
        let apps = |a: &[&str], json| Some(Ok(Cmd::SetUp { apps: a.iter().map(|s| s.to_string()).collect(), json }));
        assert_eq!(p("setup codex-cli claude-code"), apps(&["codex-cli", "claude-code"], false));
        assert_eq!(p("setup --all --json"), apps(&[], true));
        assert!(p("setup").unwrap().is_err());
        assert!(p("setup --json").unwrap().is_err());
        assert!(p("setup --all codex-cli").unwrap().is_err());
    }

    #[test]
    fn what_a_command_does_not_take_is_an_error() {
        for line in ["setup --all --force", "status now", "logout --json", "key claude-code", "help me"] {
            assert!(p(line).unwrap().is_err(), "{line}");
        }
    }

    #[test]
    fn all_means_allowed_and_installed() {
        let l = |id, allowed, installed| Listed { tool: tools::Tool::Pi, id, name: "", allowed, installed, managed: false };
        let all = [l("pi", true, true), l("codex-cli", true, false), l("cline", false, true)];
        let ids = |apps: &[String]| chosen(apps, &all).iter().map(|l| l.id).collect::<Vec<_>>();
        assert_eq!(ids(&[]), ["pi"]);
        assert_eq!(ids(&["cline".into()]), ["cline"], "named: set_up says why not");
    }

    #[test]
    fn a_name_that_is_no_app_is_said_with_the_names_that_are() {
        assert_eq!(unknown(&["pi".into(), "codex-cli".into()]), None);
        assert!(unknown(&["pi".into(), "claude".into()]).unwrap().contains("\"claude\". The apps are: claude-desktop,"));
    }
}
