// Detect, launch, and place tools. macOS only for now; other targets compile
// and report nothing installed.

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{LazyLock, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant, SystemTime};
use tauri::{AppHandle, Emitter, Manager};

use crate::models::Target;

#[cfg(any(target_os = "macos", windows))]
pub(crate) mod command;
mod connectors;
mod dual;
mod dual_win;
mod terminal;
pub(crate) mod vscode;
#[cfg(windows)]
mod win;
use connectors::{codex_logout, launch_claude_connectors, remove_claude_connectors, sign_out_connectors};
use terminal::{terminal_script, CLAUDE_SCRUB, CODEX_SCRUB};
use crate::{chatgpt, claude_code, cline, codex, config, factory, keychain, opencode, pi, settings};

/// Claude Desktop runs the launcher binary under this name to fetch the key.
pub const HELPER_NAME: &str = "claude-key-helper";
/// Claude Code's apiKeyHelper runs it under this name and wants the bare key.
pub const CODE_HELPER_NAME: &str = "claude-code-key-helper";
/// Pi's models.json runs it under this name, also for the bare key.
pub const PI_HELPER_NAME: &str = "pi-key-helper";
/// Codex's Terminal script runs it under this name, also for the bare key.
pub const CODEX_HELPER_NAME: &str = "codex-key-helper";
/// Factory's apiKeyHelper runs it under this name, also for the bare key.
pub const FACTORY_HELPER_NAME: &str = "factory-key-helper";
/// OpenCode's Terminal script runs it under this name, for the bare key.
pub const OPENCODE_HELPER_NAME: &str = "opencode-key-helper";
/// Cline's Terminal script runs it under this name, for the bare key.
pub const CLINE_HELPER_NAME: &str = "cline-key-helper";
const TERMINAL_APP: &str = "/System/Applications/Utilities/Terminal.app";

/// What setting a terminal tool up needs from where it runs: the launcher's
/// window, or the `consus` command in the person's own terminal
/// (command.rs), which has no window. One code path for both.
pub(crate) trait Host {
    fn home(&self) -> Option<PathBuf>;
    /// The launcher's own folder: the key helpers, the cached settings.
    fn config_dir(&self) -> Option<PathBuf>;
    /// A notice for the tool's tile, or a line in the terminal.
    fn notice(&self, tool: &str, message: &str);
}

impl Host for AppHandle {
    fn home(&self) -> Option<PathBuf> {
        self.path().home_dir().ok()
    }
    fn config_dir(&self) -> Option<PathBuf> {
        self.path().app_config_dir().ok()
    }
    fn notice(&self, tool: &str, message: &str) {
        let _ = self.emit("tool-notice", json!({ "tool": tool, "message": message }));
    }
}

/// Where a key helper lives: a link to this binary, named for its caller.
/// On Windows it needs the .exe to be runnable.
fn helper_path(dir: &Path, helper: &str) -> PathBuf {
    if cfg!(windows) {
        dir.join(format!("{helper}.exe"))
    } else {
        dir.join(helper)
    }
}

/// Every key helper, by the name its tool runs it under.
pub const HELPERS: [&str; 7] = [HELPER_NAME, CODE_HELPER_NAME, CODEX_HELPER_NAME, PI_HELPER_NAME, FACTORY_HELPER_NAME, OPENCODE_HELPER_NAME, CLINE_HELPER_NAME];

/// Puts all the key helpers in `dir`, whatever the lock state and whichever
/// tools the org allows. A machine-wide lock (MDM) names one of these paths,
/// and under a lock the launcher writes no tool settings, so without this
/// the helper the lock points at would never exist. They are links to this
/// binary, so all six cost nothing.
pub fn write_helpers_in(dir: &Path) -> Result<(), String> {
    let failed: Vec<String> = HELPERS
        .into_iter()
        .filter_map(|h| config::write_helper(&helper_path(dir, h)).err().map(|e| format!("{h}: {e}")))
        .collect();
    if failed.is_empty() {
        Ok(())
    } else {
        Err(failed.join("; "))
    }
}

/// The key helpers in the launcher's folder, at sign-in and at each start
/// while signed in. Best effort: a failure is logged, never in the way of
/// signing in. A copy of the launcher run from where it will not stay (the
/// disk image, or a copy macOS runs from a temporary place) writes none, so
/// the helpers keep pointing at the installed launcher.
pub fn write_helpers(app: &AppHandle) {
    if std::env::current_exe().is_ok_and(|e| transient(&e)) {
        return;
    }
    let written = app.path().app_config_dir().map_err(|e| e.to_string()).and_then(|d| write_helpers_in(&d));
    if let Err(e) = written {
        eprintln!("key helpers: {e}");
    }
}

/// Whether this binary runs from a mounted disk image or from macOS's App
/// Translocation copy, both gone once the launcher quits.
fn transient(exe: &Path) -> bool {
    cfg!(target_os = "macos") && (exe.starts_with("/Volumes") || exe.to_string_lossy().contains("/AppTranslocation/"))
}
/// Pi's mark from pi.dev on its site's background color.
const PI_ICON: &str = include_str!("../assets/pi.svg");
/// Factory's mark from factory.ai's favicon, on a rounded tile like Pi's.
const FACTORY_ICON: &str = include_str!("../assets/factory.svg");
/// OpenCode's mark from its source (packages/identity/mark.svg), rounded.
pub(crate) const OPENCODE_ICON: &str = include_str!("../assets/opencode.svg");
/// Cline's app icon from its source (assets/branding/cline-app-icon.svg).
pub(crate) const CLINE_ICON: &str = include_str!("../assets/cline.svg");

fn svg_icon(svg: &str) -> String {
    format!("data:image/svg+xml;base64,{}", base64::engine::general_purpose::STANDARD.encode(svg))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Desktop,
    ChatGpt,
    Code,
    Codex,
    Pi,
    OpenCode,
    Cline,
    Factory,
    VsCode,
}

const TOOLS: [Tool; 9] = [Tool::Desktop, Tool::ChatGpt, Tool::Code, Tool::Codex, Tool::Pi, Tool::OpenCode, Tool::Cline, Tool::Factory, Tool::VsCode];

fn key(t: Tool) -> &'static str {
    match t {
        Tool::Desktop => "desktop",
        Tool::ChatGpt => "chatgpt",
        Tool::Code => "code",
        Tool::Codex => "codex",
        Tool::Pi => "pi",
        Tool::OpenCode => "opencode",
        Tool::Cline => "cline",
        Tool::Factory => "factory",
        Tool::VsCode => "vscode",
    }
}

fn name(t: Tool) -> &'static str {
    match t {
        Tool::Desktop => "Claude",
        Tool::ChatGpt => "ChatGPT",
        Tool::Code => "Claude Code",
        Tool::Codex => "Codex",
        Tool::Pi => "Pi",
        Tool::OpenCode => "OpenCode",
        Tool::Cline => "Cline",
        Tool::Factory => "Factory",
        Tool::VsCode => "VS Code",
    }
}

fn tool_from_key(k: &str) -> Option<Tool> {
    TOOLS.into_iter().find(|t| key(*t) == k)
}

/// Whether this platform has the tool at all: Factory is macOS only until
/// its Windows release (docs/factory.md).
fn offered(t: Tool) -> bool {
    !(cfg!(windows) && t == Tool::Factory)
}

/// A GUI app in a bundle that the launcher may quit and place by name. A
/// tool without one runs in Terminal, or is VS Code (tools/vscode.rs),
/// which is never found or quit by name: the user's own VS Code is the
/// same app.
#[derive(Clone, Copy)]
struct AppSpec {
    app_name: &'static str,
    exec: &'static str,
    bundle: &'static str,
    process: &'static str,
}

fn app_spec(t: Tool) -> Option<AppSpec> {
    match t {
        Tool::Desktop => Some(AppSpec {
            app_name: "Claude.app",
            exec: "Claude",
            bundle: "com.anthropic.claudefordesktop",
            process: "Claude",
        }),
        Tool::ChatGpt => Some(AppSpec {
            app_name: "ChatGPT.app",
            exec: "ChatGPT",
            bundle: "com.openai.codex",
            process: "ChatGPT",
        }),
        Tool::Code | Tool::Codex | Tool::Pi | Tool::OpenCode | Tool::Cline | Tool::Factory | Tool::VsCode => None,
    }
}

/// Something this launcher started. GUI apps are tracked by pid; terminal
/// tools by the Terminal window and tty they run in, so no other session of
/// the same program on the machine is ever touched.
#[derive(Clone)]
pub struct Running {
    pub tool: Tool,
    pub pid: u32,
    pub terminal: Option<(i64, String)>,
    /// A Consus copy of Claude or ChatGPT (dual mode, tools/dual.rs), which
    /// is closed by its pid alone: its bundle id is the person's own app's.
    pub copy: bool,
}

pub struct Children(pub Mutex<Vec<Running>>);

#[derive(Deserialize)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// The app bundle, system-wide or per-user, whichever exists.
fn app_path(app: &dyn Host, s: &AppSpec) -> Option<PathBuf> {
    bundle_path(app, s.app_name)
}

/// A bundle by its name, in /Applications or ~/Applications.
fn bundle_path(app: &dyn Host, app_name: &str) -> Option<PathBuf> {
    let system = Path::new("/Applications").join(app_name);
    if system.exists() {
        return Some(system);
    }
    let user = app.home()?.join("Applications").join(app_name);
    user.exists().then_some(user)
}

/// Per program: the last answer and when the login shell gave it.
type Cache<T> = LazyLock<Mutex<HashMap<&'static str, T>>>;
static CLIS: Cache<(Option<PathBuf>, Instant)> = LazyLock::new(|| Mutex::new(HashMap::new()));

/// How long "not installed" from the login shell stands before asking again.
const SHELL_RECHECK: Duration = Duration::from_secs(60);

/// A command-line tool as the user's terminal would find it. A GUI app's
/// PATH is minimal, so look in the usual places, then ask the login shell.
/// Answers are remembered, a miss for a minute, so focus-driven refreshes
/// cost a few stats, not a shell (about a second with nvm in the rc file).
fn cli(app: &dyn Host, program: &'static str) -> Option<PathBuf> {
    let cached = CLIS.lock().unwrap().get(program).cloned();
    if let Some((Some(p), _)) = &cached {
        if p.exists() {
            return Some(p.clone());
        }
    }
    let home = app.home()?;
    let mut fixed = vec![home.join(".local/bin"), "/opt/homebrew/bin".into(), "/usr/local/bin".into()];
    fixed.extend(own_bin_dir(program).map(|d| home.join(d)));
    let found = fixed.into_iter().map(|d| d.join(program)).find(|p| p.exists());
    if found.is_none() && matches!(cached, Some((None, at)) if at.elapsed() < SHELL_RECHECK) {
        return None;
    }
    let found = found.or_else(|| shell_lookup(program));
    CLIS.lock().unwrap().insert(program, (found.clone(), Instant::now()));
    found
}

/// A folder under home where a tool's own install script puts it, when
/// that is not ~/.local/bin: OpenCode's (opencode.ai/install, V1 and V2:
/// INSTALL_DIR=$HOME/.opencode/bin), which a `--no-modify-path` install
/// leaves off the login shell's PATH.
pub(crate) fn own_bin_dir(program: &str) -> Option<&'static str> {
    (program == "opencode").then_some(".opencode/bin")
}

