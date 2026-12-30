// Windows: find, set up, and start each tool. Checked on Windows 11 ARM64,
// 2026-09-25.
//
// Store (MSIX) apps: Claude starts through its app execution alias, which
// keeps its package identity. ChatGPT has no alias for the app, so it starts
// from its executable directly, which is also how its environment gets the
// key. Command-line tools open in a console window of their own, with the
// environment set on the process itself, no shell script in between.
// Windows are not placed in the glass yet.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{LazyLock, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use base64::Engine as _;
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager};

use super::{
    chatgpt_catalog, chatgpt_no_catalog, claude_code_policy, helper_path, key, launch_claude_connectors, name, ours, output_within, track,
    Running, Tool, CLINE_ICON, CODEX_HELPER_NAME, CODEX_NO_LIST, CODE_HELPER_NAME, HELPER_NAME, OPENCODE_ICON, PI_HELPER_NAME, PI_ICON,
};
use crate::models::Target;
use crate::{chatgpt, claude_code, cline, codex, config, keychain, opencode, pi};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;

/// A helper command that must not flash a console window over the app.
pub(super) fn hidden(program: impl AsRef<OsStr>) -> Command {
    let mut c = Command::new(program);
    c.creation_flags(CREATE_NO_WINDOW).stdin(Stdio::null());
    c
}

pub(super) fn env_dir(var: &str) -> Option<PathBuf> {
    std::env::var_os(var).map(PathBuf::from)
}

/// Whether a path exists. App execution aliases are reparse points that
/// `exists()` cannot follow, so look at the entry itself.
fn present(p: &Path) -> bool {
    p.symlink_metadata().is_ok()
}

/// A Store package's install folder, or None, and when that was checked.
type Lookup = (Option<PathBuf>, Instant);

/// The last lookup for each Store package.
static PACKAGES: LazyLock<Mutex<HashMap<&'static str, Lookup>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

/// A Store package's install folder, asked of PowerShell (about a second),
/// remembered; "not installed" is asked again after a minute.
fn package_dir(package: &'static str) -> Option<PathBuf> {
    if let Some((dir, at)) = PACKAGES.lock().unwrap().get(package).cloned() {
        if dir.as_ref().is_some_and(|d| d.exists()) || (dir.is_none() && at.elapsed() < Duration::from_secs(60)) {
            return dir;
        }
    }
    let script = format!("(Get-AppxPackage -Name '{package}' | Select-Object -First 1).InstallLocation");
    let dir = hidden("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .filter(|p| p.exists());
    PACKAGES.lock().unwrap().insert(package, (dir.clone(), Instant::now()));
    dir
}

fn claude_desktop_exe() -> Option<PathBuf> {
    let local = env_dir("LOCALAPPDATA")?;
    let alias = local.join("Microsoft\\WindowsApps\\claude-desktop.exe");
    if present(&alias) {
        return Some(alias);
    }
    let classic = local.join("AnthropicClaude\\claude.exe");
    classic.exists().then_some(classic)
}

fn chatgpt_exe() -> Option<PathBuf> {
    let exe = package_dir("OpenAI.Codex")?.join("app\\ChatGPT.exe");
    exe.exists().then_some(exe)
}

/// The ChatGPT app's Codex engine: its model catalog comes from it, and it
/// stands in for Codex CLI when that is not installed. Since ChatGPT
/// 26.1123 the engine runs from inside the Store package
/// (`app\\resources\\codex.exe`) and is no longer copied out. Before that
/// Windows refused to run it from there ("Access is denied"), and the app
/// kept a runnable copy in `%LOCALAPPDATA%\\OpenAI\\Codex\\bin\\<version>`.
/// The package's engine comes first: an updated ChatGPT leaves its old
/// copies behind, and their model lists are out of date.
fn chatgpt_codex() -> Option<PathBuf> {
    let packaged = package_dir("OpenAI.Codex").map(|d| d.join(PACKAGED_CODEX));
    let copies = env_dir("LOCALAPPDATA").map(|d| d.join("OpenAI\\Codex\\bin"));
    pick_codex(packaged, copies.as_deref(), starts)
}

/// The engine inside ChatGPT's Store package, from 26.1123.
const PACKAGED_CODEX: &str = "app\\resources\\codex.exe";

/// The package's engine when it is there and Windows lets it start, else
/// the newest copy under `copies`.
fn pick_codex(packaged: Option<PathBuf>, copies: Option<&Path>, starts: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    packaged.filter(|p| p.is_file() && starts(p)).or_else(|| copies.and_then(newest_copy))
}

/// The most recently written `<version>\\codex.exe` under `bin`.
fn newest_copy(bin: &Path) -> Option<PathBuf> {
    std::fs::read_dir(bin)
        .ok()?
        .flatten()
        .map(|e| e.path().join("codex.exe"))
        .filter(|p| p.exists())
        .max_by_key(|p| p.metadata().and_then(|m| m.modified()).ok())
}

/// Per program: whether it started, and when that was asked.
static STARTS: LazyLock<Mutex<HashMap<PathBuf, (bool, Instant)>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

/// Whether Windows lets this program start (`--version` answers). The tiles
/// ask on every refresh, so a yes is kept; a no is asked again after a
/// minute, so one slow first start does not hold the old copy in place.
/// The package's path carries its version, so an updated ChatGPT is asked
/// afresh.
fn starts(program: &Path) -> bool {
    if let Some((ok, at)) = STARTS.lock().unwrap().get(program).copied() {
        if ok || at.elapsed() < Duration::from_secs(60) {
            return ok;
        }
    }
    let ok = output_within(hidden(program).arg("--version"), Duration::from_secs(10)).is_some();
    STARTS.lock().unwrap().insert(program.to_path_buf(), (ok, Instant::now()));
    ok
}

/// A command-line tool, from where its installers put it, else the PATH.
fn cli(program: &str) -> Option<PathBuf> {
    let home = env_dir("USERPROFILE");
    let appdata = env_dir("APPDATA");
    let candidates = [
        home.as_ref().map(|h| h.join(".local\\bin").join(format!("{program}.exe"))),
        appdata.map(|a| a.join("npm").join(format!("{program}.cmd"))),
        // OpenCode's install script (opencode.ai/install, under Git Bash): %USERPROFILE%\.opencode\bin.
        home.zip(super::own_bin_dir(program)).map(|(h, d)| h.join(d).join(format!("{program}.exe"))),
    ];
    if let Some(p) = candidates.into_iter().flatten().find(|p| p.exists()) {
        return Some(p);
    }
    let out = hidden("where.exe").arg(program).output().ok()?;
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|l| PathBuf::from(l.trim()))
        .find(|p| p.exists() && p.extension().is_some_and(|e| e != "ps1"))
}

