// The `consus` command (macOS and Windows, see "Windows" below): `consus claude` and `consus codex` start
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
#[cfg(unix)]
use std::os::unix::process::CommandExt as _;

#[cfg(unix)]
use super::terminal::{session_script, Start};
use super::*;

/// The command's name, which lib.rs looks for (macOS).
#[cfg_attr(windows, allow(dead_code))]
pub const NAME: &str = "consus";
/// Where the person's link goes (~/.local/bin; on Windows the same folder
/// under %USERPROFILE%): Claude Code's own installer puts `claude` there,
/// so it is often on PATH already, and it needs no password.
#[cfg(unix)]
fn bin_dir(home: &Path) -> PathBuf {
    home.join(".local").join("bin")
}
/// The launcher's folder (tauri.conf.json's identifier, a test checks):
/// the command has no app to ask.
const IDENTIFIER: &str = "io.consus.launcher";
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
        #[cfg(windows)]
        NOTICES.lock().unwrap().push(message.to_string());
        #[cfg(not(windows))]
        eprintln!("consus: {message}");
    }
}

/// The launcher's own folder, as Tauri's app_config_dir names it.
fn config_dir(home: &Path) -> PathBuf {
    #[cfg(windows)]
    return super::win::env_dir("APPDATA").unwrap_or_else(|| home.join("AppData").join("Roaming")).join(IDENTIFIER);
    #[cfg(not(windows))]
    home.join("Library/Application Support").join(IDENTIFIER)
}

/// Runs the command; returns only when the tool did not start, with the
/// exit code.
#[cfg(unix)]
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

/// The tool asked for and its arguments, or the exit code and what to say:
/// with 0 the usage, for stdout; otherwise for stderr.
fn parse(args: &[OsString]) -> Result<(Tool, &[OsString]), (i32, String)> {
    match args.first().and_then(|a| a.to_str()) {
        Some("claude") => Ok((Tool::Code, &args[1..])),
        Some("codex") => Ok((Tool::Codex, &args[1..])),
        Some("-h" | "--help" | "help") => Err((0, USAGE.into())),
        None => Err((2, USAGE.into())),
        Some(other) => Err((2, format!("consus: \"{other}\" is not a tool this command starts.\n{USAGE}"))),
    }
}

#[cfg(unix)]
fn run(args: &[OsString]) -> Result<i32, String> {
    let (t, rest) = match parse(args) {
        Ok(v) => v,
        Err((0, text)) => {
            println!("{text}");
            return Ok(0);
        }
        Err((code, text)) => {
            eprintln!("{text}");
            return Ok(code);
        }
    };
    refused(t, rest).map_or(Ok(()), Err)?;
    let home = std::env::var_os("HOME").map(PathBuf::from).filter(|h| h.is_absolute()).ok_or("HOME is not set, so the launcher's settings cannot be found.")?;
    let script = prepare(t, &home, rest)?;
    // `sh -c script consus args…`: the script ends in `exec tool "$@"`.
    let err = Command::new("/bin/sh").arg("-c").arg(script).arg(NAME).args(rest).exec();
    Err(format!("{} could not be started: {err}", name(t)))
}

/// Everything before the tool starts: the checks, a fresh read of the
/// org's settings and the key's models, and the tile's setup. The script
/// that starts the tool (POSIX; on Windows a batch script that also
/// carries `rest`, the person's arguments), or the sentence that says why
/// it cannot.
fn prepare(t: Tool, home: &Path, rest: &[OsString]) -> Result<String, String> {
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
    #[cfg(unix)]
    let script = {
        let _ = rest;
        session_script(&host, t, &models, &settings.target, &Start { work: None, clear: false, person, title: true })?
    };
    #[cfg(windows)]
    let script = batch(&super::win::session(&host, t, &models, &settings.target, person.unwrap_or_default(), rest)?)?;
    if let Some(n) = crate::custom::take_notice(key(t)) {
        host.notice(key(t), &n);
    }
    Ok(script)
}

/// An exclusive lock on a file in the launcher's folder, held until dropped.
fn setup_lock(dir: &Path) -> Result<fs::File, String> {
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
#[cfg(unix)]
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
#[cfg(unix)]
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
            let dir = bin_dir(home);
            fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            // symlink() fails when the name exists, so a `consus` made in the
            // meantime is never replaced.
            std::os::unix::fs::symlink(&inner, &outer).map_err(|e| format!("{}: {e}", outer.display()))
        }
        Err(e) => Err(format!("{}: {e}", outer.display())),
    }
}