/// A command's stdout if it succeeds within `limit`. No stdin, so nothing
/// can wait on input; stdout is read as it comes, so a large output cannot
/// fill the pipe and stall the command. The read is bounded too: something
/// the command left running in the background can hold the pipe open.
fn output_within(cmd: &mut Command, limit: Duration) -> Option<String> {
    let mut child = cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let mut pipe = child.stdout.take()?;
    let (tx, rx) = std::sync::mpsc::channel();
    thread::spawn(move || {
        let mut out = String::new();
        let _ = tx.send(pipe.read_to_string(&mut out).ok().map(|_| out));
    });
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().ok()? {
            break status;
        }
        if start.elapsed() > limit {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        thread::sleep(Duration::from_millis(50));
    };
    let out = rx.recv_timeout(limit.saturating_sub(start.elapsed())).ok()??;
    status.success().then_some(out)
}

/// Why ChatGPT's model catalog could not be built. It is shown on the tile:
/// a customer's launcher has no console, so a screenshot of the tile is
/// what says which step failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CatalogMiss {
    /// No Codex engine was found in or beside the ChatGPT app.
    NoEngine,
    /// The engine did not run, or did not list its models.
    NoListing,
    /// None of the engine's models is one the key can use.
    NoMatch,
    /// The launcher's own folder could not be written (the engine's empty
    /// home, or the catalog itself).
    NotSaved,
}

/// The ChatGPT app's model catalog, built like Codex CLI's from the Codex
/// engine that comes with the app, at `path`: in the launcher's own folder,
/// or the Consus copy's home. Without it the app lists OpenAI's own models,
/// which the gateway refuses.
fn chatgpt_catalog(app: &AppHandle, engine: Option<&Path>, models: &Value, target: &Target, path: &Path) -> Result<PathBuf, CatalogMiss> {
    let engine = engine.ok_or(CatalogMiss::NoEngine)?;
    let dir = app.path().app_config_dir().map_err(|_| CatalogMiss::NotSaved)?;
    // An empty home of its own, so the listing never reads the user's ~/.codex.
    let probe = dir.join("codex-probe");
    fs::create_dir_all(&probe).map_err(|_| CatalogMiss::NotSaved)?;
    let mut cmd = Command::new(engine);
    cmd.args(["debug", "models", "--bundled"]).env("CODEX_HOME", &probe);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let bundled: Value = output_within(&mut cmd, Duration::from_secs(20))
        .and_then(|s| serde_json::from_str(&s).ok())
        .ok_or(CatalogMiss::NoListing)?;
    let list = codex::catalog(&bundled, models, target);
    if list.is_empty() {
        return Err(CatalogMiss::NoMatch);
    }
    let text = serde_json::to_string_pretty(&json!({ "models": list })).map_err(|_| CatalogMiss::NotSaved)?;
    fs::write(path, text + "\n").map_err(|_| CatalogMiss::NotSaved)?;
    Ok(path.to_path_buf())
}

const CHATGPT_CATALOG: &str = "chatgpt-models.json";

/// Without a new catalog the app keeps the last one, or with none lists
/// OpenAI's own models, which the gateway refuses, so the user has to hear.
/// It does not say to keep the model the app opened on: with no catalog,
/// ChatGPT 26.1123 ignores the launcher's start model and opens on one of
/// OpenAI's (checked on Windows, 2026-12-02).
fn chatgpt_no_catalog(miss: CatalogMiss) -> String {
    let why = match miss {
        CatalogMiss::NoEngine => "its Codex engine was not found",
        CatalogMiss::NoListing => "its Codex engine did not list its models",
        CatalogMiss::NoMatch => "none of its models is one your key can use",
        CatalogMiss::NotSaved => "the launcher could not write to its folder",
    };
    format!("ChatGPT could not update its list of Consus models at this time ({why}), so models in its picker may not work. If none do, tell your IT team.")
}

/// Shown when Codex could not list its models for its catalog.
const CODEX_NO_LIST: &str = "Codex could not list its models, so /model will not show the Consus ones this time.";

/// Asks the user's login shell where a program is, for at most three
/// seconds, so an rc file that hangs cannot hang the app.
fn shell_lookup(program: &str) -> Option<PathBuf> {
    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".into());
    let out = output_within(
        Command::new(shell).args(["-ilc", &format!("command -v {program}")]),
        Duration::from_secs(3),
    )?;
    let p = PathBuf::from(out.lines().last()?.trim());
    (p.is_absolute() && p.exists()).then_some(p)
}

/// The Codex engine inside a ChatGPT app bundle, wherever this version keeps
/// it: codex-cli/bin since ChatGPT 26.930, Resources itself before that.
fn bundled_codex(bundle_dir: &Path) -> Option<PathBuf> {
    ["Contents/Resources/codex-cli/bin/codex", "Contents/Resources/codex"]
        .iter()
        .map(|p| bundle_dir.join(p))
        .find(|p| p.is_file())
}

/// The Codex CLI: the user's own, else the one inside the ChatGPT app.
fn codex_cli(app: &dyn Host) -> Option<PathBuf> {
    cli(app, "codex").or_else(|| bundled_codex(&app_path(app, &app_spec(Tool::ChatGpt)?)?))
}

/// The program a terminal tool runs, found the way the user's terminal
/// would find it.
fn terminal_cli(app: &AppHandle, t: Tool) -> Option<PathBuf> {
    match t {
        Tool::Codex => codex_cli(app),
        _ => cli(app, terminal_process(t)?),
    }
}

type Signature = (SystemTime, u64);

/// Per tool: the image the icon came from, that file's signature, and the
/// data URL, so repeat calls cost one stat instead of process spawns.
static ICONS: Cache<(PathBuf, Signature, String)> = LazyLock::new(|| Mutex::new(HashMap::new()));

fn signature(p: &Path) -> Option<Signature> {
    let m = fs::metadata(p).ok()?;
    Some((m.modified().ok()?, m.len()))
}

fn plist_string(plist: &Path, key: &str) -> Option<String> {
    let out = Command::new("defaults").arg("read").arg(plist).arg(key).output().ok()?;
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (out.status.success() && !s.is_empty()).then_some(s)
}

fn icns_path(bundle_dir: &Path) -> Option<PathBuf> {
    let plist = bundle_dir.join("Contents/Info.plist");
    ["CFBundleIconFile", "CFBundleIconName"].iter().find_map(|k| {
        let mut name = plist_string(&plist, k)?;
        if !name.ends_with(".icns") {
            name.push_str(".icns");
        }
        let p = bundle_dir.join("Contents/Resources").join(name);
        p.exists().then_some(p)
    })
}

/// The app's own icon as a PNG data URL, from the bundle's .icns.
fn app_icon(app: &AppHandle, t: Tool, bundle_dir: &Path) -> Option<String> {
    cached_icon(t, bundle_dir).or_else(|| image_icon(app, t, &icns_path(bundle_dir)?))
}

/// The remembered icon, if it came from under `within` and that file has
/// not changed since.
fn cached_icon(t: Tool, within: &Path) -> Option<String> {
    let icons = ICONS.lock().unwrap();
    let (src, sig, url) = icons.get(key(t))?;
    (src.starts_with(within) && signature(src).as_ref() == Some(sig)).then(|| url.clone())
}