fn terminal_cli(t: Tool) -> Option<PathBuf> {
    match t {
        Tool::Code => cli("claude"),
        Tool::Codex => cli("codex").or_else(chatgpt_codex),
        Tool::Pi => cli("pi"),
        Tool::OpenCode => cli("opencode"),
        Tool::Cline => cli("cline"),
        Tool::Desktop | Tool::ChatGpt | Tool::Factory | Tool::VsCode => None,
    }
}

/// A file somewhere in a folder tree, found by name (a Store package puts
/// its logos in Assets, assets, or Images).
fn find_file(dir: &Path, file: &str, depth: u32) -> Option<PathBuf> {
    let entries: Vec<_> = std::fs::read_dir(dir).ok()?.flatten().collect();
    if let Some(e) = entries.iter().find(|e| e.file_name().to_string_lossy().eq_ignore_ascii_case(file)) {
        return Some(e.path());
    }
    if depth == 0 {
        return None;
    }
    entries
        .iter()
        .filter(|e| e.path().is_dir() && e.file_name() != "node_modules")
        .find_map(|e| find_file(&e.path(), file, depth - 1))
}

fn b64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

/// Per tool: the tile icon, worked out once per run.
static ICONS: LazyLock<Mutex<HashMap<&'static str, Option<String>>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

/// The tile icon. The Store packages' own app icons: Claude's full icon;
/// ChatGPT ships its logo only without a background, so it goes on a white
/// rounded square like the Mac icon. Terminal tools wear Windows Terminal's.
fn icon(t: Tool) -> Option<String> {
    let k = super::key(t);
    if let Some(i) = ICONS.lock().unwrap().get(k) {
        return i.clone();
    }
    let png = |package: &'static str, file: &str| {
        let dir = package_dir(package)?;
        std::fs::read(find_file(&dir, file, 3)?).ok()
    };
    let made = match t {
        Tool::Desktop => png("Claude", "Square44x44Logo.targetsize-256.png").map(|b| format!("data:image/png;base64,{}", b64(&b))),
        Tool::ChatGpt => png("OpenAI.Codex", "Square44x44Logo.targetsize-256_altform-lightunplated.png").map(|b| {
            let svg = format!(
                "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 256 256'><rect width='256' height='256' rx='58' fill='#fff'/><image href='data:image/png;base64,{}' x='44' y='44' width='168' height='168'/></svg>",
                b64(&b)
            );
            format!("data:image/svg+xml;base64,{}", b64(svg.as_bytes()))
        }),
        Tool::Code | Tool::Codex => png("Microsoft.WindowsTerminal", "Square44x44Logo.targetsize-256.png")
            .map(|b| format!("data:image/png;base64,{}", b64(&b))),
        Tool::Pi => Some(format!("data:image/svg+xml;base64,{}", b64(PI_ICON.as_bytes()))),
        Tool::OpenCode => Some(format!("data:image/svg+xml;base64,{}", b64(OPENCODE_ICON.as_bytes()))),
        Tool::Cline => Some(format!("data:image/svg+xml;base64,{}", b64(CLINE_ICON.as_bytes()))),
        // VS Code's comes from its own install (tools/vscode.rs).
        Tool::Factory | Tool::VsCode => None,
    };
    ICONS.lock().unwrap().insert(k, made.clone());
    made
}

/// Whether Claude Desktop's gateway settings come from a machine-wide
/// registry policy (Intune, Group Policy), which the app obeys over any
/// local config.
pub fn claude_desktop_policy() -> bool {
    ["HKLM\\SOFTWARE\\Policies\\Claude", "HKCU\\SOFTWARE\\Policies\\Claude"].iter().any(|key| {
        hidden("reg").args(["query", key, "/v", "inferenceProvider"]).output().is_ok_and(|o| o.status.success())
    })
}

/// Whether a registry policy key holds `value`, as the portal's lock
/// script writes it.
pub fn has_policy(key: &str, value: &str) -> bool {
    hidden("reg").args(["query", key, "/v", value]).output().is_ok_and(|o| o.status.success())
}

/// Installed, and the tile's icon.
pub fn status(t: Tool) -> (bool, Option<String>) {
    let installed = match t {
        Tool::Desktop => claude_desktop_exe().is_some(),
        Tool::ChatGpt => chatgpt_exe().is_some(),
        Tool::Code | Tool::Codex | Tool::Pi | Tool::OpenCode | Tool::Cline => terminal_cli(t).is_some(),
        // macOS only until its Windows release; tools.rs never offers it here.
        Tool::Factory => false,
        // Found by tools/vscode.rs; detect_tools never asks here.
        Tool::VsCode => false,
    };
    (installed, icon(t))
}

