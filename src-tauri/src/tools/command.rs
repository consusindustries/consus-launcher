// The `consus` command (macOS): `consus claude` and `consus codex` start
// Claude Code or Codex, set up for Consus, in the terminal and folder the
// person is in. `claude` and `codex` themselves stay the person's own.
//
// It is this binary, run through a link named `consus` (lib.rs picks the
// mode from the name, before any window exists, as for the key helpers):
// ~/.local/bin/consus points at <launcher folder>/consus, which points at
// the launcher. The launcher rewrites the inner link at each start, so a
// moved app is found again the next time it starts, and the outer link
// never changes.
//
// What it does is the tile's setup (terminal.rs, session_script) with the
// current folder as the work folder: the same profile, settings,
// connectors, scrubbed variables and key helper. Before that it reads the
// org's document and the key's models as the launcher does at start, and
// uses the last copies when the gateway cannot be reached. It never starts
// the person's own setup instead: anything missing is one sentence and a
// non-zero exit, and the tool does not start.
//
// A folder cannot send the session elsewhere: Claude Code starts with the
// launcher's --settings file, which outranks the folder's own settings
// (claude_code.rs, session_settings), and Codex ignores a folder's provider
// settings and gets its key from the helper, not from a variable
// (codex.rs, write_config). So neither tool may be given what would undo
// that on the command line (refused below).

use std::ffi::OsString;
use std::os::unix::process::CommandExt as _;

use super::terminal::{session_script, Start};
use super::*;

/// The command's name, which lib.rs looks for.
pub const NAME: &str = "consus";
/// Where the person's link goes: Claude Code's own installer puts `claude`
/// there, so it is often on PATH already, and it needs no password.
const BIN_DIR: &str = ".local/bin";
/// The launcher's folder (tauri.conf.json's identifier, a test checks):
/// the command has no app to ask.
const IDENTIFIER: &str = crate::build_kind::APP_ID;
/// How long each read from the gateway may take before the saved copy is used.
const NETWORK_LIMIT: Duration = Duration::from_secs(6);

const USAGE: &str = "Usage: consus claude [arguments]  or  consus codex [arguments]
Starts Claude Code or Codex in this folder, set up for Consus by the Consus Launcher.";

/// The command with no window: notices go to the terminal.
struct Terminal {
    home: PathBuf,
}

impl Host for Terminal {
    fn home(&self) -> Option<PathBuf> {
        Some(self.home.clone())
    }
    fn config_dir(&self) -> Option<PathBuf> {
        Some(config_dir(&self.home))
    }
    fn notice(&self, _tool: &str, message: &str) {
        eprintln!("consus: {message}");
    }
}

fn config_dir(home: &Path) -> PathBuf {
    home.join("Library/Application Support").join(IDENTIFIER)
}

/// Runs the command; returns only when the tool did not start, with the
/// exit code.
pub fn main() -> i32 {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    match run(&args) {
        Ok(code) => code,
        Err(message) => {
            eprintln!("consus: {message}");
            1
        }
    }
}

fn run(args: &[OsString]) -> Result<i32, String> {
    let (t, rest) = match args.first().and_then(|a| a.to_str()) {
        Some("claude") => (Tool::Code, &args[1..]),
        Some("codex") => (Tool::Codex, &args[1..]),
        Some("-h" | "--help" | "help") => {
            println!("{USAGE}");
            return Ok(0);
        }
        None => {
            eprintln!("{USAGE}");
            return Ok(2);
        }
        Some(other) => {
            eprintln!("consus: \"{other}\" is not a tool this command starts.\n{USAGE}");
            return Ok(2);
        }
    };
    refused(t, rest).map_or(Ok(()), Err)?;
    let home = std::env::var_os("HOME").map(PathBuf::from).filter(|h| h.is_absolute()).ok_or("HOME is not set, so the launcher's settings cannot be found.")?;
    let script = prepare(t, &home)?;
    // `sh -c script consus args…`: the script ends in `exec tool "$@"`.
    let err = Command::new("/bin/sh").arg("-c").arg(script).arg(NAME).args(rest).exec();
    Err(format!("{} could not be started: {err}", name(t)))
}