/// An image file (.icns or .png) as a 128-point PNG data URL, converted
/// once. The cache file is named by the source's mtime and size, so an app
/// update with a new icon is picked up even when the updater preserves old
/// file dates. None on other platforms or if anything is missing.
fn image_icon(app: &AppHandle, t: Tool, src: &Path) -> Option<String> {
    let k = key(t);
    let sig = signature(src)?;
    let secs = sig.0.duration_since(SystemTime::UNIX_EPOCH).ok()?.as_secs();
    let dir = app.path().app_cache_dir().ok()?.join("icons");
    let png = dir.join(format!("{k}-{secs}-{}.png", sig.1));
    if !png.exists() {
        fs::create_dir_all(&dir).ok()?;
        // Convert to a temp name and rename, so an interrupted run never
        // leaves a half-written file that would be served forever.
        let tmp = dir.join(format!("{k}-{secs}-{}.tmp.png", sig.1));
        let ok = Command::new("sips")
            .args(["-s", "format", "png", "-Z", "128"])
            .arg(src)
            .arg("--out")
            .arg(&tmp)
            .output()
            .ok()?
            .status
            .success();
        if !ok || fs::rename(&tmp, &png).is_err() {
            let _ = fs::remove_file(&tmp);
            return None;
        }
    }
    let bytes = fs::read(&png).ok()?;
    let url = format!(
        "data:image/png;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    );
    ICONS.lock().unwrap().insert(k, (src.to_path_buf(), sig, url.clone()));
    Some(url)
}

/// Where device management puts Claude Code's machine-wide settings.
fn claude_code_policy_files() -> Vec<PathBuf> {
    if cfg!(windows) {
        vec![
            PathBuf::from("C:\\Program Files\\ClaudeCode\\managed-settings.json"),
            PathBuf::from("C:\\ProgramData\\ClaudeCode\\managed-settings.json"),
        ]
    } else {
        vec![PathBuf::from("/Library/Application Support/ClaudeCode/managed-settings.json")]
    }
}

/// Whether a machine-wide Claude Code settings file decides how it connects
/// (a key helper, a base URL, or a key). One that cannot be read counts too:
/// Claude Code itself stops on it, and it is not the launcher's to override.
fn claude_code_policy() -> bool {
    claude_code_policy_files()
        .iter()
        .filter(|p| p.exists())
        .any(|p| claude_code::read_object(p).map_or(true, |doc| sets_connection(&doc)))
}

/// Whether Claude Code settings decide where requests go or which key they carry.
fn sets_connection(doc: &serde_json::Map<String, Value>) -> bool {
    const CONNECT: [&str; 3] = ["ANTHROPIC_BASE_URL", "ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN"];
    doc.contains_key("apiKeyHelper")
        || doc.get("env").and_then(Value::as_object).is_some_and(|e| CONNECT.iter().any(|k| e.contains_key(*k)))
}

/// Whether Claude Desktop's gateway settings come from a machine-wide policy
/// (a configuration profile), which the app obeys over any local config.
#[cfg(target_os = "macos")]
fn claude_desktop_policy() -> bool {
    managed_pref("com.anthropic.claudefordesktop", "inferenceProvider")
}

/// Whether a configuration profile sets `key` in a preferences domain, for
/// the machine or for this user.
#[cfg(target_os = "macos")]
fn managed_pref(domain: &str, key: &str) -> bool {
    let file = format!("{domain}.plist");
    let base = Path::new("/Library/Managed Preferences");
    let mut plists = vec![base.join(&file)];
    if let Ok(user) = std::env::var("USER") {
        plists.push(base.join(user).join(&file));
    }
    plists.iter().filter(|p| p.exists()).any(|p| {
        Command::new("plutil")
            .args(["-extract", key, "raw", "-o", "-"])
            .arg(p)
            .output()
            .is_ok_and(|o| o.status.success())
    })
}

/// The policy every VS Code lock from the portal sets, whichever web-access
/// variant it was rendered with.
const VSCODE_LOCK_KEY: &str = "ChatAgentNetworkFilter";

/// Whether the organization's VS Code lock (managed policies) is on this
/// machine. It changes only the tile's label: the launcher still writes its
/// own instance's files, which policies cannot carry (docs/vscode.md).
#[cfg(target_os = "macos")]
fn vscode_policy() -> bool {
    managed_pref(crate::policy::policy().vscode_lock().0, VSCODE_LOCK_KEY)
}

#[cfg(windows)]
fn vscode_policy() -> bool {
    win::has_policy(crate::policy::policy().vscode_lock().1, VSCODE_LOCK_KEY)
}

#[cfg(not(any(target_os = "macos", windows)))]
fn vscode_policy() -> bool {
    false
}

#[cfg(windows)]
fn claude_desktop_policy() -> bool {
    win::claude_desktop_policy()
}

#[cfg(not(any(target_os = "macos", windows)))]
fn claude_desktop_policy() -> bool {
    false
}

/// Whether Factory's machine-wide settings file exists. droid reads one org
/// source, the first that exists, and this is first, so then the launcher's
/// org-level file would be ignored anyway.
fn factory_policy() -> bool {
    Path::new(crate::policy::policy().factory_lock_path()).exists()
}

/// Whether OpenCode's machine-wide managed config exists, which users (and
/// so the launcher) cannot override.
fn opencode_policy() -> bool {
    Path::new(crate::policy::policy().opencode_lock_path()).exists()
}

/// Whether the organization already sets this tool up through a machine-wide
/// policy. Then the launcher writes nothing for it and just opens it: the
/// admin's policy is the authority, and the tile says so.
fn org_policy(t: Tool) -> bool {
    match t {
        Tool::Code => claude_code_policy(),
        Tool::Desktop => claude_desktop_policy(),
        Tool::Factory => factory_policy(),
        Tool::OpenCode => opencode_policy(),
        Tool::VsCode => vscode_policy(),
        Tool::ChatGpt | Tool::Codex | Tool::Pi | Tool::Cline => false,
    }
}

#[derive(Serialize)]
pub struct ToolStatus {
    /// Whether the org's settings show this tool at all.
    pub allowed: bool,
    /// Set up by a machine-wide policy, which the launcher leaves alone.
    pub managed: bool,
    pub installed: bool,
    pub icon: Option<String>,
    /// Why the key cannot use this tool, when it has no model for it: the
    /// tile is greyed out with this, instead of opening to it. Not turned
    /// off: its settings stay.
    pub no_models: Option<String>,
}

/// Why the key cannot use `t`, from the model list the UI holds; the same
/// check, and message, as the tool's writer. Without a list, none: the
/// writer's error stands if someone opens the tool.
fn no_models(t: Tool, models: &Value, target: &Target) -> Option<String> {
    if !models.is_array() {
        return None;
    }
    match t {
        Tool::Desktop => config::no_models(models, target),
        Tool::Code => claude_code::no_models(models, target),
        Tool::ChatGpt | Tool::Codex => chatgpt::no_models(models, target),
        Tool::Pi => pi::no_models(models, target),
        Tool::OpenCode => opencode::no_models(models, target),
        Tool::Cline => cline::no_models(models, target),
        Tool::Factory => factory::no_models(models, target),
        Tool::VsCode => crate::vscode::no_models(models, target),
    }
}

#[tauri::command]
pub async fn detect_tools(app: AppHandle, models: Option<Value>) -> HashMap<String, ToolStatus> {
    // Invalid settings hide every tool; the UI shows why.
    let settings = settings::current().ok();
    let models = models.unwrap_or_default();
    TOOLS
        .into_iter()
        .map(|t| {
            let allowed = offered(t) && settings.as_ref().is_some_and(|s| s.allows(key(t)));
            let mut status = if !allowed {
                ToolStatus { allowed, managed: false, installed: false, icon: None, no_models: None }
            } else if t == Tool::VsCode {
                // Too old a VS Code greys the tile with the reason, as a
                // missing model does.
                let (installed, icon, too_old) = vscode::status(&app);
                ToolStatus { allowed, managed: installed && org_policy(t), installed, icon, no_models: too_old }
            } else if !cfg!(target_os = "macos") {
                let (installed, icon) = other_status(t);
                // Windows dual mode: greyed with the reason, as on macOS.
                if let Some(why) = installed.then(|| win_copy_lock(settings.as_ref(), t)).flatten() {
                    ToolStatus { allowed, managed: true, installed, icon, no_models: Some(why) }
                } else {
                    ToolStatus { allowed, managed: installed && org_policy(t), installed, icon, no_models: None }
                }
            } else if let Some(s) = app_spec(t) {
                let dir = app_path(&app, &s);
                let icon = dir.as_deref().and_then(|d| app_icon(&app, t, d));
                let installed = dir.is_some();
                if settings.as_ref().is_some_and(dual) {
                    // IT's settings for the app reach every copy of it: the
                    // tile is greyed with the reason, and opens nothing.
                    let locked = installed && dual::machine_lock(t);
                    ToolStatus { allowed, managed: locked, installed, icon, no_models: locked.then(|| dual::locked_here(t)) }
                } else {
                    ToolStatus { allowed, managed: installed && org_policy(t), installed, icon, no_models: None }
                }
            } else {
                let installed = terminal_cli(&app, t).is_some();
                // Pi, OpenCode, Cline and Factory have logos of their own and the ChatGPT app
                // carries Codex's; Claude Code, or Codex without that app,
                // opens in Terminal, so it wears Terminal's icon.
                let codex_png = app_spec(Tool::ChatGpt)
                    .and_then(|s| app_path(&app, &s))
                    .map(|d| d.join("Contents/Resources/icon-codex-dark-color.png"))
                    .filter(|p| p.exists());
                let icon = match (t, codex_png) {
                    (Tool::Pi, _) => Some(svg_icon(PI_ICON)),
                    (Tool::Factory, _) => Some(svg_icon(FACTORY_ICON)),
                    (Tool::OpenCode, _) => Some(svg_icon(OPENCODE_ICON)),
                    (Tool::Cline, _) => Some(svg_icon(CLINE_ICON)),
                    (Tool::Codex, Some(png)) => cached_icon(t, &png).or_else(|| image_icon(&app, t, &png)),
                    _ => app_icon(&app, t, Path::new(TERMINAL_APP)),
                };
                ToolStatus { allowed, managed: installed && org_policy(t), installed, icon, no_models: None }
            };
            // Only an installed tool the launcher sets up uses the key's
            // models; one the org's own policy sets up does not, except VS
            // Code, whose models the launcher writes under the lock too.
            let sets_up = !status.managed || t == Tool::VsCode;
            if let Some(s) = settings.as_ref().filter(|_| status.installed && sets_up && status.no_models.is_none()) {
                status.no_models = no_models(t, &models, &s.target);
            }
            (key(t).to_string(), status)
        })
        .collect()
}

fn osascript(script: &str) -> Result<String, String> {
    let out = Command::new("osascript")
        .arg("-e")
        .arg(script)
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

/// This account's uid. Another account logged in on the same Mac (fast user
/// switching) runs its own copy of an app, which is not ours to place or quit.
static UID: LazyLock<Option<String>> = LazyLock::new(|| {
    let o = Command::new("id").arg("-u").output().ok()?;
    let uid = String::from_utf8_lossy(&o.stdout).trim().to_string();
    (o.status.success() && !uid.is_empty()).then_some(uid)
});

fn running_pids(process: &str) -> Vec<u32> {
    // Options before the name: pgrep stops reading options at the first
    // pattern. -u is the effective user, the one ps shows.
    let mut pgrep = Command::new("pgrep");
    if let Some(uid) = UID.as_deref() {
        pgrep.args(["-u", uid]);
    }
    pgrep
        .args(["-x", process])
        .output()
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .filter_map(|l| l.trim().parse().ok())
                .collect()
        })
        .unwrap_or_default()
}

fn alive(pid: u32) -> bool {
    Command::new("kill")
        .args(["-0", &pid.to_string()])
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// Whether anything still runs on a terminal tty ("ttys005").
fn tty_busy(tty: &str) -> bool {
    Command::new("ps")
        .args(["-t", tty, "-o", "pid="])
        .output()
        .map(|o| !String::from_utf8_lossy(&o.stdout).trim().is_empty())
        .unwrap_or(false)
}

/// The pids of `program` on a tty. From ps, not pgrep: macOS pgrep -t
/// matches nothing for ttys0NN names. ps may print a full path.
fn tty_pids(tty: &str, program: &str) -> Vec<String> {
    let Ok(o) = Command::new("ps").args(["-t", tty, "-o", "pid=,comm="]).output() else {
        return Vec::new();
    };
    String::from_utf8_lossy(&o.stdout)
        .lines()
        .filter_map(|l| l.trim().split_once(' '))
        .filter(|(_, comm)| Path::new(comm.trim()).file_name().is_some_and(|n| n == program))
        .map(|(pid, _)| pid.to_string())
        .collect()
}

fn ask_to_quit(bundle: &str) {
    let _ = osascript(&format!("tell application id \"{bundle}\" to quit"));
}

fn quit_and_wait(t: Tool, s: &AppSpec) -> Result<(), String> {
    ask_to_quit(s.bundle);
    for _ in 0..40 {
        if running_pids(s.process).is_empty() {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(200));
    }
    Err(format!("{} is still running. Close it and try again.", name(t)))
}

fn place_window(t: Tool, s: &AppSpec, rect: &Rect) -> Result<(), String> {
    let (x, y, w, h) = (rect.x.round(), rect.y.round(), rect.w.round(), rect.h.round());
    let probe = format!(
        "tell application \"System Events\" to (exists window 1 of process \"{}\")",
        s.process
    );
    let mut seen = false;
    for _ in 0..60 {
        match osascript(&probe) {
            Ok(v) if v == "true" => {
                seen = true;
                break;
            }
            Err(e) if e.contains("assistive access") => return Err(e),
            _ => thread::sleep(Duration::from_millis(250)),
        }
    }
    if !seen {
        return Err(format!("{} did not open a window in time.", name(t)));
    }
    osascript(&format!(
        "tell application \"System Events\" to tell process \"{}\"\n\
           set position of window 1 to {{{x}, {y}}}\n\
           set size of window 1 to {{{w}, {h}}}\n\
         end tell",
        s.process
    ))?;
    let _ = osascript(&format!("tell application id \"{}\" to activate", s.bundle));
    Ok(())
}

/// Terminal is scriptable directly, so placing its window needs no
/// Accessibility grant.
fn place_terminal(window: i64, rect: &Rect) -> Result<(), String> {
    let (x1, y1) = (rect.x.round(), rect.y.round());
    let (x2, y2) = ((rect.x + rect.w).round(), (rect.y + rect.h).round());
    osascript(&format!(
        "tell application \"Terminal\"\n\
           set bounds of window id {window} to {{{x1}, {y1}, {x2}, {y2}}}\n\
           activate\n\
         end tell"
    ))
    .map(|_| ())
}

/// Closes the launcher's Terminal window, but only while it still has just
/// the one tab: a tab the user added is theirs.
fn close_terminal_window(window: i64) {
    let _ = osascript(&format!(
        "tell application \"Terminal\"\n\
           if (count of tabs of window id {window}) is 1 then close window id {window}\n\
         end tell"
    ));
}

fn notice(app: &AppHandle, t: Tool, err: &str) {
    let message = if err.contains("assistive access") {
        format!(
            "{} opened but could not be placed in the launcher. Allow Consus Launcher under System Settings, Privacy and Security, Accessibility.",
            name(t)
        )
    } else {
        format!("{} opened but could not be placed: {err}", name(t))
    };
    let _ = app.emit("tool-notice", json!({ "tool": key(t), "message": message }));
}

fn ours(app: &AppHandle, t: Tool) -> Vec<Running> {
    let children = app.state::<Children>();
    let guard = children.0.lock().unwrap();
    guard.iter().filter(|r| r.tool == t).cloned().collect()
}

/// The names of the tools this launcher started that are still open, once
/// each, in the launcher's order: what quitting the launcher would close.
pub fn open_tools(app: &AppHandle) -> Vec<&'static str> {
    let children = app.state::<Children>();
    let guard = children.0.lock().unwrap();
    TOOLS.iter().filter(|t| guard.iter().any(|r| r.tool == **t)).map(|t| name(*t)).collect()
}