/// Process ids running from inside a folder. By folder, not by name:
/// Windows matches names without case, and Claude Code's claude.exe would
/// otherwise count as Claude Desktop's Claude.exe.
fn pids_in(dir: &Path) -> Vec<u32> {
    let script = format!(
        "Get-CimInstance Win32_Process | Where-Object {{ $_.ExecutablePath -and $_.ExecutablePath.StartsWith('{}', [StringComparison]::OrdinalIgnoreCase) }} | ForEach-Object {{ $_.ProcessId }}",
        dir.display().to_string().replace('\'', "''")
    );
    let Ok(out) = hidden("powershell").args(["-NoProfile", "-NonInteractive", "-Command", &script]).output() else {
        return Vec::new();
    };
    String::from_utf8_lossy(&out.stdout).lines().filter_map(|l| l.trim().parse().ok()).collect()
}

/// Every running process id, from one tasklist call.
fn all_pids() -> Vec<u32> {
    let Ok(out) = hidden("tasklist").args(["/FO", "CSV", "/NH"]).output() else {
        return Vec::new();
    };
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| l.split("\",\"").nth(1).and_then(|p| p.trim_matches('"').parse().ok()))
        .collect()
}

/// A running process's command line (Win32_Process.CommandLine).
pub(super) fn command_line(pid: u32) -> Option<String> {
    let q = format!("(Get-CimInstance Win32_Process -Filter 'ProcessId={pid}').CommandLine");
    let o = hidden("powershell").args(["-NoProfile", "-NonInteractive", "-Command", &q]).output().ok()?;
    Some(String::from_utf8_lossy(&o.stdout).trim().to_string()).filter(|c| !c.is_empty())
}

/// Ends a process and what it started.
pub(super) fn end_tree(pid: u32) {
    let _ = hidden("taskkill").args(["/PID", &pid.to_string(), "/T", "/F"]).output();
}

pub(super) fn alive(pid: u32) -> bool {
    hidden("tasklist")
        .args(["/FI", &format!("PID eq {pid}"), "/FO", "CSV", "/NH"])
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).contains(&format!("\"{pid}\"")))
        .unwrap_or(false)
}

/// Closes a running app so it rereads its config: these apps read it only
/// at startup. Asked first, the way its close button would; but closing the
/// window only hides these apps to the tray, so after a moment it is ended.
/// It is reopened right away, and its conversations live on the server.
fn quit_running(t: Tool, dir: &Path) -> Result<(), String> {
    let running = pids_in(dir);
    if running.is_empty() {
        return Ok(());
    }
    let kill = |force: bool| {
        for pid in &running {
            let mut c = hidden("taskkill");
            c.args(["/PID", &pid.to_string(), "/T"]);
            if force {
                c.arg("/F");
            }
            let _ = c.output();
        }
    };
    kill(false);
    for round in 0..20 {
        thread::sleep(Duration::from_millis(250));
        let now = all_pids();
        if !running.iter().any(|p| now.contains(p)) {
            return Ok(());
        }
        if round == 8 {
            kill(true);
        }
    }
    Err(format!("{} is still running. Close it and try again.", name(t)))
}

/// Whether Claude Desktop or ChatGPT is running.
pub fn running(t: Tool) -> bool {
    app_dir(t).is_some_and(|d| !pids_in(&d).is_empty())
}

/// Closes Claude Desktop or ChatGPT if it is running, so the config can be
/// removed without the app writing it back on its way out.
pub fn quit(t: Tool) -> Result<(), String> {
    app_dir(t).map_or(Ok(()), |d| quit_running(t, &d))
}

/// Starts a Store app the way the Start menu does, and returns its main
/// process. The package family name comes from the install folder,
/// <name>_<version>_<arch>__<publisher id>; `app_id` is the manifest's
/// Application Id.
fn activate_package(dir: &Path, app_id: &str) -> Result<u32, String> {
    let folder = dir.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let (head, publisher) = folder.rsplit_once("__").ok_or_else(|| format!("{} is not a Store package folder.", dir.display()))?;
    let family = format!("{}_{publisher}", head.split('_').next().unwrap_or(head));
    // explorer.exe exits at once whatever happens; the app's process is what counts.
    let _ = hidden("explorer.exe").arg(format!("shell:AppsFolder\\{family}!{app_id}")).status();
    for _ in 0..40 {
        if let Some(pid) = main_pid_in(dir) {
            return Ok(pid);
        }
        thread::sleep(Duration::from_millis(500));
    }
    Err("ChatGPT did not start.".into())
}

/// The app's main process among those running from its folder: the one no
/// other of them started.
fn main_pid_in(dir: &Path) -> Option<u32> {
    let script = format!(
        "Get-CimInstance Win32_Process | Where-Object {{ $_.ExecutablePath -and $_.ExecutablePath.StartsWith('{}', [StringComparison]::OrdinalIgnoreCase) }} | ForEach-Object {{ \"$($_.ProcessId) $($_.ParentProcessId)\" }}",
        dir.display().to_string().replace('\'', "''")
    );
    let out = hidden("powershell").args(["-NoProfile", "-NonInteractive", "-Command", &script]).output().ok()?;
    let pairs: Vec<(u32, u32)> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| {
            let mut it = l.split_whitespace();
            Some((it.next()?.parse().ok()?, it.next()?.parse().ok()?))
        })
        .collect();
    pairs.iter().find(|(_, parent)| !pairs.iter().any(|(pid, _)| pid == parent)).map(|(pid, _)| *pid)
}

/// The folder an app runs from: its Store package, or a classic install.
fn app_dir(t: Tool) -> Option<PathBuf> {
    match t {
        Tool::Desktop => package_dir("Claude").or_else(|| env_dir("LOCALAPPDATA").map(|l| l.join("AnthropicClaude"))),
        Tool::ChatGpt => package_dir("OpenAI.Codex"),
        _ => None,
    }
}