/// Everything before the tool starts: the checks, a fresh read of the
/// org's settings and the key's models, and the tile's setup. The script
/// that starts the tool, or the sentence that says why it cannot.
fn prepare(t: Tool, home: &Path) -> Result<String, String> {
    let dir = config_dir(home);
    crate::custom::init(dir.clone());
    settings::init(dir.clone());
    let api_key = keychain::get_key().ok_or("Not signed in. Open Consus Launcher and sign in first.")?;
    // Device management's or this Mac's own settings are invalid: said as
    // the launcher says it, naming who can fix it.
    settings::endpoint()?;

    // Both reads at once, each within NETWORK_LIMIT. A failed read of the
    // document keeps the saved one (portal.rs); a failed read of the models
    // uses the saved list.
    let models = tauri::async_runtime::block_on(async {
        let k = api_key.clone();
        let policy = tauri::async_runtime::spawn(async move { crate::portal::refresh_device_policy(&k, Some(NETWORK_LIMIT)).await });
        let models = crate::portal::fetch_models(&api_key, Some(NETWORK_LIMIT)).await;
        let _ = policy.await;
        models
    });
    let models = match models {
        Ok((m, _)) => m,
        Err(crate::portal::ConnectError::Revoked) => {
            return Err("Your Consus key no longer works. Open Consus Launcher and sign in again.".into());
        }
        Err(_) => settings::saved_models(&api_key).ok_or("Consus could not be reached, and there is no saved list of your models yet. Check your connection, or open Consus Launcher once.")?,
    };

    let settings = settings::current()?;
    if !settings.allows(key(t)) {
        return Err(format!("Your organization has not enabled {} in the launcher.", name(t)));
    }

    // One setup at a time on this Mac: ten sessions started together each
    // run `claude mcp` and rewrite the profile's files, which must not
    // interleave. Every write is also renamed into place, so a session
    // already starting reads whole files.
    let _lock = setup_lock(&dir)?;
    let host = Terminal { home: home.to_path_buf() };
    let person = (t == Tool::Code).then(|| claude_code::person_pins(|k| std::env::var(k).ok()));
    let script = session_script(&host, t, &models, &settings.target, &Start { work: None, clear: false, person, title: true })?;
    if let Some(n) = crate::custom::take_notice(key(t)) {
        host.notice(key(t), &n);
    }
    Ok(script)
}

/// An exclusive lock on a file in the launcher's folder, held until dropped.
pub fn setup_lock(dir: &Path) -> Result<fs::File, String> {
    fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let path = dir.join("consus-command.lock");
    let f = fs::OpenOptions::new().create(true).truncate(false).write(true).open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    f.lock().map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(f)
}

/// What the person may not pass, because it would undo the setup: another
/// settings file for Claude Code (the last --settings wins whole, so it
/// would replace the launcher's), and for Codex another provider, address
/// or profile. Arguments after `--` are the tool's prompt, not options.
fn refused(t: Tool, args: &[OsString]) -> Option<String> {
    let args: Vec<String> = args.iter().map(|a| a.to_string_lossy().into_owned()).take_while(|a| a != "--").collect();
    let flag = |a: &str, long: &str| a == long || a.starts_with(&format!("{long}="));
    match t {
        Tool::Code => args
            .iter()
            .any(|a| flag(a, "--settings"))
            .then(|| "consus claude starts Claude Code with the launcher's settings, so it does not take --settings. Use claude itself for your own.".into()),
        Tool::Codex => {
            let mut it = args.iter().peekable();
            while let Some(a) = it.next() {
                let config = if a == "-c" || a == "--config" {
                    it.peek().map(|v| v.to_string())
                } else if let Some(v) = a.strip_prefix("--config=") {
                    Some(v.to_string())
                } else {
                    a.strip_prefix("-c").filter(|v| !v.is_empty() && !a.starts_with("--")).map(String::from)
                };
                if let Some(c) = config {
                    let key = c.split('=').next().unwrap_or("").trim();
                    let first = key.split('.').next().unwrap_or("").trim_matches('"');
                    if CODEX_CONFIG_REFUSED.contains(&first) {
                        return Some(format!("consus codex does not take -c {first}: the launcher sets where Codex sends requests. Use codex itself for your own."));
                    }
                }
                let short_p = a.starts_with("-p") && !a.starts_with("--");
                if short_p || ["--profile", "--oss", "--local-provider"].iter().any(|f| flag(a, f)) {
                    let shown = if short_p { "-p" } else { a.split('=').next().unwrap_or(a) };
                    return Some(format!("consus codex does not take {shown}: the launcher sets where Codex sends requests. Use codex itself for your own."));
                }
            }
            None
        }
        _ => None,
    }
}