/// Records a started tool and watches it: once `wait` returns, the entry is
/// dropped and the UI hears. `wait` returns the pid the entry ended with
/// (see follow_handoff).
///
/// The launcher's own window is never pinned below other windows (it once
/// was, while a tool ran, and then Dock, Cmd-Tab and the taskbar could not
/// raise it). A tool is brought to the front once when it opens; clicking
/// its tile again brings it forward again.
fn track(app: &AppHandle, entry: Running, wait: impl FnOnce() -> u32 + Send + 'static) {
    app.state::<Children>().0.lock().unwrap().push(entry.clone());
    let handle = app.clone();
    thread::spawn(move || {
        let last = wait();
        let same_tool = {
            let children = handle.state::<Children>();
            let mut c = children.0.lock().unwrap();
            c.retain(|r| !(r.pid == last && r.terminal == entry.terminal));
            c.iter().any(|r| r.tool == entry.tool)
        };
        // A tool with another window still open (a new window from its
        // tile) is still running.
        if !same_tool {
            let _ = handle.emit("tool-exited", key(entry.tool));
        }
    });
}

fn launch_app(app: AppHandle, t: Tool, s: AppSpec, rect: Rect, models: &Value, target: &Target) -> Result<(), String> {
    let bundle_dir = app_path(&app, &s).ok_or_else(|| format!("{} is not installed.", name(t)))?;
    let bin = bundle_dir.join("Contents/MacOS").join(s.exec);
    let home = app.path().home_dir().map_err(|e| e.to_string())?;

    // Already ours: bring it back into the glass, touch nothing else.
    let mine: Vec<u32> = ours(&app, t).iter().map(|r| r.pid).collect();
    let running = running_pids(s.process);
    if running.iter().any(|p| mine.contains(p)) {
        let handle = app.clone();
        thread::spawn(move || {
            if let Err(e) = place_window(t, &s, &rect) {
                notice(&handle, t, &e);
            }
        });
        return Ok(());
    }
    // Set up by the organization's policy: open it as it is. An instance
    // the user already has open is simply brought forward and placed.
    let policy = org_policy(t);
    if policy && !running.is_empty() {
        let handle = app.clone();
        thread::spawn(move || {
            if let Err(e) = place_window(t, &s, &rect) {
                notice(&handle, t, &e);
            }
        });
        return Ok(());
    }
    if !running.is_empty() {
        quit_and_wait(t, &s)?;
    }

    // Configure only once the app is not running: these apps rewrite their
    // config on the way out. The key reaches each app the way its format
    // allows without ever being written to a file.
    let mut env: Option<(&str, String)> = None;
    match t {
        Tool::Desktop if policy => {}
        Tool::Desktop => {
            let helper = helper_path(&app.path().app_config_dir().map_err(|e| e.to_string())?, HELPER_NAME);
            config::write_helper(&helper)?;
            forget_shared_clear(&app, t);
            config::write_claude_desktop(&home, &helper, models, target)?;
        }
        Tool::ChatGpt => {
            let k = keychain::get_key().ok_or("No key in the keychain. Connect first.")?;
            let dir = app.path().app_config_dir().map_err(|e| e.to_string())?;
            let helper = helper_path(&dir, CODEX_HELPER_NAME);
            config::write_helper(&helper)?;
            forget_shared_clear(&app, t);
            let catalog = chatgpt_catalog(&app, bundled_codex(&bundle_dir).as_deref(), models, target, &dir.join(CHATGPT_CATALOG));
            if let Err(miss) = catalog {
                let _ = app.emit("tool-notice", json!({ "tool": key(t), "message": chatgpt_no_catalog(miss) }));
            }
            chatgpt::write_config(&home, models, target, catalog.ok().as_deref(), &helper)?;
            env = Some(("CONSUS_API_KEY", k));
        }
        Tool::Code | Tool::Codex | Tool::Pi | Tool::OpenCode | Tool::Cline | Tool::Factory | Tool::VsCode => return Err(format!("{} is not a desktop app.", name(t))),
    }

    // The app's own output is not the launcher's to read or keep.
    let mut cmd = Command::new(&bin);
    cmd.stdout(Stdio::null()).stderr(Stdio::null());
    // The launcher's own Claude session must not leak into either app, and
    // ChatGPT's embedded Codex must not read another home or endpoint.
    for (k, _) in std::env::vars_os() {
        let name = k.to_string_lossy();
        if inherited_claude_var(&name) || (t == Tool::ChatGpt && CODEX_SCRUB.matches(&name)) {
            cmd.env_remove(k);
        }
    }
    if let Some((k, v)) = env {
        cmd.env(k, v);
    }
    let before = running_pids(s.process);
    let mut child = cmd.spawn().map_err(|e| format!("{}: {e}", bin.display()))?;
    let (pid, started) = (child.id(), Instant::now());
    let handle = app.clone();
    track(&app, Running { tool: t, pid, terminal: None, copy: false }, move || {
        if let Err(e) = place_window(t, &s, &rect) {
            notice(&handle, t, &e);
        }
        let _ = child.wait();
        follow_handoff(&handle, t, &|| running_pids(s.process), before, pid, started)
    });
    Ok(())
}

/// Whether the desktop apps open as Consus copies (dual mode): macOS only;
/// on Windows the mode changes nothing.
fn dual(s: &settings::Settings) -> bool {
    cfg!(target_os = "macos") && s.mode == settings::Mode::Dual
}

/// Dual mode on Windows (tools/dual_win.rs).
#[cfg(windows)]
fn win_dual(s: &settings::Settings) -> bool {
    s.mode == settings::Mode::Dual
}

/// Windows dual mode: why the tile is greyed, when IT's settings for the
/// app reach every copy of it; None otherwise.
fn win_copy_lock(s: Option<&settings::Settings>, t: Tool) -> Option<String> {
    #[cfg(windows)]
    if s.is_some_and(win_dual) && app_spec(t).is_some() && win::copy_locked(t) {
        return Some(win::copy_locked_here(t));
    }
    let _ = (s, t);
    None
}

/// Windows dual mode, leave_shared's part: what an earlier launcher in
/// locked mode wrote to the person's own Claude or ChatGPT goes, only while
/// that app is closed (it writes its settings back as it quits); otherwise
/// the next start or launch tries again.
#[cfg(windows)]
fn leave_own_app(app: &AppHandle, t: Tool, home: &Path, catalog: &Path) {
    if holds_launcher_config(home, t) && !win::own_app_running(t) {
        codex_logout(app, home, t);
        let _ = remove_config(home, catalog, t);
    }
}

/// settle_copies on Windows: at each start and each new read of the
/// settings, the person's own apps are left as dual mode wants them, and a
/// copy no longer wanted (locked mode, or its tool turned off) is retired
/// once it is closed.
#[cfg(windows)]
fn settle_win_copies(app: &AppHandle, s: &settings::Settings, home: &Path, catalog: &Path) {
    for t in [Tool::Desktop, Tool::ChatGpt] {
        if win_dual(s) {
            leave_own_app(app, t, home, catalog);
            if s.allows(key(t)) {
                continue;
            }
        }
        win::retire_copy(t);
    }
}

/// One Consus copy made at a time, so two quick clicks never clone twice.
static COPYING: Mutex<()> = Mutex::new(());

fn copies_of(app: &AppHandle, t: Tool) -> Option<dual::Copies> {
    dual::Copies::of(&app.path().app_config_dir().ok()?, t)
}

/// Where chats with no project of the Consus ChatGPT work: beside the
/// terminal tools' ~/Consus, never the ~/Documents/Codex of the person's own.
fn copy_work_dir(person: &Path) -> PathBuf {
    claude_code::work_dir(person).join("ChatGPT")
}

/// Dual mode: opens the Consus copy of Claude or ChatGPT (tools/dual.rs)
/// beside the person's own app, which nothing here finds, quits, places,
/// counts, or writes to. Without the installed app, as in locked mode: not
/// installed.
fn launch_copy(app: AppHandle, t: Tool, s: AppSpec, rect: Rect, models: &Value, target: &Target) -> Result<(), String> {
    let installed = app_path(&app, &s).ok_or_else(|| format!("{} is not installed.", name(t)))?;
    // Already open: brought back into the glass, nothing else touched.
    if let Some(pid) = ours(&app, t).into_iter().filter(|r| r.copy).map(|r| r.pid).find(|p| alive(*p)) {
        let handle = app.clone();
        thread::spawn(move || {
            if let Err(e) = place_copy(t, &|| vec![pid], &rect) {
                notice(&handle, t, &e);
            }
        });
        return Ok(());
    }
    if dual::machine_lock(t) {
        return Err(dual::locked_here(t));
    }
    let dir = app.path().app_config_dir().map_err(|e| e.to_string())?;
    let person = app.path().home_dir().map_err(|e| e.to_string())?;
    let copies = dual::Copies::of(&dir, t).ok_or_else(|| format!("{} is not a desktop app.", name(t)))?;
    leave_shared(&app, t, &person);
    let bundle = {
        let _one = COPYING.lock().unwrap_or_else(PoisonError::into_inner);
        copies.prepare(&installed)?
    };
    dual::ready_home(&copies.home, &person)?;
    // A copy the launcher does not track (still running after an earlier
    // launcher run ended) is closed first: its settings are about to change,
    // and two copies must not share one home.
    let strays = copies.main_pids(&dual::processes());
    if !strays.is_empty() && !dual::quit(&strays) {
        return Err(format!("The Consus copy of {} is still running. Close it and try again.", name(t)));
    }

    let mut cmd = copies.command(&bundle);
    match t {
        Tool::Desktop => {
            let helper = helper_path(&dir, HELPER_NAME);
            config::write_helper(&helper)?;
            config::write_claude_desktop_copy(&copies.home, &helper, models, target)?;
        }
        Tool::ChatGpt => {
            let k = keychain::get_key().ok_or("No key in the keychain. Connect first.")?;
            let helper = helper_path(&dir, CODEX_HELPER_NAME);
            config::write_helper(&helper)?;
            let work = copy_work_dir(&person);
            fs::create_dir_all(&work).map_err(|e| format!("{}: {e}", work.display()))?;
            let catalog = chatgpt_catalog(&app, bundled_codex(&bundle).as_deref(), models, target, &copies.home.join(CHATGPT_CATALOG));
            if let Err(miss) = catalog {
                let _ = app.emit("tool-notice", json!({ "tool": key(t), "message": chatgpt_no_catalog(miss) }));
            }
            chatgpt::write_copy_config(&copies.home, models, target, catalog.ok().as_deref(), &helper, &work)?;
            cmd.env("CONSUS_API_KEY", k);
        }
        Tool::Code | Tool::Codex | Tool::Pi | Tool::OpenCode | Tool::Cline | Tool::Factory | Tool::VsCode => return Err(format!("{} is not a desktop app.", name(t))),
    }

    let exe = copies.exe(&bundle);
    let before = dual::pids_at(&dual::processes(), &exe);
    let mut child = cmd.spawn().map_err(|e| format!("{}: {e}", exe.display()))?;
    let (pid, started) = (child.id(), Instant::now());
    let handle = app.clone();
    track(&app, Running { tool: t, pid, terminal: None, copy: true }, move || {
        // By the copy's own program: ChatGPT's second process runs it too.
        let at = || dual::pids_at(&dual::processes(), &exe);
        if let Err(e) = place_copy(t, &at, &rect) {
            notice(&handle, t, &e);
        }
        let _ = child.wait();
        follow_handoff(&handle, t, &at, before, pid, started)
    });
    // Versions of the copy nothing runs from any more.
    thread::spawn(move || copies.prune(bundle.parent().unwrap_or(&bundle)));
    Ok(())
}