/// Removes the variables a tool must not inherit: another session's, or
/// credentials that would let it reach something other than Consus.
fn scrub(cmd: &mut Command, drop: impl Fn(&str) -> bool) {
    for (k, _) in std::env::vars_os() {
        if drop(&k.to_string_lossy().to_uppercase()) {
            cmd.env_remove(k);
        }
    }
}

/// The `codex` the launcher runs for `codex mcp logout`, with no console
/// window.
pub(super) fn codex_command() -> Option<Command> {
    let mut c = cli_command(&terminal_cli(Tool::Codex)?);
    c.creation_flags(CREATE_NO_WINDOW);
    Some(c)
}

/// The `claude` the launcher runs for `claude mcp`, with no console window.
pub(super) fn claude_command() -> Option<Command> {
    let mut c = cli_command(&terminal_cli(Tool::Code)?);
    c.creation_flags(CREATE_NO_WINDOW);
    Some(c)
}

/// The `claude` for a run that carries values an admin typed: never
/// through cmd.exe. A native claude.exe runs as it is; npm's claude.cmd is
/// replaced by node.exe running Claude Code's script, both by full path.
pub(super) fn claude_command_direct() -> Result<Command, String> {
    let exe = terminal_cli(Tool::Code).ok_or("Claude Code was not found.")?;
    let mut c = if is_script(&exe) {
        let dirs: Vec<PathBuf> = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
        let (node, script) = super::connectors::node_and_script(&exe, &dirs)
            .ok_or("Node.js was not found next to Claude Code or on PATH, and it will not be run through cmd.exe.")?;
        let mut c = Command::new(node);
        c.arg(script);
        c
    } else {
        Command::new(exe)
    };
    c.creation_flags(CREATE_NO_WINDOW);
    Ok(c)
}

fn is_script(exe: &Path) -> bool {
    exe.extension().is_some_and(|e| e.eq_ignore_ascii_case("cmd") || e.eq_ignore_ascii_case("bat"))
}

/// Runs a command-line tool; npm installs it as a .cmd, which needs cmd.
fn cli_command(exe: &Path) -> Command {
    if is_script(exe) {
        let mut c = Command::new("cmd.exe");
        c.args(["/d", "/c"]).arg(exe);
        c
    } else {
        Command::new(exe)
    }
}

/// cli_command with arguments that can hold spaces (files in the person's
/// folder). A .cmd goes through `cmd.exe /d /v:off /s /c ""<tool>" "<arg>" …"`
/// (super::cmd_quoted_line): with /s cmd drops only the outer pair of
/// quotes and runs the rest as it is, where plain /c with more than two
/// quotes would drop the first and the last and break both paths; /v:off
/// keeps a `!` in a path. None, with a log line, when a part cannot be
/// passed that way: the caller starts the tool without these arguments, so
/// without the label.
fn cli_command_with(exe: &Path, args: &[&OsStr]) -> Option<Command> {
    if !is_script(exe) {
        let mut c = Command::new(exe);
        c.args(args);
        return Some(c);
    }
    let parts: Option<Vec<&str>> = std::iter::once(exe.as_os_str()).chain(args.iter().copied()).map(|a| a.to_str()).collect();
    let Some(line) = parts.and_then(|p| super::cmd_quoted_line(&p)) else {
        let name = exe.file_name().unwrap_or_default().to_string_lossy();
        eprintln!("label not shown: a path for {name} cannot be passed through cmd.exe (a quote, a percent sign, or not plain text)");
        return None;
    };
    let mut c = Command::new("cmd.exe");
    c.args(["/d", "/v:off", "/s", "/c"]).raw_arg(line);
    Some(c)
}