#[cfg(unix)]
fn link_path(home: &Path) -> PathBuf {
    bin_dir(home).join(NAME)
}

/// Whether ~/.local/bin/consus is the launcher's own link.
#[cfg(unix)]
fn ours(home: &Path) -> bool {
    fs::read_link(link_path(home)).is_ok_and(|t| t == config_dir(home).join(NAME))
}

/// The status, given what the login shell finds for `consus` (None: nothing).
#[cfg(unix)]
fn status_with(home: &Path, shell: &str, found: Option<PathBuf>) -> Status {
    let link = link_path(home);
    if !ours(home) {
        return match fs::symlink_metadata(&link) {
            Ok(_) => Status::Taken { path: link.display().to_string() },
            Err(_) => Status::Failed { message: format!("The launcher could not put the consus command in {}.", bin_dir(home).display()) },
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
#[cfg(unix)]
fn path_line(shell: &str) -> (&'static str, Option<&'static str>) {
    match Path::new(shell).file_name().and_then(|n| n.to_str()).unwrap_or("zsh") {
        "fish" => ("fish_add_path $HOME/.local/bin", None),
        "bash" => ("export PATH=\"$HOME/.local/bin:$PATH\"", Some("~/.bash_profile")),
        _ => ("export PATH=\"$HOME/.local/bin:$PATH\"", Some("~/.zshrc")),
    }
}

/// The command's status, asking the login shell where `consus` is.
#[cfg(unix)]
pub fn status(home: &Path) -> Status {
    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".into());
    status_with(home, &shell, shell_lookup(NAME))
}

// Windows. The launcher is a windowed program there: started from a
// terminal it has no console, and cmd does not wait for it. So `consus` is
// a small batch file, installer/consus.cmd, which the .msi puts in a bin
// folder beside the launcher and adds to the computer's PATH (and takes off
// again at uninstall; installer/consus-path.wxs). It runs the launcher with
// WIN_FLAG. The launcher does the same setup as on macOS and writes a
// batch script that starts the tool; consus.cmd then runs that script in
// the person's own terminal, so the tool has their console, Ctrl+C and
// exit code, as the shell's exec gives it on macOS. Errors and notices are
// lines in that script. The script holds no key: Claude Code and Codex get
// it from the key helper, as on macOS.

/// The argument that tells the launcher it runs for consus.cmd, followed by
/// where to write the script and the person's arguments.
#[cfg_attr(unix, allow(dead_code))]
pub const WIN_FLAG: &str = "--consus-command";


/// What starts the tool on Windows (win::session): the variables to remove
/// and to set, then the program and its arguments, the launcher's first.
#[cfg_attr(unix, allow(dead_code))]
pub(super) struct Session {
    pub title: &'static str,
    pub unset: Vec<String>,
    pub set: Vec<(String, String)>,
    pub program: PathBuf,
    pub args: Vec<OsString>,
}

/// Notices raised while setting up, printed by the script (the launcher
/// itself has no console on Windows).
#[cfg(windows)]
static NOTICES: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// A value inside `set "K=V"` or a quoted path: cmd reads quotes, line
/// breaks and percent signs; the first two are refused, the last doubled.
#[cfg_attr(unix, allow(dead_code))]
fn batch_value(s: &str) -> Result<String, String> {
    if s.chars().any(|c| c == '"' || c.is_control()) {
        return Err(format!("{s} has a character the consus command cannot pass on Windows."));
    }
    Ok(s.replace('%', "%%"))
}

/// One argument for the tool, quoted as Windows programs split their
/// command line, written in a batch file. A .cmd tool (npm's) is started
/// with `call`, which reads percent signs and carets a second time, so
/// those are refused for it rather than escaped twice.
#[cfg_attr(unix, allow(dead_code))]
fn batch_arg(a: &OsString, call: bool) -> Result<String, String> {
    let s = a.to_str().ok_or("An argument is not valid text.")?;
    if s.chars().any(|c| c == '"' || c.is_control()) || (call && s.contains(['%', '^'])) {
        return Err("On Windows, consus cannot pass this argument on. Use claude or codex itself for it.".into());
    }
    // Backslashes before the closing quote would escape it: doubled.
    let trailing = s.len() - s.trim_end_matches('\\').len();
    Ok(format!("\"{}{}\"", s.replace('%', "%%"), "\\".repeat(trailing)))
}

/// A line of text for `echo(`, with what cmd would read escaped. Between
/// double quotes cmd takes `^ & | < >` as they are and would print a caret,
/// so only those outside quotes get one.
#[cfg_attr(unix, allow(dead_code))]
fn echo_text(line: &str) -> String {
    let mut out = String::new();
    let mut quoted = false;
    for c in line.chars().filter(|c| !c.is_control()) {
        match c {
            '"' => {
                quoted = !quoted;
                out.push(c);
            }
            '^' | '&' | '|' | '<' | '>' if !quoted => {
                out.push('^');
                out.push(c);
            }
            '%' => out.push_str("%%"),
            _ => out.push(c),
        }
    }
    out
}

/// The start of every script: the console switches to UTF-8 while it runs,
/// so paths and arguments in any language pass (cmd reads each line of a
/// batch file in the code page of that moment), and END puts the person's
/// code page back. Both lines are plain ASCII.
#[cfg_attr(unix, allow(dead_code))]
const START: &str = "@echo off\r\nfor /f \"tokens=2 delims=:.\" %%c in ('chcp') do set \"CONSUS_CP=%%c\"\r\nchcp 65001 >nul\r\n";
#[cfg_attr(unix, allow(dead_code))]
const END: &str = "chcp %CONSUS_CP% >nul\r\nexit /b %CONSUS_EXIT%\r\n";

/// A script that only prints `text` (to stderr unless the code is 0) and
/// exits with `code`.
#[cfg_attr(unix, allow(dead_code))]
fn say(text: &str, code: i32) -> String {
    let to = if code == 0 { "" } else { "1>&2 " };
    let mut s = String::from(START);
    for l in text.lines() {
        s.push_str(&format!("{to}echo({}\r\n", echo_text(l)));
    }
    s.push_str(&format!("set \"CONSUS_EXIT={code}\"\r\n{END}"));
    s
}

/// The script that starts the tool: notices, the variables, the title,
/// the tool, and its exit code.
#[cfg_attr(unix, allow(dead_code))]
fn batch_with(session: &Session, notices: &[String]) -> Result<String, String> {
    let call = session.program.extension().is_some_and(|e| e.eq_ignore_ascii_case("cmd") || e.eq_ignore_ascii_case("bat"));
    let mut s = String::from(START);
    for n in notices {
        s.push_str(&format!("1>&2 echo(consus: {}\r\n", echo_text(n)));
    }
    for k in &session.unset {
        if !k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Err(format!("The variable {k} has a name the consus command cannot clear on Windows."));
        }
        s.push_str(&format!("set \"{k}=\"\r\n"));
    }
    for (k, v) in &session.set {
        s.push_str(&format!("set \"{k}={}\"\r\n", batch_value(v)?));
    }
    s.push_str(&format!("title {}\r\n", echo_text(session.title)));
    let program = session.program.to_str().ok_or("The tool's path is not valid text.")?;
    let mut line = format!("{}\"{}\"", if call { "call " } else { "" }, batch_value(program)?);
    for a in &session.args {
        line.push(' ');
        line.push_str(&batch_arg(a, call)?);
    }
    s.push_str(&line);
    s.push_str("\r\nset \"CONSUS_EXIT=%ERRORLEVEL%\"\r\n");
    s.push_str(END);
    Ok(s)
}

#[cfg(windows)]
fn batch(session: &Session) -> Result<String, String> {
    let notices = std::mem::take(&mut *NOTICES.lock().unwrap());
    batch_with(session, &notices)
}

/// The launcher, as consus.cmd names it: in the install folder, one above
/// consus.cmd's own bin folder (%~dp0 ends in a backslash).
#[cfg(test)]
const INSTALLED_EXE: &str = "%~dp0..\\consus-launcher.exe";

/// consus.cmd, as installer/consus.cmd holds it (a test keeps the two the
/// same). Its variables end with it.
#[cfg(test)]
fn shim(exe: &str) -> String {
    [
        "@echo off",
        "rem consus: installed with Consus Launcher, which reads it nowhere else.",
        "rem It runs the launcher to set up the tool, then the tool.",
        "setlocal",
        "set \"CONSUS_SCRIPT=%TEMP%\\consus-%RANDOM%-%RANDOM%.cmd\"",
        "del \"%CONSUS_SCRIPT%\" >nul 2>&1",
        &format!("\"{exe}\" {WIN_FLAG} \"%CONSUS_SCRIPT%\" %*"),
        "if exist \"%CONSUS_SCRIPT%\" (call \"%CONSUS_SCRIPT%\") else (1>&2 echo consus: Consus Launcher could not be started. Open it once, then try again.& cmd /c exit 1)",
        "set \"CONSUS_EXIT=%ERRORLEVEL%\"",
        "del \"%CONSUS_SCRIPT%\" >nul 2>&1",
        "exit /b %CONSUS_EXIT%",
        "",
    ]
    .join("\r\n")
}

/// Run by consus.cmd: writes the script to the path it was given and
/// returns 0, or 1 when nothing could be written (consus.cmd then says so).
#[cfg(windows)]
pub fn main_win() -> i32 {
    let mut a = std::env::args_os().skip(2);
    let Some(out) = a.next().map(PathBuf::from).filter(|p| p.is_absolute()) else {
        return 1;
    };
    let args: Vec<OsString> = a.collect();
    let body = match parse(&args) {
        Err((code, text)) => say(&text, code),
        Ok((t, rest)) => refused(t, rest)
            .map_or(Ok(()), Err)
            .and_then(|()| {
                let home = super::win::env_dir("USERPROFILE").ok_or("Could not find your user folder.")?;
                prepare(t, &home, rest)
            })
            .unwrap_or_else(|m| say(&format!("consus: {m}"), 1)),
    };
    i32::from(fs::write(&out, body).is_err())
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

    #[cfg(unix)]
    fn temp_home(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("consus-launcher-command-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[cfg(unix)]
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
        fs::create_dir_all(bin_dir(&other)).unwrap();
        fs::write(link_path(&other), "#!/bin/sh\necho mine\n").unwrap();
        install(&other).unwrap();
        assert_eq!(fs::read_to_string(link_path(&other)).unwrap(), "#!/bin/sh\necho mine\n");
        assert!(matches!(status_with(&other, "/bin/zsh", Some(link_path(&other))), Status::Taken { .. }));
        let _ = fs::remove_dir_all(&home);
        let _ = fs::remove_dir_all(&other);
    }

    #[test]
    fn windows_arguments_are_quoted_as_programs_split_them() {
        let a = |s: &str, call: bool| batch_arg(&OsString::from(s), call);
        assert_eq!(a("fix the bug & ship", false).unwrap(), "\"fix the bug & ship\"");
        assert_eq!(a("C:\\dir\\", false).unwrap(), "\"C:\\dir\\\\\"", "a trailing backslash would escape the quote");
        assert_eq!(a("100%", false).unwrap(), "\"100%%\"");
        assert_eq!(a("", false).unwrap(), "\"\"");
        assert!(a("say \"hi\"", false).is_err());
        assert!(a("two\nlines", false).is_err());
        assert!(a("100%", true).is_err(), "call reads % twice");
        assert!(a("a^b", true).is_err(), "call doubles carets");
        assert!(a("a^b", false).is_ok());
    }

    #[test]
    fn the_windows_script_sets_up_and_starts_the_tool() {
        let session = Session {
            title: "Consus - Claude Code",
            unset: vec!["ANTHROPIC_API_KEY".into(), "CLAUDE_CONFIG_DIR".into()],
            set: vec![("CLAUDE_CONFIG_DIR".into(), "C:\\Users\\ken\\.claude-consus-gateway".into())],
            program: PathBuf::from("C:\\Users\\ken\\.local\\bin\\claude.exe"),
            args: os(&["--settings", "C:\\s.json", "fix it"]),
        };
        let s = batch_with(&session, &["Codex could not list its models.".into()]).unwrap();
        assert_eq!(
            s,
            format!(
                "{START}\
             1>&2 echo(consus: Codex could not list its models.\r\n\
             set \"ANTHROPIC_API_KEY=\"\r\n\
             set \"CLAUDE_CONFIG_DIR=\"\r\n\
             set \"CLAUDE_CONFIG_DIR=C:\\Users\\ken\\.claude-consus-gateway\"\r\n\
             title Consus - Claude Code\r\n\
             \"C:\\Users\\ken\\.local\\bin\\claude.exe\" \"--settings\" \"C:\\s.json\" \"fix it\"\r\n\
             set \"CONSUS_EXIT=%ERRORLEVEL%\"\r\n{END}"
            )
        );
        // npm's .cmd needs call; a variable name cmd would misread is refused.
        let npm = Session { program: PathBuf::from("C:\\npm\\codex.cmd"), args: vec![], ..session };
        assert!(batch_with(&npm, &[]).unwrap().contains("call \"C:\\npm\\codex.cmd\"\r\n"));
        let odd = Session { unset: vec!["CLAUDE_X&calc".into()], ..npm };
        assert!(batch_with(&odd, &[]).is_err());
    }

    #[test]
    fn what_the_windows_script_prints_is_escaped() {
        assert_eq!(echo_text("a & b | c > d < e ^ 5%"), "a ^& b ^| c ^> d ^< e ^^ 5%%");
        assert_eq!(echo_text("consus: \"a & b\" is not a tool"), "consus: \"a & b\" is not a tool", "quoted: as it is");
        assert_eq!(say("Usage: x\nmore", 0), format!("{START}echo(Usage: x\r\necho(more\r\nset \"CONSUS_EXIT=0\"\r\n{END}"));
        assert_eq!(say("consus: no", 2), format!("{START}1>&2 echo(consus: no\r\nset \"CONSUS_EXIT=2\"\r\n{END}"));
        assert!(START.is_ascii() && END.is_ascii());
    }

    #[test]
    fn consus_cmd_runs_the_installed_launcher_then_its_script() {
        let s = shim(INSTALLED_EXE);
        assert!(s.contains("\"%~dp0..\\consus-launcher.exe\" --consus-command \"%CONSUS_SCRIPT%\" %*\r\n"));
        assert!(s.contains("call \"%CONSUS_SCRIPT%\""));
        assert!(s.ends_with("exit /b %CONSUS_EXIT%\r\n"));
        assert_eq!(include_str!("../../installer/consus.cmd"), s, "installer/consus.cmd is what shim() writes");
    }

    #[test]
    fn the_installer_ships_consus_cmd_and_puts_its_folder_on_path() {
        let conf: Value = serde_json::from_str(include_str!("../../tauri.windows.conf.json")).unwrap();
        assert_eq!(conf["bundle"]["resources"]["installer/consus.cmd"], "bin/consus.cmd");
        // Git Bash runs only commands without an extension: consus runs consus.cmd.
        assert_eq!(conf["bundle"]["resources"]["installer/consus"], "bin/consus");
        let sh = include_str!("../../installer/consus");
        assert!(sh.starts_with("#!/bin/sh\n") && !sh.contains('\r'));
        // It runs the launcher itself, never consus.cmd: cmd would read the
        // person's arguments a second time.
        assert!(sh.contains("\"$basedir/../consus-launcher.exe\" --consus-command \"$script\" \"$@\""));
        assert!(!sh.contains("consus.cmd\" \"$@\""));
        let wix = &conf["bundle"]["windows"]["wix"];
        assert_eq!(wix["fragmentPaths"], json!(["installer/consus-path.wxs"]));
        assert_eq!(wix["componentRefs"], json!(["ConsusCommandPath"]));
        let wxs = include_str!("../../installer/consus-path.wxs");
        assert!(wxs.contains("<Component Id=\"ConsusCommandPath\""));
        assert!(wxs.contains("Name=\"PATH\" Value=\"[INSTALLDIR]bin\""));
        // The program consus.cmd starts is the one the .msi installs.
        let cargo = include_str!("../../Cargo.toml");
        assert!(cargo.contains("name = \"consus-launcher\""));
        let tauri: Value = serde_json::from_str(include_str!("../../tauri.conf.json")).unwrap();
        assert!(tauri.get("mainBinaryName").is_none(), "a mainBinaryName would rename the .exe consus.cmd starts");
    }

    #[cfg(unix)]
    #[test]
    fn usage_and_unknown_tools_start_nothing() {
        assert_eq!(run(&os(&[])), Ok(2));
        assert_eq!(run(&os(&["--help"])), Ok(0));
        assert_eq!(run(&os(&["pi"])), Ok(2));
    }
}