/// place_window for a Consus copy: its process by pid, never by name or
/// bundle id, which would also find the person's own app, and brought to
/// the front by that pid. `pids` is asked each round, as ChatGPT hands off
/// to a second process while it starts.
fn place_copy(t: Tool, pids: &dyn Fn() -> Vec<u32>, rect: &Rect) -> Result<(), String> {
    let (x, y, w, h) = (rect.x.round(), rect.y.round(), rect.w.round(), rect.h.round());
    let process = |pid: u32| format!("first process whose unix id is {pid}");
    let mut seen = None;
    'wait: for _ in 0..60 {
        for pid in pids() {
            match osascript(&format!("tell application \"System Events\" to (exists window 1 of ({}))", process(pid))) {
                Ok(v) if v == "true" => {
                    seen = Some(pid);
                    break 'wait;
                }
                Err(e) if e.contains("assistive access") => return Err(e),
                _ => {}
            }
        }
        thread::sleep(Duration::from_millis(250));
    }
    let pid = seen.ok_or_else(|| format!("{} did not open a window in time.", name(t)))?;
    osascript(&format!(
        "tell application \"System Events\" to tell ({})\n\
           set position of window 1 to {{{x}, {y}}}\n\
           set size of window 1 to {{{w}, {h}}}\n\
           set frontmost to true\n\
         end tell",
        process(pid)
    ))
    .map(|_| ())
}

/// Dual mode: what an earlier launcher wrote to the person's own Claude or
/// ChatGPT (the one-copy settings, the org's servers and their tokens) goes,
/// and nothing of the person's. Once nothing of the launcher's is left
/// there, a note in the launcher's folder says so, and the person's app is
/// not looked at again until a launch in locked mode writes there anew. The
/// person's app writes its settings back as it quits, so while it runs (a
/// process of the installed app's own program, found by that path) the
/// removal waits for the next start. Best effort.
fn leave_shared(app: &AppHandle, t: Tool, home: &Path) {
    let (Some(c), Some(s)) = (copies_of(app, t), app_spec(t)) else {
        return;
    };
    let clear = c.shared_clear();
    if clear.exists() {
        return;
    }
    let left = match t {
        Tool::Desktop => config::has_claude_desktop(home),
        _ => chatgpt::has_config(home) || chatgpt::has_servers(),
    };
    if left {
        let open = app_path(app, &s).is_some_and(|b| !dual::pids_at(&dual::processes(), &b.join("Contents/MacOS").join(s.exec)).is_empty());
        let catalog = app.path().app_config_dir().map(|d| d.join(CHATGPT_CATALOG)).unwrap_or_default();
        if open {
            return;
        }
        codex_logout(app, home, t);
        if remove_config(home, &catalog, t).is_err() {
            return;
        }
    }
    if let Some(dir) = clear.parent() {
        let _ = fs::create_dir_all(dir);
    }
    let _ = fs::write(&clear, "");
}

/// A launch in locked mode writes to the person's own app again, so dual
/// mode looks there again (leave_shared).
fn forget_shared_clear(app: &AppHandle, t: Tool) {
    if let Some(c) = copies_of(app, t) {
        let _ = fs::remove_file(c.shared_clear());
    }
}

/// The Consus copy's side of a tool, once its app is closed: the settings
/// that reach Consus and the org's connectors go from its home, with the
/// connector tokens it kept there, and so do the app copies, unless a
/// helper of one still runs (the next start tries again). Its chats and
/// files stay, as the terminal tools' profiles keep theirs.
fn retire_copy(app: &AppHandle, t: Tool, c: &dual::Copies) -> Result<(), String> {
    let settings = match t {
        Tool::Desktop => config::remove_claude_desktop(&c.home),
        _ => {
            let catalog = c.home.join(CHATGPT_CATALOG);
            let work = app.path().home_dir().map(|h| copy_work_dir(&h)).unwrap_or_default();
            let removed = chatgpt::remove_copy_config(&c.home, &catalog, &work);
            let _ = fs::remove_file(&catalog);
            removed.and(codex::delete_mcp_credentials_in(&c.codex_home()))
        }
    };
    if !c.running(&dual::processes()) {
        let _ = fs::remove_dir_all(&c.versions);
    }
    settings
}

/// At sign out, whatever the mode: the Consus copy, if it runs, is closed
/// by its pid, then its side is retired. Nothing when there never was one.
fn sign_out_copy(app: &AppHandle, t: Tool) -> Result<(), String> {
    let Some(c) = copies_of(app, t).filter(|c| c.versions.exists() || c.home.exists()) else {
        return Ok(());
    };
    let pids = c.main_pids(&dual::processes());
    if !pids.is_empty() && !dual::quit(&pids) {
        return Err(format!("The Consus copy of {} is still running. Close it and try again.", name(t)));
    }
    retire_copy(app, t, &c)
}

/// The Consus copies as the settings now say, at each start and each new
/// read of the settings: in dual mode an earlier launcher's settings leave
/// the person's own apps (leave_shared); a copy no longer wanted (locked
/// mode, or its tool turned off) is retired once nothing runs from it.
fn settle_copies(app: &AppHandle, s: &settings::Settings, home: &Path) {
    for t in [Tool::Desktop, Tool::ChatGpt] {
        if dual(s) {
            leave_shared(app, t, home);
        }
        if dual(s) && s.allows(key(t)) {
            continue;
        }
        if let Some(c) = copies_of(app, t).filter(|c| c.versions.exists() || c.home.exists()) {
            if !c.running(&dual::processes()) {
                let _ = retire_copy(app, t, &c);
            }
        }
    }
}

/// Only an exit this soon after the start can be a handoff; a later one is
/// the user quitting.
const HANDOFF_WINDOW: Duration = Duration::from_secs(30);
/// How long the successor may take to show up after the exit.
const HANDOFF_WAIT: Duration = Duration::from_secs(4);

/// ChatGPT (26.930) hands off on every start: the process the launcher
/// started exits after a few seconds and a second one carries on. When the
/// started process exits that early, a process `now` lists that was not
/// running before takes its place in Children and is watched until it
/// exits; this returns the pid the entry ended with. `now` lists the app's
/// processes by name in locked mode, which is safe because the launcher
/// quit every instance before starting this one, and these apps run one
/// instance at a time; for a Consus copy, by the copy's own program.
fn follow_handoff(app: &AppHandle, t: Tool, now: &dyn Fn() -> Vec<u32>, mut seen: Vec<u32>, pid: u32, started: Instant) -> u32 {
    if started.elapsed() > HANDOFF_WINDOW {
        return pid;
    }
    seen.push(pid);
    let exited = Instant::now();
    let next = loop {
        if let Some(n) = successor(&seen, &now()) {
            break n;
        }
        if exited.elapsed() >= HANDOFF_WAIT {
            return pid;
        }
        thread::sleep(Duration::from_millis(250));
    };
    if let Some(r) = app.state::<Children>().0.lock().unwrap().iter_mut().find(|r| r.tool == t && r.pid == pid) {
        r.pid = next;
    }
    while alive(next) {
        thread::sleep(Duration::from_secs(2));
    }
    next
}

/// The first running pid that is none of those seen so far.
fn successor(seen: &[u32], now: &[u32]) -> Option<u32> {
    now.iter().copied().find(|p| !seen.contains(p))
}

/// Variables that belong to whatever Claude session the launcher itself was
/// started from, or that could route a tool around the gateway.
fn inherited_claude_var(name: &str) -> bool {
    CLAUDE_SCRUB.matches(name)
}

fn applescript_string(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

/// The program a terminal tool runs, as PATH and `ps` name it (Pi, a Node
/// script, sets its process title to "pi"). Exhaustive on purpose: a new
/// tool must say whether it is a terminal tool.
fn terminal_process(t: Tool) -> Option<&'static str> {
    match t {
        Tool::Code => Some("claude"),
        Tool::Codex => Some("codex"),
        Tool::Pi => Some("pi"),
        Tool::OpenCode => Some("opencode"),
        Tool::Cline => Some("cline"),
        Tool::Factory => Some("droid"),
        Tool::Desktop | Tool::ChatGpt | Tool::VsCode => None,
    }
}