pub fn launch(app: AppHandle, t: Tool, models: &Value, target: &Target) -> Result<(), String> {
    let home = env_dir("USERPROFILE").ok_or("Could not find your user folder.")?;
    // Already ours: its window stays where it is (no placement on Windows yet).
    if ours(&app, t).iter().any(|r| alive(r.pid)) {
        return Ok(());
    }
    let helper_dir = app.path().app_config_dir().map_err(|e| e.to_string())?;
    let work = claude_code::work_dir(&home);
    let console = matches!(t, Tool::Code | Tool::Codex | Tool::Pi | Tool::OpenCode | Tool::Cline);
    let mut cmd = match t {
        Tool::Factory => return Err("Factory is not available on Windows yet.".into()),
        Tool::VsCode => return Err("VS Code is opened by tools/vscode.rs.".into()),
        Tool::Desktop => {
            let exe = claude_desktop_exe().ok_or("Claude is not installed.")?;
            if claude_desktop_policy() {
                // Set up by the organization's policy: open it as it is. If
                // it is already open, starting it again brings it forward.
                if app_dir(t).is_some_and(|d| !pids_in(&d).is_empty()) {
                    let _ = Command::new(exe).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
                    return Ok(());
                }
            } else {
                if let Some(dir) = app_dir(t) {
                    quit_running(t, &dir)?;
                }
                let helper = helper_path(&helper_dir, HELPER_NAME);
                config::write_helper(&helper)?;
                config::write_claude_desktop(&home, &helper, models, target)?;
            }
            let mut c = Command::new(exe);
            scrub(&mut c, |n| super::terminal::CLAUDE_SCRUB.matches(n));
            c
        }
        Tool::ChatGpt => {
            let dir = app_dir(t).ok_or("ChatGPT is not installed.")?;
            quit_running(t, &dir)?;
            keychain::get_key().ok_or("No key in the keychain. Connect first.")?;
            let helper = helper_path(&helper_dir, CODEX_HELPER_NAME);
            config::write_helper(&helper)?;
            let catalog = chatgpt_catalog(&app, chatgpt_codex().as_deref(), models, target, &helper_dir.join(super::CHATGPT_CATALOG));
            if let Err(miss) = catalog {
                let _ = app.emit("tool-notice", json!({ "tool": key(t), "message": chatgpt_no_catalog(miss) }));
            }
            chatgpt::write_config(&home, models, target, catalog.ok().as_deref(), &helper)?;
            // ChatGPT runs only when Windows starts it through its package
            // (since 26.924, started directly it stops with "The process has
            // no package identity"), and that start passes no environment:
            // the app gets the key from the helper instead.
            let pid = activate_package(&dir, "App")?;
            track(&app, Running { tool: t, pid, terminal: None, copy: false }, move || {
                while alive(pid) {
                    thread::sleep(Duration::from_secs(2));
                }
                pid
            });
            return Ok(());
        }
        Tool::Code => {
            let exe = terminal_cli(t).ok_or("Claude Code is not installed.")?;
            // Under the organization's policy the launcher writes nothing,
            // and removes the connectors it added before the lock came.
            let locked = claude_code_policy();
            if !locked {
                let helper = helper_path(&helper_dir, CODE_HELPER_NAME);
                config::write_helper(&helper)?;
                claude_code::write_settings(&home, &helper, models, target)?;
            }
            launch_claude_connectors(&app, &home, target, locked);
            // The org's label as the status line, in a --settings file of
            // its own (claude_code::label_settings): the tile passes none
            // otherwise, so without a label it starts as it always has.
            let label = claude_code::label_settings(target);
            let file = if locked || label.is_empty() { None } else { Some(claude_code::write_session_settings(&home, &Value::Object(label))?) };
            let mut c = file
                .and_then(|f| cli_command_with(&exe, &[OsStr::new("--settings"), f.as_os_str()]))
                .unwrap_or_else(|| cli_command(&exe));
            scrub(&mut c, |n| super::terminal::CLAUDE_SCRUB.matches(n));
            c.env("CLAUDE_CONFIG_DIR", claude_code::profile_dir(&home));
            c
        }
        Tool::Codex => {
            let exe = terminal_cli(t).ok_or("Codex is not installed.")?;
            let key = keychain::get_key().ok_or("No key in the keychain. Connect first.")?;
            let profile = codex::profile_dir(&home);
            std::fs::create_dir_all(&profile).map_err(|e| format!("{}: {e}", profile.display()))?;
            let mut list = cli_command(&exe);
            list.args(["debug", "models", "--bundled"]).env("CODEX_HOME", &profile).creation_flags(CREATE_NO_WINDOW);
            let bundled = output_within(&mut list, Duration::from_secs(20)).and_then(|s| serde_json::from_str::<Value>(&s).ok());
            if bundled.is_none() {
                // `key` here is the API key; the tool's key is super::key.
                let _ = app.emit("tool-notice", json!({ "tool": super::key(t), "message": CODEX_NO_LIST }));
            }
            codex::write_config(&home, models, bundled.as_ref(), target, None)?;
            // One left by an earlier run holds the key it started with.
            super::connectors::stop_codex_daemon(&app, &home);
            let mut c = cli_command(&exe);
            if exe.ends_with(PACKAGED_CODEX) {
                // ChatGPT's own engine (26.1123), standing in for Codex CLI:
                // run outside the app it stops with "this CLI has no complete
                // local package" unless told to work without the app's
                // background server. Only this engine gets the switch; a
                // Codex CLI or an older copy may not know it.
                c.arg("--no-daemon");
            }
            scrub(&mut c, |n| super::terminal::CODEX_SCRUB.matches(n));
            c.env("CODEX_HOME", &profile).env("CONSUS_API_KEY", key);
            c
        }
        Tool::Pi => {
            let exe = terminal_cli(t).ok_or("Pi is not installed.")?;
            let helper = helper_path(&helper_dir, PI_HELPER_NAME);
            config::write_helper(&helper)?;
            pi::write_config(&home, &helper, models, target)?;
            // The org's label in Pi's footer (pi.rs); without one, no -e.
            let mut c = pi::write_label_extension(&helper_dir, target)?
                .and_then(|f| cli_command_with(&exe, &[OsStr::new("-e"), f.as_os_str()]))
                .unwrap_or_else(|| cli_command(&exe));
            scrub(&mut c, |n| super::terminal::PI_SCRUB.matches(n));
            c.env("PI_CODING_AGENT_DIR", pi::profile_dir(&home));
            for (k, v) in crate::policy::policy().pi_env() {
                c.env(k, v);
            }
            c
        }
        // As Codex: the key from the keychain into the tool's environment.
        Tool::OpenCode => {
            let exe = terminal_cli(t).ok_or("OpenCode is not installed.")?;
            let key = keychain::get_key().ok_or("No key in the keychain. Connect first.")?;
            // Under the organization's managed config this writes nothing.
            opencode::write_config(&home, Path::new(crate::policy::policy().opencode_lock_path()), models, target)?;
            let mut c = cli_command(&exe);
            scrub(&mut c, |n| super::terminal::OPENCODE_SCRUB.matches(n));
            c.env("OPENCODE_CONFIG_DIR", opencode::profile_dir(&home)).env("CONSUS_API_KEY", key);
            // Its own database (opencode.rs, db_path).
            c.env("OPENCODE_DB", opencode::db_path(&home));
            // Its own prompt history and logs (opencode.rs, xdg_dirs).
            for (k, v) in opencode::xdg_dirs(&home) {
                c.env(k, v);
            }
            for (k, v) in crate::policy::policy().env_of("opencode") {
                c.env(k, v);
            }
            c
        }
        Tool::Cline => {
            let exe = terminal_cli(t).ok_or("Cline is not installed.")?;
            let key = keychain::get_key().ok_or("No key in the keychain. Connect first.")?;
            cline::write_config(&home, models, target)?;
            super::stop_cline_hub(&home);
            let mut c = cli_command(&exe);
            scrub(&mut c, |n| super::terminal::CLINE_SCRUB.matches(n));
            c.env("CLINE_DIR", cline::profile_dir(&home)).env("OPENAI_API_KEY", key);
            for (k, v) in crate::policy::policy().env_of("cline") {
                c.env(k, v);
            }
            // The data folder CLINE_SANDBOX names: the profile's own (cline.rs, the hub).
            c.env("CLINE_SANDBOX_DATA_DIR", cline::data_dir(&home));
            // The key is in OPENAI_API_KEY, which the agent's commands
            // inherit: an OpenAI SDK in one sends it to OPENAI_BASE_URL,
            // or to api.openai.com when unset. So name the gateway.
            c.env("OPENAI_BASE_URL", target.v1());
            c
        }
    };
    if console {
        std::fs::create_dir_all(&work).map_err(|e| format!("{}: {e}", work.display()))?;
        cmd.current_dir(&work).creation_flags(CREATE_NEW_CONSOLE);
    } else {
        cmd.stdout(Stdio::null()).stderr(Stdio::null());
    }
    let mut child = cmd.spawn().map_err(|e| format!("{}: {e}", name(t)))?;
    let pid = child.id();
    track(&app, Running { tool: t, pid, terminal: None, copy: false }, move || {
        let _ = child.wait();
        pid
    });
    Ok(())
}