/// Codex settings that decide where requests go and with what key, which
/// `-c` may not set for the command.
const CODEX_CONFIG_REFUSED: [&str; 9] = [
    "model_provider",
    "model_providers",
    "openai_base_url",
    "chatgpt_base_url",
    "profile",
    "profiles",
    "model_catalog_json",
    "otel",
    "experimental_bearer_token",
];

/// Where the command stands, for the launcher's Open tab.
#[derive(serde::Serialize, Debug, PartialEq)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Status {
    /// `consus` works in a new terminal.
    Ready,
    /// The link is in place, but its folder is not on the shell's PATH:
    /// `line` is what to add to `file` (None: run it once).
    NotOnPath { line: String, file: Option<String> },
    /// Something else named `consus` is in the way; left alone.
    Taken { path: String },
    /// The link could not be made.
    Failed { message: String },
}

/// The links, at each launcher start: <launcher folder>/consus to this
/// binary (so a moved app is found again), and ~/.local/bin/consus to that,
/// made once. A `consus` there that is not the launcher's link is never
/// replaced. Not from a disk image or a translocated copy, which go away.
pub fn install(home: &Path) -> Result<(), String> {
    if config::this_binary().is_ok_and(|e| transient(&e)) {
        return Ok(());
    }
    let inner = config_dir(home).join(NAME);
    fs::create_dir_all(config_dir(home)).map_err(|e| e.to_string())?;
    config::write_helper(&inner)?;
    let outer = link_path(home);
    match fs::symlink_metadata(&outer) {
        Ok(_) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let dir = home.join(BIN_DIR);
            fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            // symlink() fails when the name exists, so a `consus` made in the
            // meantime is never replaced.
            std::os::unix::fs::symlink(&inner, &outer).map_err(|e| format!("{}: {e}", outer.display()))
        }
        Err(e) => Err(format!("{}: {e}", outer.display())),
    }
}

fn link_path(home: &Path) -> PathBuf {
    home.join(BIN_DIR).join(NAME)
}

/// Whether ~/.local/bin/consus is the launcher's own link.
fn ours(home: &Path) -> bool {
    fs::read_link(link_path(home)).is_ok_and(|t| t == config_dir(home).join(NAME))
}

/// The status, given what the login shell finds for `consus` (None: nothing).
fn status_with(home: &Path, shell: &str, found: Option<PathBuf>) -> Status {
    let link = link_path(home);
    if !ours(home) {
        return match fs::symlink_metadata(&link) {
            Ok(_) => Status::Taken { path: link.display().to_string() },
            Err(_) => Status::Failed { message: format!("The launcher could not put the consus command in {}.", home.join(BIN_DIR).display()) },
        };
    }
    match found {
        Some(p) if p == link => Status::Ready,
        Some(p) => Status::Taken { path: p.display().to_string() },
        None => {
            let (line, file) = path_line(shell);
            Status::NotOnPath { line: line.into(), file: file.map(String::from) }
        }
    }
}

/// The line that puts ~/.local/bin on PATH, for the person's shell, and the
/// file it goes in. Shown, never written: the launcher does not edit shell
/// startup files.
fn path_line(shell: &str) -> (&'static str, Option<&'static str>) {
    match Path::new(shell).file_name().and_then(|n| n.to_str()).unwrap_or("zsh") {
        "fish" => ("fish_add_path $HOME/.local/bin", None),
        "bash" => ("export PATH=\"$HOME/.local/bin:$PATH\"", Some("~/.bash_profile")),
        _ => ("export PATH=\"$HOME/.local/bin:$PATH\"", Some("~/.zshrc")),
    }
}