/// Opens a terminal tool in a Terminal window placed in the glass. The
/// script always runs under /bin/sh whatever the user's login shell is
/// (fish and nushell do not parse POSIX), single-quoted, so it must not
/// contain a single quote; macOS account names cannot.
///
/// `folder`: a new window in that folder (Claude Code and Codex), next to
/// any already open; None is the tile's own window, brought back if open.
fn launch_terminal(app: AppHandle, t: Tool, rect: Rect, models: &Value, target: &Target, folder: Option<&Path>) -> Result<(), String> {
    // Already ours: bring the terminal back into the glass.
    if folder.is_none() {
        if let Some((window, _)) = ours(&app, t).into_iter().filter_map(|r| r.terminal).find(|(_, tty)| tty_busy(tty)) {
            let handle = app.clone();
            thread::spawn(move || {
                if let Err(e) = place_terminal(window, &rect) {
                    notice(&handle, t, &e);
                }
            });
            return Ok(());
        }
    }

    // Claude Code's session file pins the proxy and certificate variables
    // to the person's own (claude_code::PERSON_ENV), which a Terminal
    // window gets from their login shell, not from the launcher's.
    let person = matches!(t, Tool::Code).then(person_env).flatten();
    let inner = match folder {
        Some(f) => terminal::session_script(&app, t, models, target, &terminal::Start { work: Some(f), clear: true, person, title: false })?,
        None => terminal_script(&app, t, models, target, person)?,
    };
    if inner.contains('\'') {
        return Err("A path contains a quote character, which the launcher cannot pass to Terminal.".into());
    }
    let cmd = applescript_string(&format!("exec /bin/sh -c '{inner}'"));
    // Always a window of our own, found by its tab's tty, never by which
    // window is in front. A Terminal that a tell block starts also opens
    // its default window, so a Terminal that is not running is started with
    // `launch` first, which opens none (tested cold, 2026-09-24).
    let out = osascript(&format!(
        "if application \"Terminal\" is not running then launch application \"Terminal\"\n\
         tell application \"Terminal\"\n\
           set t to do script \"{cmd}\"\n\
           set tt to tty of t\n\
           repeat with w in windows\n\
             repeat with x in tabs of w\n\
               if tty of x is tt then return (id of w as text) & \" \" & tt\n\
             end repeat\n\
           end repeat\n\
           return \"0 \" & tt\n\
         end tell"
    ))?;
    let mut parts = out.split_whitespace();
    let (window, tty) = (|| {
        let w = parts.next()?.parse::<i64>().ok().filter(|w| *w != 0)?;
        Some((w, parts.next()?.trim_start_matches("/dev/").to_string()))
    })()
    .ok_or_else(|| format!("Terminal gave an unexpected answer: {out}"))?;
    if let Err(e) = place_terminal(window, &rect) {
        notice(&app, t, &e);
    }

    let watched = tty.clone();
    track(&app, Running { tool: t, pid: 0, terminal: Some((window, tty)), copy: false }, move || {
        // The script exec'd the tool, so the tty empties when it exits.
        thread::sleep(Duration::from_secs(2));
        while tty_busy(&watched) {
            thread::sleep(Duration::from_secs(2));
        }
        close_terminal_window(window);
        0
    });
    Ok(())
}

#[tauri::command]
pub async fn launch_tool(app: AppHandle, tool: String, rect: Rect, models: Value) -> Result<(), String> {
    let t = tool_from_key(&tool).ok_or_else(|| format!("unknown tool {tool}"))?;
    let settings = settings::current()?;
    if !offered(t) {
        return Err(format!("{} is not available on this platform yet.", name(t)));
    }
    if !settings.allows(key(t)) {
        return Err(format!("Your organization has not enabled {} in the launcher.", name(t)));
    }
    if t == Tool::VsCode {
        let _ = rect;
        let launched = vscode::launch(app.clone(), &models, &settings.target);
        connector_notice(&app, t);
        return launched;
    }
    #[cfg(windows)]
    if win_dual(&settings) && app_spec(t).is_some() {
        if let Ok((home, catalog)) = removal_paths(&app) {
            leave_own_app(&app, t, &home, &catalog);
        }
        let launched = win::launch_copy(app.clone(), t, &models, &settings.target);
        connector_notice(&app, t);
        return launched;
    }
    if !cfg!(target_os = "macos") {
        let _ = rect;
        let launched = other_launch(app.clone(), t, &models, &settings.target);
        connector_notice(&app, t);
        return launched;
    }
    let launched = match app_spec(t) {
        Some(s) if dual(&settings) => launch_copy(app.clone(), t, s, rect, &models, &settings.target),
        Some(s) => launch_app(app.clone(), t, s, rect, &models, &settings.target),
        None => launch_terminal(app.clone(), t, rect, &models, &settings.target, None),
    };
    connector_notice(&app, t);
    launched
}

/// The `consus` command's links, at each start (macOS; tools/command.rs),
/// and the person's shell variables Claude Code's session file pins, read
/// now so the first launch does not wait for the shell. Best effort.
pub fn set_up_command(app: &AppHandle) {
    #[cfg(target_os = "macos")]
    if let Some(home) = app.home() {
        if let Err(e) = command::install(&home) {
            eprintln!("consus command: {e}");
        }
        let _ = person_env();
    }
    #[cfg(not(target_os = "macos"))]
    let _ = app;
}

/// Where the `consus` command stands, for the Open tab; None where there
/// is no command (Windows).
#[tauri::command]
pub async fn consus_command_status(app: AppHandle) -> Option<Value> {
    #[cfg(target_os = "macos")]
    return serde_json::to_value(command::status(&app.home()?)).ok();
    #[cfg(not(target_os = "macos"))]
    {
        let _ = app;
        None
    }
}

/// The tile's second action for Claude Code and Codex (macOS): another
/// window, in a folder the person picks, next to any already open. The
/// folder comes from macOS's own folder dialog (osascript, so no new
/// dependency); cancelling it opens nothing (false). Checks as launch_tool
/// does.
#[tauri::command]
pub async fn launch_tool_in_folder(app: AppHandle, tool: String, rect: Rect, models: Value) -> Result<bool, String> {
    let t = tool_from_key(&tool).filter(|t| matches!(t, Tool::Code | Tool::Codex)).ok_or_else(|| format!("unknown tool {tool}"))?;
    if !cfg!(target_os = "macos") {
        return Err(format!("A new {} window is not available on this platform yet.", name(t)));
    }
    let settings = settings::current()?;
    if !settings.allows(key(t)) {
        return Err(format!("Your organization has not enabled {} in the launcher.", name(t)));
    }
    let Some(folder) = choose_folder(t)? else {
        return Ok(false);
    };
    let launched = launch_terminal(app.clone(), t, rect, &models, &settings.target, Some(&folder));
    connector_notice(&app, t);
    launched.map(|_| true)
}

/// A folder from macOS's folder dialog, or None when the person cancels.
fn choose_folder(t: Tool) -> Result<Option<PathBuf>, String> {
    let prompt = applescript_string(&format!("Choose a folder for {}", name(t)));
    let script = format!(
        "try\n\
           set f to choose folder with prompt \"{prompt}\" default location (path to home folder)\n\
           return POSIX path of f\n\
         on error number -128\n\
           return \"\"\n\
         end try"
    );
    let out = osascript(&script)?;
    let path = out.trim_end_matches('\n');
    Ok((!path.is_empty()).then(|| PathBuf::from(path.trim_end_matches('/'))).filter(|p| p.is_absolute()))
}

type Pins = Vec<(String, String)>;

/// The person's own values of claude_code::PERSON_ENV, as a Terminal
/// window's login shell has them (a company proxy or certificate set in
/// their shell's startup file), read once per launcher run. None when the
/// shell does not answer within three seconds: the session file then
/// leaves them out, as before.
fn person_env() -> Option<Pins> {
    static READ: Mutex<Option<Option<Pins>>> = Mutex::new(None);
    let mut read = READ.lock().unwrap();
    if let Some(r) = read.as_ref() {
        return r.clone();
    }
    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".into());
    let out = output_within(Command::new(shell).args(["-ilc", "/usr/bin/env -0"]), Duration::from_secs(3));
    let r = out.as_deref().map(pins_from_env0);
    *read = Some(r.clone());
    r
}

/// claude_code::person_pins from `env -0` output. Anything a startup file
/// printed before it ends up in the first entry's name, which then matches
/// nothing.
fn pins_from_env0(out: &str) -> Pins {
    let vars: HashMap<&str, &str> = out.split('\0').filter_map(|e| e.split_once('=')).collect();
    claude_code::person_pins(|k| vars.get(k).map(|v| v.to_string()))
}

/// A connector step that failed during this launch (custom::launch_step),
/// on the tool's tile. The tool opened anyway.
fn connector_notice(app: &AppHandle, t: Tool) {
    if let Some(message) = crate::custom::take_notice(key(t)) {
        let _ = app.emit("tool-notice", json!({ "tool": key(t), "message": message }));
    }
}

/// Removes the settings the launcher wrote for one tool and leaves the rest.
/// `catalog` is the launcher's ChatGPT model catalog, in the launcher's own
/// folder.
fn remove_config(home: &Path, catalog: &Path, t: Tool) -> Result<(), String> {
    match t {
        Tool::Desktop => config::remove_claude_desktop(home),
        Tool::ChatGpt => {
            chatgpt::remove_config(home, catalog)?;
            // Only once the config no longer points at it.
            let _ = fs::remove_file(catalog);
            Ok(())
        }
        Tool::Code => claude_code::remove_settings(home),
        Tool::Codex => codex::remove_config(home),
        // The label's extension is in the launcher's folder, beside the catalog.
        Tool::Pi => pi::remove_config(home).and(catalog.parent().map_or(Ok(()), pi::remove_label_extension)),
        Tool::OpenCode => opencode::remove_config(home),
        Tool::Cline => {
            stop_cline_hub(home);
            cline::remove_config(home)
        }
        Tool::Factory => factory::remove_config(home),
        Tool::VsCode => crate::vscode::remove_config(home),
    }
}

/// Stops the Cline hub registered in the launcher's Cline profile, so no
/// process keeps an old key and the next run starts one with the current
/// key (cline.rs, the hub). Never one the user's own ~/.cline registered.
pub(crate) fn stop_cline_hub(home: &Path) {
    let Some(hub) = cline::read_hub(home) else {
        return;
    };
    let asked = ask_hub_to_stop(&hub);
    if let Some(pid) = hub.pid {
        let gone = |ms: u64| {
            let end = Instant::now() + Duration::from_millis(ms);
            while Instant::now() < end {
                if !pid_alive(pid) {
                    return true;
                }
                thread::sleep(Duration::from_millis(100));
            }
            !pid_alive(pid)
        };
        if !(asked && gone(3000)) && pid_alive(pid) && command_line(pid).is_some_and(|c| cline::is_hub_command(&c)) {
            end_process(pid);
            gone(2000);
        }
    }
    cline::forget_hub(home);
}

/// POST /shutdown with the hub's own token, as `cline hub stop` does.
fn ask_hub_to_stop(hub: &cline::Hub) -> bool {
    use std::io::Write;
    use std::net::{TcpStream, ToSocketAddrs};
    let Some(addr) = (hub.host.as_str(), hub.port).to_socket_addrs().ok().and_then(|mut a| a.next()) else {
        return false;
    };
    let Ok(mut s) = TcpStream::connect_timeout(&addr, Duration::from_secs(2)) else {
        return false;
    };
    let _ = s.set_read_timeout(Some(Duration::from_secs(3)));
    let _ = s.set_write_timeout(Some(Duration::from_secs(2)));
    if s.write_all(cline::shutdown_request(hub).as_bytes()).is_err() {
        return false;
    }
    let mut head = [0u8; 16];
    let n = s.read(&mut head).unwrap_or(0);
    // 2xx; a reset before the answer still means it is going (its
    // teardown races the reply, hub-websocket-server.ts:596-602).
    n == 0 || String::from_utf8_lossy(&head[..n]).split_whitespace().nth(1).is_some_and(|c| c.starts_with('2'))
}

#[cfg(not(windows))]
fn pid_alive(pid: u32) -> bool {
    alive(pid)
}

#[cfg(windows)]
fn pid_alive(pid: u32) -> bool {
    win::alive(pid)
}

#[cfg(not(windows))]
fn command_line(pid: u32) -> Option<String> {
    let o = Command::new("ps").args(["-ww", "-p", &pid.to_string(), "-o", "command="]).output().ok()?;
    Some(String::from_utf8_lossy(&o.stdout).trim().to_string()).filter(|c| !c.is_empty())
}