/// What starts Claude Code or Codex for the `consus` command (command.rs),
/// in the person's own folder. The tile's setup, with what the macOS
/// command keeps that the tile, starting in an empty folder, does not need:
/// Claude Code starts with the launcher's --settings file, which a folder's
/// own .claude/settings.json cannot override; Codex gets its key from the
/// helper, never from a variable a folder's config could hand on, and the
/// person's own CONSUS_API_KEY is cleared for the same reason.
pub(super) fn session(
    host: &dyn super::Host,
    t: Tool,
    models: &Value,
    target: &Target,
    person: Vec<(String, String)>,
    rest: &[std::ffi::OsString],
) -> Result<super::command::Session, String> {
    let home = host.home().ok_or("No home folder.")?;
    let helper_dir = host.config_dir().ok_or("No folder for the launcher's files.")?;
    let named = |drop: &dyn Fn(&str) -> bool| -> Vec<String> {
        std::env::vars_os().map(|(k, _)| k.to_string_lossy().into_owned()).filter(|k| drop(&k.to_uppercase())).collect()
    };
    match t {
        Tool::Code => {
            let exe = terminal_cli(t).ok_or("Claude Code is not installed.")?;
            let locked = claude_code_policy();
            let helper = helper_path(&helper_dir, CODE_HELPER_NAME);
            if !locked {
                config::write_helper(&helper)?;
                claude_code::write_settings(&home, &helper, models, target)?;
            }
            launch_claude_connectors(host, &home, target, locked);
            let doc = claude_code::session_settings(&helper, models, target, locked, &person)?;
            let file = claude_code::write_session_settings(&home, &doc)?;
            let mut args = vec!["--settings".into(), file.into_os_string()];
            args.extend(rest.iter().cloned());
            Ok(super::command::Session {
                title: "Consus - Claude Code",
                unset: named(&|n| super::terminal::CLAUDE_SCRUB.matches(n)),
                set: vec![
                    ("CLAUDE_CONFIG_DIR".into(), claude_code::profile_dir(&home).display().to_string()),
                    ("CLAUDE_CODE_DISABLE_TERMINAL_TITLE".into(), "1".into()),
                ],
                program: exe,
                args,
            })
        }
        Tool::Codex => {
            let exe = terminal_cli(t).ok_or("Codex is not installed.")?;
            keychain::get_key().ok_or("Not signed in. Open Consus Launcher and sign in first.")?;
            let helper = helper_path(&helper_dir, CODEX_HELPER_NAME);
            config::write_helper(&helper)?;
            let profile = codex::profile_dir(&home);
            std::fs::create_dir_all(&profile).map_err(|e| format!("{}: {e}", profile.display()))?;
            let mut list = cli_command(&exe);
            list.args(["debug", "models", "--bundled"]).env("CODEX_HOME", &profile).creation_flags(CREATE_NO_WINDOW);
            let bundled = output_within(&mut list, Duration::from_secs(20)).and_then(|s| serde_json::from_str::<Value>(&s).ok());
            if bundled.is_none() {
                host.notice(key(t), CODEX_NO_LIST);
            }
            codex::write_config(&home, models, bundled.as_ref(), target, Some(&helper))?;
            super::connectors::stop_codex_daemon(host, &home);
            let mut args: Vec<std::ffi::OsString> = Vec::new();
            if exe.ends_with(PACKAGED_CODEX) {
                args.push("--no-daemon".into());
            }
            // Codex names the terminal after the folder; the command's title stays.
            args.extend(["-c".into(), "tui.terminal_title=[]".into()]);
            args.extend(rest.iter().cloned());
            let mut unset = named(&|n| super::terminal::CODEX_SCRUB.matches(n));
            unset.push("CONSUS_API_KEY".into());
            Ok(super::command::Session {
                title: "Consus - Codex",
                unset,
                set: vec![("CODEX_HOME".into(), profile.display().to_string())],
                program: exe,
                args,
            })
        }
        _ => Err(format!("{} has no session of this kind.", name(t))),
    }
}

// Dual mode (tools/dual_win.rs): the Consus copies of Claude and ChatGPT,
// found, started and closed by their own data folder only. The person's own
// app is never quit, counted or written to here while it runs.