/// The command's status, asking the login shell where `consus` is.
pub fn status(home: &Path) -> Status {
    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".into());
    status_with(home, &shell, shell_lookup(NAME))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn os(v: &[&str]) -> Vec<OsString> {
        v.iter().map(OsString::from).collect()
    }

    #[test]
    fn the_folder_is_the_launchers_own() {
        let conf: Value = serde_json::from_str(include_str!("../../tauri.conf.json")).unwrap();
        assert_eq!(conf["identifier"], IDENTIFIER);
    }

    #[test]
    fn claude_code_takes_no_other_settings_file() {
        assert!(refused(Tool::Code, &os(&["--settings", "/tmp/x.json"])).is_some());
        assert!(refused(Tool::Code, &os(&["--settings={}"])).is_some());
        assert!(refused(Tool::Code, &os(&["-p", "hi", "--model", "opus"])).is_none());
        assert!(refused(Tool::Code, &os(&["--", "--settings"])).is_none(), "after --, the prompt");
        assert!(refused(Tool::Code, &os(&["--setting-sources", "user"])).is_none());
    }

    #[test]
    fn codex_takes_no_other_provider_address_or_profile() {
        for bad in [
            &["-c", "model_providers.consus.base_url=http://x"][..],
            &["-c", "model_provider=oss"],
            &["--config", "openai_base_url=http://x"],
            &["--config=chatgpt_base_url=http://x"],
            &["-cmodel_provider=x"],
            &["-c", "\"model_providers\".consus.base_url=x"],
            &["-p", "work"],
            &["-pwork"],
            &["--profile", "work"],
            &["--profile=work"],
            &["--oss"],
            &["--local-provider", "ollama"],
            &["exec", "-c", "profile=x", "hi"],
        ] {
            assert!(refused(Tool::Codex, &os(bad)).is_some(), "{bad:?}");
        }
        for ok in [
            &["-c", "model_reasoning_effort=high"][..],
            &["-m", "gpt-5.4:itar"],
            &["exec", "hi"],
            &["resume", "--last"],
            &["--", "-p", "--oss"],
        ] {
            assert!(refused(Tool::Codex, &os(ok)).is_none(), "{ok:?}");
        }
    }

    fn temp_home(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("consus-launcher-command-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_link_is_made_once_and_never_replaces_another_consus() {
        let home = temp_home("link");
        install(&home).unwrap();
        let link = link_path(&home);
        assert_eq!(fs::read_link(&link).unwrap(), config_dir(&home).join(NAME));
        assert_eq!(fs::read_link(config_dir(&home).join(NAME)).unwrap(), crate::config::this_binary().unwrap());
        install(&home).unwrap();
        assert!(ours(&home));
        assert_eq!(status_with(&home, "/bin/zsh", Some(link.clone())), Status::Ready);
        assert_eq!(
            status_with(&home, "/bin/zsh", None),
            Status::NotOnPath { line: "export PATH=\"$HOME/.local/bin:$PATH\"".into(), file: Some("~/.zshrc".into()) }
        );
        assert_eq!(status_with(&home, "/opt/homebrew/bin/fish", None), Status::NotOnPath { line: "fish_add_path $HOME/.local/bin".into(), file: None });
        assert_eq!(status_with(&home, "/bin/zsh", Some("/usr/local/bin/consus".into())), Status::Taken { path: "/usr/local/bin/consus".into() });

        // Someone else's consus stays as it is.
        let other = temp_home("other");
        fs::create_dir_all(other.join(BIN_DIR)).unwrap();
        fs::write(link_path(&other), "#!/bin/sh\necho mine\n").unwrap();
        install(&other).unwrap();
        assert_eq!(fs::read_to_string(link_path(&other)).unwrap(), "#!/bin/sh\necho mine\n");
        assert!(matches!(status_with(&other, "/bin/zsh", Some(link_path(&other))), Status::Taken { .. }));
        let _ = fs::remove_dir_all(&home);
        let _ = fs::remove_dir_all(&other);
    }

    #[test]
    fn usage_and_unknown_tools_start_nothing() {
        assert_eq!(run(&os(&[])), Ok(2));
        assert_eq!(run(&os(&["--help"])), Ok(0));
        assert_eq!(run(&os(&["pi"])), Ok(2));
    }
}