#[cfg(windows)]
fn command_line(pid: u32) -> Option<String> {
    win::command_line(pid)
}

#[cfg(not(windows))]
fn end_process(pid: u32) {
    let _ = Command::new("kill").arg(pid.to_string()).status();
}

#[cfg(windows)]
fn end_process(pid: u32) {
    win::end_tree(pid);
}

/// The launcher's home folder and ChatGPT catalog.
fn removal_paths(app: &AppHandle) -> Result<(PathBuf, PathBuf), String> {
    let home = app.path().home_dir().map_err(|e| e.to_string())?;
    let catalog = app.path().app_config_dir().map(|d| d.join(CHATGPT_CATALOG)).unwrap_or_default();
    Ok((home, catalog))
}

/// The one-time notices for the org's own MCP servers, asked for when the
/// window comes to the front (tools/connectors.rs).
#[tauri::command]
pub async fn connector_notices(set_up: Vec<String>) -> Vec<Value> {
    connectors::connector_notices(&set_up)
}

/// Async so `claude mcp remove`, which can take seconds, runs off the UI
/// thread.
#[tauri::command]
pub async fn remove_tool_configs(app: AppHandle) -> Result<(), String> {
    let (home, catalog) = removal_paths(&app)?;
    let dual_mode = settings::current().is_ok_and(|s| dual(&s));
    #[cfg(windows)]
    let win_dual_mode = settings::current().is_ok_and(|s| win_dual(&s));
    TOOLS
        .into_iter()
        .map(|t| {
            // The Consus copies, by their pids only, whatever the mode.
            let copy = sign_out_copy(&app, t);
            #[cfg(windows)]
            let copy = copy.and(if app_spec(t).is_some() { win::sign_out_copy(t) } else { Ok(()) });
            // Windows dual mode: the person's own app keeps running; the
            // launcher's settings leave it only while it is closed.
            #[cfg(windows)]
            if win_dual_mode && app_spec(t).is_some() {
                leave_own_app(&app, t, &home, &catalog);
                return copy;
            }
            // In dual mode the person's own Claude and ChatGPT are not the
            // launcher's to close; only an earlier launcher's settings leave.
            if dual_mode && app_spec(t).is_some() {
                leave_shared(&app, t, &home);
                return copy;
            }
            // Claude Desktop and ChatGPT write their config back when they
            // quit, which would undo the removal, so one holding the
            // launcher's settings is closed first, as a launch does. One
            // that will not close still loses the settings now, and the
            // reason is reported so the person can close it.
            // VS Code: only the instance this launcher started, by its pid.
            let closed = if t == Tool::VsCode {
                vscode::quit_ours(&app);
                Ok(())
            } else if holds_launcher_config(&home, t) {
                quit_app(t)
            } else {
                Ok(())
            };
            codex_logout(&app, &home, t);
            remove_config(&home, &catalog, t).and(closed).and(copy)
        })
        // Last, after every tool's removal has read the owned names it needs
        // from the record: `once_with`, since an array would run it first.
        .chain(std::iter::once_with(|| sign_out_connectors(&app, &home)))
        .fold(Ok(()), Result::and)
}

/// Whether a desktop app holds settings the launcher wrote. An app the
/// launcher never set up is left open at sign out.
fn holds_launcher_config(home: &Path, t: Tool) -> bool {
    match t {
        Tool::Desktop => config::has_claude_desktop(home),
        Tool::ChatGpt => chatgpt::has_config(home) || chatgpt::has_servers(),
        Tool::Code | Tool::Codex | Tool::Pi | Tool::OpenCode | Tool::Cline | Tool::Factory | Tool::VsCode => false,
    }
}

/// Closes Claude Desktop or ChatGPT if it is open. The command-line tools
/// read their settings per session, so there is nothing to close.
fn quit_app(t: Tool) -> Result<(), String> {
    if !app_running(t) {
        return Ok(());
    }
    if cfg!(target_os = "macos") {
        app_spec(t).map_or(Ok(()), |s| quit_and_wait(t, &s))
    } else {
        other_quit(t)
    }
}

/// The tools an org's settings turn off.
fn turned_off(s: &settings::Settings) -> Vec<Tool> {
    TOOLS.into_iter().filter(|t| !s.allows(key(*t))).collect()
}

/// At startup, a tool the org has turned off loses the settings the launcher
/// wrote for it, so it stops reaching Consus through the launcher. Settings
/// that fail to load change nothing: they hide every tool until fixed, and a
/// typo should not undo anyone's setup.
pub fn remove_turned_off(app: &AppHandle) {
    let (Ok(s), Ok((home, catalog))) = (settings::current(), removal_paths(app)) else {
        return;
    };
    for t in turned_off(&s) {
        // A running app writes its config back when it quits; the next
        // start tries again. In dual mode the person's own Claude and
        // ChatGPT are settle_copies' (below), never counted here.
        if !(dual(&s) && app_spec(t).is_some()) && !app_running(t) {
            codex_logout(app, &home, t);
            let _ = remove_config(&home, &catalog, t);
        }
        if t == Tool::Code {
            let _ = remove_claude_connectors(app, &home);
        }
    }
    settle_copies(app, &s, &home);
    #[cfg(windows)]
    settle_win_copies(app, &s, &home, &catalog);
}

/// Whether Claude Desktop or ChatGPT is open. The command-line tools read
/// their settings per session, so they never count.
fn app_running(t: Tool) -> bool {
    if cfg!(target_os = "macos") {
        app_spec(t).is_some_and(|s| !running_pids(s.process).is_empty())
    } else {
        other_running(t)
    }
}

#[cfg(windows)]
fn other_running(t: Tool) -> bool {
    win::running(t)
}

#[cfg(not(windows))]
fn other_running(_: Tool) -> bool {
    false
}

#[cfg(windows)]
fn other_quit(t: Tool) -> Result<(), String> {
    win::quit(t)
}

#[cfg(not(windows))]
fn other_quit(_: Tool) -> Result<(), String> {
    Ok(())
}

/// On launcher exit the apps it started are asked to quit, then killed if
/// they ignore that. Apps the user opened themselves are left alone, and
/// so is every claude session the launcher did not start.
pub fn terminate_children(app: &AppHandle) {
    // VS Code by its own pid-only path, never by bundle or name.
    vscode::quit_ours(app);
    let mine: Vec<Running> = {
        let children = app.state::<Children>();
        let guard = children.0.lock().unwrap();
        guard.iter().filter(|r| r.tool != Tool::VsCode).cloned().collect()
    };
    if !cfg!(target_os = "macos") {
        other_terminate(&mine);
        return;
    }
    // Only the tool's own program on the tracked tty: if that tty was freed
    // and reused by the time the launcher quits, whatever else is on it is
    // not ours.
    for r in &mine {
        if let Some((window, tty)) = &r.terminal {
            if let Some(program) = terminal_process(r.tool) {
                for pid in tty_pids(tty, program) {
                    let _ = Command::new("kill").arg(pid).status();
                }
            }
            for _ in 0..10 {
                if !tty_busy(tty) {
                    break;
                }
                thread::sleep(Duration::from_millis(200));
            }
            close_terminal_window(*window);
        }
    }
    let apps: Vec<&Running> = mine.iter().filter(|r| r.terminal.is_none() && alive(r.pid)).collect();
    if apps.is_empty() {
        return;
    }
    for t in TOOLS {
        if apps.iter().any(|r| r.tool == t && !r.copy) {
            if let Some(s) = app_spec(t) {
                ask_to_quit(s.bundle);
            }
        }
    }
    // A Consus copy by its pid alone: its bundle id is the person's own app's.
    for r in apps.iter().filter(|r| r.copy) {
        let _ = Command::new("kill").args(["-TERM", &r.pid.to_string()]).status();
    }
    for _ in 0..15 {
        if !apps.iter().any(|r| alive(r.pid)) {
            return;
        }
        thread::sleep(Duration::from_millis(200));
    }
    for r in apps {
        let _ = Command::new("kill").arg(r.pid.to_string()).status();
    }
}

// Windows goes through tools/win.rs; other platforms have no tools yet.

#[cfg(windows)]
fn other_status(t: Tool) -> (bool, Option<String>) {
    win::status(t)
}

#[cfg(windows)]
fn other_launch(app: AppHandle, t: Tool, models: &Value, target: &Target) -> Result<(), String> {
    win::launch(app, t, models, target)
}

#[cfg(windows)]
fn other_terminate(mine: &[Running]) {
    win::terminate(mine)
}

#[cfg(not(windows))]
fn other_status(_: Tool) -> (bool, Option<String>) {
    (false, None)
}

#[cfg(not(windows))]
fn other_launch(_: AppHandle, _: Tool, _: &Value, _: &Target) -> Result<(), String> {
    Err("Tool launch is not supported on this platform yet.".into())
}

#[cfg(not(windows))]
fn other_terminate(_: &[Running]) {}