use super::dual_win::{self, WinCopy};

/// Every process running from the app's install folder, as (pid, parent,
/// command line): the copy's and the person's own, told apart by
/// WinCopy::is_ours. By folder, not by name, which would also find Claude
/// Code's claude.exe.
fn app_rows(t: Tool) -> Vec<(u32, u32, String)> {
    let Some(dir) = app_dir(t) else {
        return Vec::new();
    };
    let out = hidden("powershell").args(["-NoProfile", "-NonInteractive", "-Command", &dual_win::rows_script(&dir)]).output();
    out.map(|o| dual_win::parse_rows(&String::from_utf8_lossy(&o.stdout))).unwrap_or_default()
}

fn win_copy(t: Tool) -> Result<WinCopy, String> {
    let person = env_dir("USERPROFILE").ok_or("Could not find your user folder.")?;
    WinCopy::of(&person, t).ok_or_else(|| format!("{} is not a desktop app.", name(t)))
}

/// Whether IT set the app up for this whole computer: then, as on macOS, no
/// copy is started (every copy would read IT's settings).
pub fn copy_locked(t: Tool) -> bool {
    match t {
        Tool::Desktop => claude_desktop_policy(),
        Tool::ChatGpt => env_dir("ProgramData").is_some_and(|d| dual_win::chatgpt_lock_files(&d).iter().any(|p| p.exists())),
        _ => false,
    }
}

/// Why the tile is greyed under copy_locked.
pub fn copy_locked_here(t: Tool) -> String {
    format!("Your IT team's settings for {} on this computer apply to every copy of it, so the launcher does not open a Consus copy.", name(t))
}

/// Whether the person's own app is open: a process in its folder that is
/// not the copy's.
pub fn own_app_running(t: Tool) -> bool {
    let Ok(copy) = win_copy(t) else {
        return false;
    };
    dual_win::own_running(&copy, &app_rows(t))
}

/// Closes the copy's processes, asked first, then ended. Whether all are gone.
fn close_copy(t: Tool, copy: &WinCopy) -> bool {
    for force in [false, true] {
        let pids = dual_win::copy_pids(copy, &app_rows(t));
        if pids.is_empty() {
            return true;
        }
        for p in &pids {
            let mut c = hidden("taskkill");
            c.args(["/PID", &p.to_string(), "/T"]);
            if force {
                c.arg("/F");
            }
            let _ = c.output();
        }
        thread::sleep(Duration::from_secs(2));
    }
    dual_win::copy_pids(copy, &app_rows(t)).is_empty()
}