/// What follows `cmd.exe /d /v:off /s /c` to run an npm `.cmd` tool with
/// arguments that can hold spaces (win::cli_command_with): every part in
/// quotes, the whole in one more pair, `""<tool>" "<arg>" …"`. With /s cmd
/// drops only that outer pair and runs the rest as it is; inside quotes it
/// takes `& ^ ( ) | < >` as they are, and /v:off keeps a `!` from being
/// read as delayed expansion. None when a part has what cmd still reads
/// inside quotes (a quote, a percent sign), a control character, or ends in
/// a backslash (which would escape the closing quote for the tool's own
/// parser). Plain text, so it is tested on every system.
#[cfg_attr(not(windows), allow(dead_code))]
fn cmd_quoted_line(parts: &[&str]) -> Option<String> {
    if parts.is_empty() || parts.iter().any(|p| p.contains(['"', '%']) || p.ends_with('\\') || p.chars().any(char::is_control)) {
        return None;
    }
    let line: Vec<String> = parts.iter().map(|p| format!("\"{p}\"")).collect();
    Some(format!("\"{}\"", line.join(" ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cmd_tools_line_quotes_every_part_and_refuses_what_cmd_reads_in_quotes() {
        let pi = r"C:\Users\Acme Aerospace\AppData\Roaming\npm\pi.cmd";
        for ext in [
            r"C:\Users\Acme Aerospace\.consus-launcher\pi-label-extension.js",
            r"C:\Users\R&D (Acme)\x.js",
            r"C:\Users\a^b\x.js",
            r"C:\Users\Hi!there\x.js",
            r"C:\Users\Zoë 李\x.js",
        ] {
            assert_eq!(cmd_quoted_line(&[pi, "-e", ext]), Some(format!("\"\"{pi}\" \"-e\" \"{ext}\"\"")), "{ext}");
        }
        for bad in [r#"C:\Users\a"b\x.js"#, r"C:\Users\100%\x.js", r"C:\Users\%USERNAME%\x.js", "C:\\Users\\a\nb\\x.js", r"C:\Users\dir\"] {
            assert_eq!(cmd_quoted_line(&[pi, "-e", bad]), None, "{bad:?}");
            assert_eq!(cmd_quoted_line(&[bad, "-e", "x.js"]), None, "{bad:?} as the tool");
        }
        assert_eq!(cmd_quoted_line(&[]), None);
    }

    #[test]
    fn the_persons_proxy_and_certificates_are_read_from_their_shell() {
        let out = "Welcome!\nPATH=/usr/bin\0HTTPS_PROXY=http://proxy.corp.example:8080\0NODE_EXTRA_CA_CERTS=/etc/corp.pem\0X=a=b\0";
        let pins: HashMap<String, String> = pins_from_env0(out).into_iter().collect();
        assert_eq!(pins["HTTPS_PROXY"], "http://proxy.corp.example:8080");
        assert_eq!(pins["NODE_EXTRA_CA_CERTS"], "/etc/corp.pem");
        assert_eq!(pins["HTTP_PROXY"], "", "not set: no proxy");
        assert_eq!(pins.len(), claude_code::PERSON_ENV.len());
    }

    #[test]
    fn opencode_is_also_looked_for_where_its_install_script_puts_it() {
        assert_eq!(own_bin_dir("opencode"), Some(".opencode/bin"));
        for other in ["claude", "codex", "pi", "droid"] {
            assert_eq!(own_bin_dir(other), None, "{other}");
        }
    }

    #[test]
    fn the_successor_is_a_new_process_not_one_already_seen() {
        // Before the launch: nothing. Started 100, which exited; 140 carried on.
        assert_eq!(successor(&[100], &[140]), Some(140));
        assert_eq!(successor(&[100], &[]), None, "it really closed");
        assert_eq!(successor(&[90, 100], &[90]), None, "one that ran before the launch is not ours");
        assert_eq!(successor(&[90, 100], &[90, 140]), Some(140));
    }

    #[test]
    fn the_codex_engine_is_found_in_either_app_layout() {
        let app = std::env::temp_dir().join(format!("consus-launcher-engine-{}.app", std::process::id()));
        let _ = fs::remove_dir_all(&app);
        assert_eq!(bundled_codex(&app), None);
        let old = app.join("Contents/Resources/codex");
        fs::create_dir_all(old.parent().unwrap()).unwrap();
        fs::write(&old, "").unwrap();
        assert_eq!(bundled_codex(&app), Some(old));
        let new = app.join("Contents/Resources/codex-cli/bin/codex");
        fs::create_dir_all(new.parent().unwrap()).unwrap();
        fs::write(&new, "").unwrap();
        assert_eq!(bundled_codex(&app), Some(new), "the current layout wins");
        let _ = fs::remove_dir_all(&app);
    }

    #[test]
    fn a_policy_counts_only_when_it_sets_the_connection() {
        let obj = |v: Value| v.as_object().unwrap().clone();
        assert!(sets_connection(&obj(json!({ "apiKeyHelper": "x" }))));
        assert!(sets_connection(&obj(json!({ "env": { "ANTHROPIC_BASE_URL": "https://api.consus.io" } }))));
        assert!(!sets_connection(&obj(json!({ "permissions": { "deny": ["Bash(rm:*)"] } }))));
        assert!(!sets_connection(&obj(json!({ "env": { "DISABLE_TELEMETRY": "1" } }))));
    }

    fn allowing(tools: Option<Vec<&str>>) -> settings::Settings {
        settings::Settings {
            target: Target::default(),
            tools: tools.map(|t| t.into_iter().map(String::from).collect()),
            org_name: None,
            update_notice: false,
            mode: settings::Mode::Locked,
        }
    }

    #[test]
    fn a_tool_with_no_models_is_greyed_not_turned_off() {
        let t = Target::default();
        let none = json!([]);
        for tool in TOOLS {
            assert!(no_models(tool, &none, &t).is_some_and(|m| m.contains("ITAR")), "{}", key(tool));
        }
        assert_eq!(no_models(Tool::Pi, &none, &t).as_deref(), Some("No ITAR models for Pi are available to this key."));
        assert!(turned_off(&allowing(None)) == [Tool::OpenCode, Tool::Cline, Tool::Factory, Tool::VsCode], "greyed tools keep their settings; OpenCode, Cline, Factory and VS Code are opt-in");
        let claude = json!([{ "id": "consus/claude-opus-5:itar" }]);
        assert_eq!(no_models(Tool::Desktop, &claude, &t), None);
        assert!(no_models(Tool::ChatGpt, &claude, &t).is_some(), "a Claude model is no use to ChatGPT");
    }

    #[test]
    fn no_model_list_greys_nothing() {
        for tool in TOOLS {
            assert_eq!(no_models(tool, &Value::Null, &Target::default()), None, "{}", key(tool));
        }
    }

    #[test]
    fn only_the_tools_left_out_are_turned_off() {
        assert!(turned_off(&allowing(None)) == [Tool::OpenCode, Tool::Cline, Tool::Factory, Tool::VsCode], "with no list, every tool but the opt-in ones");
        assert!(turned_off(&allowing(Some(TOOLS.map(key).to_vec()))).is_empty());
        let off: Vec<&str> = turned_off(&allowing(Some(vec!["code", "codex"]))).into_iter().map(key).collect();
        assert_eq!(off, ["desktop", "chatgpt", "pi", "opencode", "cline", "factory", "vscode"]);
    }

    #[test]
    fn turning_tools_off_removes_only_their_settings() {
        let home = std::env::temp_dir().join(format!("consus-launcher-turned-off-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        let catalog = home.join("chatgpt-models.json");
        let helper = home.join("helper");
        // With the org's label, so what it adds goes too.
        let t = Target { label: Some("ITAR Allowed, No CUI".into()), ..Target::default() };
        let models = json!([{ "id": "consus/claude-opus-5-5:itar" }, { "id": "consus/gpt-5.4:itar" }]);
        // On Windows Claude Desktop's config lives in %LOCALAPPDATA%, outside
        // the test's home, so the test leaves it alone there.
        let desktop = !cfg!(windows);
        let desktop_entry = home.join("Library/Application Support/Claude-3p/configLibrary");
        if desktop {
            config::write_claude_desktop(&home, &helper, &models, &t).unwrap();
        }
        chatgpt::write_config(&home, &models, &t, Some(&catalog), &helper).unwrap();
        fs::write(&catalog, "{}").unwrap();
        claude_code::write_settings(&home, &helper, &models, &t).unwrap();
        codex::write_config(&home, &models, None, &t, Some(&helper)).unwrap();
        pi::write_config(&home, &helper, &models, &t).unwrap();
        // The launcher's folder is the catalog's.
        let pi_label = pi::write_label_extension(&home, &t).unwrap().unwrap();
        assert!(opencode::write_config(&home, &home.join("no-lock"), &models, &t).unwrap());
        cline::write_config(&home, &models, &t).unwrap();
        factory::write_config(&home, &helper, &models, &t).unwrap();
        crate::vscode::write_config(&home, &models, &t).unwrap();
        let entries = || fs::read_dir(&desktop_entry).map_or(0, |d| d.filter(|e| e.as_ref().unwrap().file_name() != "_meta.json").count());
        let pi_models = || fs::read_to_string(home.join(".pi-consus-gateway/models.json")).unwrap();
        if desktop {
            assert_eq!(entries(), 1);
        }
        assert!(pi_models().contains("consus"));
        assert!(home.join(".cline-consus-gateway/data/settings/models.json").exists());

        for off in turned_off(&allowing(Some(vec!["code", "codex"]))) {
            if off != Tool::Desktop || desktop {
                remove_config(&home, &catalog, off).unwrap();
            }
        }
        assert_eq!(entries(), 0, "Claude Desktop's entry is gone");
        assert!(!home.join(".codex/config.toml").exists(), "ChatGPT's config held only the launcher's keys");
        assert!(!catalog.exists());
        assert!(!pi_models().contains("consus"));
        assert!(!pi_label.exists(), "Pi's label extension is gone");
        assert!(!home.join(".cline-consus-gateway/data/settings/models.json").exists(), "Cline's label entry is gone");
        let oc = fs::read_to_string(home.join(".opencode-consus-gateway/opencode.json")).unwrap();
        assert!(!oc.contains("\"consus\"") && !oc.contains("ITAR Allowed"), "OpenCode's provider is gone: {oc}");
        let cl = fs::read_to_string(home.join(".cline-consus-gateway/data/settings/providers.json")).unwrap();
        assert!(!cl.contains("openai-compatible"), "Cline's provider is gone: {cl}");
        let droid = fs::read_to_string(home.join(".factory-consus-gateway/.factory/settings.json")).unwrap();
        assert!(!droid.contains("custom:consus-"), "Factory's models are gone: {droid}");
        assert!(!home.join(".factory-consus-gateway/.factory/consus-org-settings.json").exists());
        let vsc = fs::read_to_string(home.join(".vscode-consus-gateway/data/User/chatLanguageModels.json")).unwrap();
        assert!(!vsc.contains("Consus Gateway"), "VS Code's group is gone: {vsc}");
        assert!(fs::read_to_string(home.join(".claude-consus-gateway/settings.json")).unwrap().contains("apiKeyHelper"));
        assert!(fs::read_to_string(home.join(".codex-consus-gateway/config.toml")).unwrap().contains("consus"));
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn every_key_helper_is_put_in_place_whatever_is_locked() {
        let dir = std::env::temp_dir().join(format!("consus-launcher-helpers-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        write_helpers_in(&dir).unwrap();
        #[cfg(unix)]
        let exe = config::this_binary().unwrap();
        for h in HELPERS {
            let path = helper_path(&dir, h);
            assert!(path.exists(), "{h} is missing");
            #[cfg(unix)]
            assert_eq!(fs::read_link(&path).unwrap(), exe, "{h} runs this binary");
        }
        // Again, as at every start: the links are simply replaced.
        write_helpers_in(&dir).unwrap();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn vs_code_is_never_found_quit_or_placed_by_name() {
        assert!(app_spec(Tool::VsCode).is_none(), "an AppSpec would let launch_app and terminate_children quit the user's VS Code");
        assert!(terminal_process(Tool::VsCode).is_none());
        let src = include_str!("tools/vscode.rs");
        let code = src.split("#[cfg(test)]").next().unwrap();
        for banned in ["running_pids", "pids_in", "ask_to_quit", "quit_and_wait", "osascript", "place_window", "com.microsoft.VSCode", "pgrep", "\"Code\""] {
            assert!(!code.contains(banned), "tools/vscode.rs must not use {banned}");
        }
        // Under the lock the launcher still writes VS Code's files: the
        // launch never asks whether the lock is there.
        for lock_check in ["org_policy", "vscode_policy", "managed_pref"] {
            assert!(!code.contains(lock_check), "VS Code's launch writes its files under a lock too; it must not consult {lock_check}");
        }
        assert!(include_str!("../../policy/launcher-policy.json").contains(VSCODE_LOCK_KEY), "the lock the portal renders sets the key the launcher looks for");
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn a_launcher_running_from_a_disk_image_or_a_translocated_copy_writes_no_helpers() {
        assert!(transient(Path::new("/Volumes/Consus Launcher/Consus Launcher.app/Contents/MacOS/consus-launcher")));
        assert!(transient(Path::new(
            "/private/var/folders/x/AppTranslocation/ABC/d/Consus Launcher.app/Contents/MacOS/consus-launcher"
        )));
        assert!(!transient(Path::new("/Applications/Consus Launcher.app/Contents/MacOS/consus-launcher")));
    }
}