/// Opens the Consus copy of Claude or ChatGPT beside the person's own.
pub fn launch_copy(app: AppHandle, t: Tool, models: &Value, target: &Target) -> Result<(), String> {
    let copy = win_copy(t)?;
    let installed = match t {
        Tool::Desktop => claude_desktop_exe(),
        _ => chatgpt_exe(),
    };
    let exe = installed.ok_or_else(|| format!("{} is not installed.", name(t)))?;
    if dual_win::main_pid(&copy, &app_rows(t)).is_some() {
        // This launcher's own (tracked by the copy, not by a pid that a
        // hand-off may have changed): left as it is, no placement yet.
        if ours(&app, t).iter().any(|r| r.copy) {
            return Ok(());
        }
        // Left by an earlier launcher run: closed first, as on macOS, since
        // its settings are about to change.
        if !close_copy(t, &copy) {
            return Err(format!("The Consus copy of {} is still running. Close it and try again.", name(t)));
        }
    }
    if copy_locked(t) {
        return Err(copy_locked_here(t));
    }
    let helper_dir = app.path().app_config_dir().map_err(|e| e.to_string())?;
    for dir in [copy.local(), copy.roaming()] {
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    match t {
        Tool::Desktop => {
            let helper = helper_path(&helper_dir, HELPER_NAME);
            config::write_helper(&helper)?;
            config::write_claude_desktop_copy(&copy.home, &helper, models, target)?;
            let mut c = Command::new(&exe);
            scrub(&mut c, |n| super::terminal::CLAUDE_SCRUB.matches(n));
            c.envs(copy.env()).arg(copy.data_arg()).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
            c.spawn().map_err(|e| format!("{}: {e}", exe.display()))?;
        }
        _ => {
            let dir = app_dir(t).ok_or("ChatGPT is not installed.")?;
            keychain::get_key().ok_or("No key in the keychain. Connect first.")?;
            let helper = helper_path(&helper_dir, CODEX_HELPER_NAME);
            config::write_helper(&helper)?;
            let person = env_dir("USERPROFILE").ok_or("Could not find your user folder.")?;
            let work = claude_code::work_dir(&person).join("ChatGPT");
            std::fs::create_dir_all(&work).map_err(|e| format!("{}: {e}", work.display()))?;
            let catalog = chatgpt_catalog(&app, chatgpt_codex().as_deref(), models, target, &copy.home.join(super::CHATGPT_CATALOG));
            if let Err(miss) = catalog {
                let _ = app.emit("tool-notice", json!({ "tool": key(t), "message": chatgpt_no_catalog(miss) }));
            }
            chatgpt::write_copy_config(&copy.home, models, target, catalog.ok().as_deref(), &helper, &work)?;
            // Inside its package, which passes no environment: the .cmd file
            // sets the copy's variables, then starts the app.
            let family = dual_win::family_of(&dir).ok_or_else(|| format!("{} is not a Store package folder.", dir.display()))?;
            let wrapper = copy.home.join("start-consus-chatgpt.cmd");
            std::fs::write(&wrapper, copy.wrapper(&exe)?).map_err(|e| format!("{}: {e}", wrapper.display()))?;
            let script = dual_win::in_package(&family, &wrapper)?;
            let _ = hidden("powershell").args(["-NoProfile", "-NonInteractive", "-Command", &script]).spawn();
        }
    }
    let mut pid = None;
    for _ in 0..40 {
        pid = dual_win::main_pid(&copy, &app_rows(t));
        if pid.is_some() {
            break;
        }
        thread::sleep(Duration::from_millis(500));
    }
    let pid = pid.ok_or_else(|| format!("The Consus copy of {} did not start.", name(t)))?;
    track(&app, Running { tool: t, pid, terminal: None, copy: true }, move || {
        // Electron may hand off to a second process of the same copy. Gone
        // only after three empty reads in a row: one failed PowerShell call
        // must not drop a copy that still runs.
        let (mut last, mut empty) = (pid, 0);
        while empty < 3 {
            match dual_win::main_pid(&copy, &app_rows(t)) {
                Some(p) => (last, empty) = (p, 0),
                None => empty += 1,
            }
            thread::sleep(Duration::from_secs(2));
        }
        last
    });
    Ok(())
}

/// The settings the launcher wrote into the copy's home go; its chats stay.
fn remove_copy_settings(t: Tool, copy: &WinCopy) -> Result<(), String> {
    match t {
        Tool::Desktop => config::remove_claude_desktop(&copy.home),
        _ => {
            let catalog = copy.home.join(super::CHATGPT_CATALOG);
            let work = env_dir("USERPROFILE").map(|h| claude_code::work_dir(&h).join("ChatGPT")).unwrap_or_default();
            let removed = chatgpt::remove_copy_config(&copy.home, &catalog, &work);
            let _ = std::fs::remove_file(&catalog);
            let _ = std::fs::remove_file(copy.home.join("start-consus-chatgpt.cmd"));
            removed.and(codex::delete_mcp_credentials_in(&copy.codex_home()))
        }
    }
}

/// At sign out, whatever the mode: the copy, if open, is closed by its own
/// pids, then its settings go. Nothing when there never was one.
pub fn sign_out_copy(t: Tool) -> Result<(), String> {
    let copy = win_copy(t)?;
    if !copy.home.exists() {
        return Ok(());
    }
    if !close_copy(t, &copy) {
        return Err(format!("The Consus copy of {} is still running. Close it and try again.", name(t)));
    }
    remove_copy_settings(t, &copy)
}

/// A copy no longer wanted (locked mode, or its tool turned off) loses its
/// settings once it is closed; while it runs, the next start tries again.
pub fn retire_copy(t: Tool) {
    let Ok(copy) = win_copy(t) else {
        return;
    };
    if copy.home.exists() && dual_win::copy_pids(&copy, &app_rows(t)).is_empty() {
        let _ = remove_copy_settings(t, &copy);
    }
}

/// On launcher exit: apps are asked to close, then ended; a console tool
/// and everything it started is ended. Only processes this launcher started.
pub fn terminate(mine: &[Running]) {
    for r in mine {
        // A Consus copy by its own processes: its first pid may have handed
        // off to another.
        if r.copy {
            if let Ok(c) = win_copy(r.tool) {
                close_copy(r.tool, &c);
            }
            continue;
        }
        if !alive(r.pid) {
            continue;
        }
        let gui = matches!(r.tool, Tool::Desktop | Tool::ChatGpt);
        if gui {
            let _ = hidden("taskkill").args(["/PID", &r.pid.to_string(), "/T"]).output();
            for _ in 0..15 {
                if !alive(r.pid) {
                    break;
                }
                thread::sleep(Duration::from_millis(200));
            }
        }
        if alive(r.pid) {
            let _ = hidden("taskkill").args(["/PID", &r.pid.to_string(), "/T", "/F"]).output();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::SystemTime;

    /// A file at `p`, written at `at`.
    fn file(p: &Path, at: SystemTime) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::File::create(p).unwrap().set_modified(at).unwrap();
    }

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("consus-launcher-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn the_engine_in_the_package_wins_over_an_old_copy() {
        let d = scratch("engine-package");
        let packaged = d.join("package").join(PACKAGED_CODEX);
        let bin = d.join("bin");
        file(&packaged, SystemTime::now());
        file(&bin.join("old").join("codex.exe"), SystemTime::now());
        assert_eq!(pick_codex(Some(packaged.clone()), Some(&bin), |_| true), Some(packaged));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn an_engine_that_will_not_start_falls_back_to_the_newest_copy() {
        let d = scratch("engine-copy");
        let packaged = d.join("package").join(PACKAGED_CODEX);
        let bin = d.join("bin");
        let now = SystemTime::now();
        file(&packaged, now);
        file(&bin.join("older").join("codex.exe"), now - Duration::from_secs(3600));
        file(&bin.join("newer").join("codex.exe"), now);
        let newer = bin.join("newer").join("codex.exe");
        assert_eq!(pick_codex(Some(packaged.clone()), Some(&bin), |_| false), Some(newer.clone()), "ChatGPT before 26.1123");
        let missing = d.join("gone").join(PACKAGED_CODEX);
        assert_eq!(pick_codex(Some(missing), Some(&bin), |_| true), Some(newer), "a package without the engine");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn no_engine_when_there_is_neither() {
        let d = scratch("engine-none");
        let packaged = d.join("package").join(PACKAGED_CODEX);
        assert_eq!(pick_codex(Some(packaged), Some(&d.join("bin")), |_| true), None);
        assert_eq!(pick_codex(None, None, |_| true), None, "ChatGPT not installed, no LOCALAPPDATA");
        fs::create_dir_all(d.join("bin").join("empty")).unwrap();
        assert_eq!(pick_codex(None, Some(&d.join("bin")), |_| true), None, "a version folder with no codex.exe");
        let _ = fs::remove_dir_all(&d);
    }
}
