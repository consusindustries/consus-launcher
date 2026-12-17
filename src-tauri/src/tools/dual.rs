// Dual mode (macOS, `Mode` "dual" in settings.rs): Claude and ChatGPT open
// as Consus copies beside the person's own, which the launcher then never
// quits, places, counts, writes to or reads from.
//
// A copy is the installed app cloned unmodified (an APFS clone, or a plain
// copy where the volume has none) into the launcher's folder:
//   apps.noindex/<App>/<CDHash>/<App>.app
// one folder per version of the installed app, named by its code directory
// hash, so an update of the installed app makes a new folder and a copy
// that is running is never replaced. `.noindex` keeps the copies out of
// Spotlight. Before each start the copy's signature is checked against the
// vendor's identifier and team; a copy that fails is not opened. A version
// nothing runs from any more is deleted at the next start.
//
// Each copy runs with a home of its own, homes/<App>, so what macOS and the
// app keep under the home (logs, caches, data, sign-ins) is its own:
// - Claude: CFFIXED_USER_HOME, --user-data-dir (its gateway settings are
//   then read from that folder's "-3p" twin, which is config.rs's profile
//   folder for this home), and CLAUDE_CONFIG_DIR for its Code tab, which
//   otherwise writes the person's ~/.claude. HOME stays the person's, so
//   the commands its agent runs keep their git, SSH and shell settings.
// - ChatGPT: HOME too (it builds its log, work and import paths from HOME),
//   CODEX_HOME, CODEX_ELECTRON_USER_DATA_PATH and --user-data-dir, and
//   CODEX_SPARKLE_ENABLED=false, which turns its updater off for this
//   process only (never the shared preference, which would stop the
//   person's own updates).
// The home's Library/Keychains is a link to the person's own, made before
// the app first starts and checked at each start: without it macOS offers
// to reset a keychain it cannot find. The key helper itself runs in the
// person's home (keychain::from_moved_home).
//
// Checked 2026-12-17 with Claude 1.26832.0 and ChatGPT 26.930.61225: both
// copies opened beside the person's own and answered through the gateway.
// What stays shared is listed in SECURITY.md.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, SystemTime};

use super::terminal::{CLAUDE_SCRUB, CODEX_SCRUB};
use super::{app_spec, name, AppSpec, Tool, UID};

/// One app's copies and home in the launcher's folder.
pub(super) struct Copies {
    t: Tool,
    spec: AppSpec,
    /// The vendor's team, which every copy's signature must carry.
    team: &'static str,
    /// apps.noindex/<App>: a folder per version.
    pub versions: PathBuf,
    pub home: PathBuf,
}

impl Copies {
    /// Claude's and ChatGPT's; None for any other tool.
    pub fn of(config: &Path, t: Tool) -> Option<Copies> {
        let (folder, team) = match t {
            Tool::Desktop => ("Claude", "Q6L2SF6YDW"),
            Tool::ChatGpt => ("ChatGPT", "2DC432GLL2"),
            _ => return None,
        };
        Some(Copies {
            t,
            spec: app_spec(t)?,
            team,
            versions: config.join("apps.noindex").join(folder),
            home: config.join("homes").join(folder),
        })
    }

    /// The app's main program in a copy.
    pub fn exe(&self, bundle: &Path) -> PathBuf {
        bundle.join("Contents/MacOS").join(self.spec.exec)
    }

    /// The app's data folder in the copy's home, where it would be by
    /// default there.
    fn data_dir(&self) -> PathBuf {
        let folder = if self.t == Tool::ChatGpt { "Codex" } else { "Claude" };
        self.home.join("Library/Application Support").join(folder)
    }

    /// ChatGPT's CODEX_HOME in the copy's home.
    pub fn codex_home(&self) -> PathBuf {
        self.home.join(".codex")
    }

    /// Whether anything of a copy's runs: any program inside any version.
    pub fn running(&self, procs: &[(u32, PathBuf)]) -> bool {
        runs_under(procs, &self.versions)
    }

    /// The copies' main processes, of any version: the ones to quit.
    pub fn main_pids(&self, procs: &[(u32, PathBuf)]) -> Vec<u32> {
        let tail = Path::new(self.spec.app_name).join("Contents/MacOS").join(self.spec.exec);
        procs
            .iter()
            .filter(|(_, exe)| exe.strip_prefix(&self.versions).is_ok_and(|rest| rest.components().count() == 5 && rest.ends_with(&tail)))
            .map(|(pid, _)| *pid)
            .collect()
    }

    /// The copy of the installed app at `installed`, made if this version
    /// has none yet, and checked. Returns the copy's bundle.
    pub fn prepare(&self, installed: &Path) -> Result<PathBuf, String> {
        let app = name(self.t);
        let hash = cdhash(installed).map_err(|e| format!("The launcher could not read {app}'s version ({e}), so it did not open a Consus copy."))?;
        let dir = self.versions.join(&hash);
        let bundle = dir.join(self.spec.app_name);
        if !bundle.is_dir() {
            let made = self.make(installed, &hash, &dir);
            // A launch at the same moment may have made it first: theirs stands.
            if !bundle.is_dir() {
                made.map_err(|e| format!("The launcher could not make a Consus copy of {app} ({e})."))?;
            }
        }
        if let Err(e) = verify(&bundle, self.spec.bundle, self.team) {
            // Never opened. One nothing runs from goes, so the next start
            // makes it again from the installed app.
            if !runs_under(&processes(), &dir) {
                let _ = fs::remove_dir_all(&dir);
            }
            return Err(format!("The Consus copy of {app} did not pass its signature check ({e}), so it was not opened. Try again, and if this repeats, reinstall {app}."));
        }
        Ok(bundle)
    }

    /// Clones `installed` into a folder of its own, renamed into place
    /// whole, so a half-made copy never stands as a version.
    fn make(&self, installed: &Path, hash: &str, dir: &Path) -> Result<(), String> {
        let tmp = self.versions.join(format!(".{hash}.{}.partial", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).map_err(|e| format!("{}: {e}", tmp.display()))?;
        let made = clone_app(installed, &tmp.join(self.spec.app_name)).and_then(|_| fs::rename(&tmp, dir).map_err(|e| format!("{}: {e}", dir.display())));
        if made.is_err() {
            let _ = fs::remove_dir_all(&tmp);
        }
        made
    }

    /// Deletes every version but `keep` that nothing runs from, and what an
    /// interrupted copy left. One that cannot be deleted now is tried again
    /// at the next start.
    pub fn prune(&self, keep: &Path) {
        let procs = processes();
        let Ok(entries) = fs::read_dir(&self.versions) else {
            return;
        };
        for dir in entries.flatten().map(|e| e.path()) {
            if dir != keep && !runs_under(&procs, &dir) {
                let _ = fs::remove_dir_all(&dir);
            }
        }
    }

    /// The command that starts a copy, without the key: the copy's own home
    /// and data folders, and the launcher's own Claude and Codex variables
    /// scrubbed (ChatGPT's engine must not read another home or endpoint).
    pub fn command(&self, bundle: &Path) -> Command {
        let mut cmd = Command::new(self.exe(bundle));
        // The app's own output is not the launcher's to read or keep.
        cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        for (k, _) in std::env::vars_os() {
            let n = k.to_string_lossy();
            if CLAUDE_SCRUB.matches(&n) || (self.t == Tool::ChatGpt && CODEX_SCRUB.matches(&n)) {
                cmd.env_remove(k);
            }
        }
        let data = self.data_dir();
        cmd.env("CFFIXED_USER_HOME", &self.home);
        if self.t == Tool::ChatGpt {
            cmd.env("HOME", &self.home)
                .env("CODEX_HOME", self.codex_home())
                .env("CODEX_ELECTRON_USER_DATA_PATH", &data)
                .env("CODEX_SPARKLE_ENABLED", "false");
        } else {
            cmd.env("CLAUDE_CONFIG_DIR", self.home.join(".claude"));
        }
        cmd.arg(format!("--user-data-dir={}", data.display()));
        cmd
    }

    /// Where the launcher notes that the person's own app holds nothing the
    /// launcher wrote (tools.rs, leave_shared), so it is not looked at again.
    pub fn shared_clear(&self) -> PathBuf {
        self.home.with_extension("shared-clear")
    }
}

/// The home's Library/Keychains, a link to the person's own, made or put
/// right before every start. Something else in its place (made by an app
/// started without the link) is set aside, never deleted.
pub(super) fn ready_home(home: &Path, person: &Path) -> Result<(), String> {
    let theirs = person.join("Library/Keychains");
    let not_ready = |e: String| format!("The launcher could not prepare the Consus copy's folder ({e}), so it did not open it.");
    if !theirs.is_dir() {
        return Err(not_ready(format!("{} is missing", theirs.display())));
    }
    let lib = home.join("Library");
    fs::create_dir_all(&lib).map_err(|e| not_ready(format!("{}: {e}", lib.display())))?;
    let link = lib.join("Keychains");
    match fs::symlink_metadata(&link) {
        Ok(m) if m.file_type().is_symlink() && fs::read_link(&link).is_ok_and(|t| t == theirs) => return Ok(()),
        Ok(m) if m.file_type().is_symlink() => fs::remove_file(&link).map_err(|e| not_ready(e.to_string()))?,
        Ok(_) => {
            let secs = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs());
            fs::rename(&link, lib.join(format!("Keychains.set-aside-{secs}"))).map_err(|e| not_ready(e.to_string()))?;
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(not_ready(e.to_string())),
    }
    link_to(&theirs, &link).map_err(not_ready)?;
    if fs::read_link(&link).is_ok_and(|t| t == theirs) {
        Ok(())
    } else {
        Err(not_ready("its keychain link did not hold".into()))
    }
}

#[cfg(unix)]
fn link_to(target: &Path, link: &Path) -> Result<(), String> {
    std::os::unix::fs::symlink(target, link).map_err(|e| format!("{}: {e}", link.display()))
}

#[cfg(not(unix))]
fn link_to(_: &Path, _: &Path) -> Result<(), String> {
    Err("not available on this platform".into())
}

/// The files device management uses to set the app up for the whole Mac,
/// which every copy of the app reads whatever its home. Claude ignores its
/// own gateway settings when a profile for it is there at all (it would
/// open on IT's settings, or as the commercial app); Codex's requirements
/// and managed config apply to every Codex process of the user.
fn lock_files(t: Tool, user: Option<&str>) -> Vec<PathBuf> {
    let profiles = |domain: &str| {
        let managed = Path::new("/Library/Managed Preferences");
        let file = format!("{domain}.plist");
        let mut out = vec![managed.join(&file)];
        out.extend(user.map(|u| managed.join(u).join(&file)));
        out
    };
    match t {
        Tool::Desktop => profiles("com.anthropic.claudefordesktop"),
        Tool::ChatGpt => {
            let mut out = vec![PathBuf::from("/etc/codex/requirements.toml"), PathBuf::from("/etc/codex/managed_config.toml")];
            out.extend(profiles("com.openai.codex"));
            out
        }
        _ => Vec::new(),
    }
}

/// Whether IT set the app up for this whole Mac. Then the lock wins: no
/// copy is started, and the tile says why (locked_here).
pub(super) fn machine_lock(t: Tool) -> bool {
    lock_files(t, std::env::var("USER").ok().as_deref()).iter().any(|p| p.exists())
}

pub(super) fn locked_here(t: Tool) -> String {
    format!("Your IT team's settings for {} on this Mac apply to every copy of it, so the launcher does not open a Consus copy.", name(t))
}

/// This account's processes and the program each runs, from ps (its
/// `comm` is the program's full path for an app started by its path).
pub(super) fn processes() -> Vec<(u32, PathBuf)> {
    let mut ps = Command::new("ps");
    ps.arg("-x");
    if let Some(uid) = UID.as_deref() {
        ps.args(["-U", uid]);
    }
    ps.args(["-o", "pid=,comm="]).stdin(Stdio::null()).stderr(Stdio::null());
    ps.output().map(|o| parse_ps(&String::from_utf8_lossy(&o.stdout))).unwrap_or_default()
}

fn parse_ps(out: &str) -> Vec<(u32, PathBuf)> {
    out.lines()
        .filter_map(|l| {
            let (pid, comm) = l.trim().split_once(' ')?;
            Some((pid.parse().ok()?, PathBuf::from(comm.trim())))
        })
        .collect()
}

/// The pids running exactly `exe`.
pub(super) fn pids_at(procs: &[(u32, PathBuf)], exe: &Path) -> Vec<u32> {
    procs.iter().filter(|(_, p)| p == exe).map(|(pid, _)| *pid).collect()
}

fn runs_under(procs: &[(u32, PathBuf)], dir: &Path) -> bool {
    procs.iter().any(|(_, exe)| exe.starts_with(dir))
}

/// Asks each process to quit, as the launcher's VS Code is (SIGTERM), and
/// ends any still there after eight seconds. Whether all are gone.
pub(super) fn quit(pids: &[u32]) -> bool {
    let gone = |pids: &[u32]| pids.iter().all(|p| !super::alive(*p));
    for p in pids {
        let _ = Command::new("kill").args(["-TERM", &p.to_string()]).status();
    }
    for _ in 0..40 {
        if gone(pids) {
            return true;
        }
        thread::sleep(Duration::from_millis(200));
    }
    for p in pids.iter().filter(|p| super::alive(**p)) {
        let _ = Command::new("kill").args(["-KILL", &p.to_string()]).status();
    }
    thread::sleep(Duration::from_millis(300));
    gone(pids)
}

/// The installed app's code directory hash, which names its copy's folder.
fn cdhash(bundle: &Path) -> Result<String, String> {
    let out = Command::new("codesign").args(["-dv", "--verbose=4"]).arg(bundle).stdin(Stdio::null()).output().map_err(|e| e.to_string())?;
    // codesign writes the details to stderr.
    parse_cdhash(&String::from_utf8_lossy(&out.stderr)).ok_or_else(|| "it is not signed".to_string())
}

fn parse_cdhash(details: &str) -> Option<String> {
    details
        .lines()
        .find_map(|l| l.strip_prefix("CDHash="))
        .map(str::trim)
        .filter(|h| h.len() >= 40 && h.chars().all(|c| c.is_ascii_hexdigit()))
        .map(str::to_ascii_lowercase)
}

/// The vendor's identity, as codesign tests it: Apple's anchor, the app's
/// identifier, and the vendor's team in the signing certificate.
fn requirement(identifier: &str, team: &str) -> String {
    format!("=anchor apple generic and identifier \"{identifier}\" and certificate leaf[subject.OU] = \"{team}\"")
}

/// A strict, deep check of the whole copy against `requirement`.
fn verify(bundle: &Path, identifier: &str, team: &str) -> Result<(), String> {
    let out = Command::new("codesign")
        .args(["--verify", "--deep", "--strict", "-R", &requirement(identifier, team)])
        .arg(bundle)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        return Ok(());
    }
    let why = String::from_utf8_lossy(&out.stderr);
    Err(why.lines().last().unwrap_or("codesign refused it").trim().to_string())
}

/// `cp -c` clones on APFS (and copies in full across volumes); where it
/// fails outright, a plain copy. Links inside the bundle stay links.
fn clone_app(src: &Path, dst: &Path) -> Result<(), String> {
    let cp = |flags: &[&str]| {
        Command::new("/bin/cp").args(flags).arg(src).arg(dst).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
    };
    if cp(&["-c", "-R"]) {
        return Ok(());
    }
    let _ = fs::remove_dir_all(dst);
    if cp(&["-R"]) {
        return Ok(());
    }
    let _ = fs::remove_dir_all(dst);
    Err(format!("{} could not be copied", src.display()))
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    fn temp(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("consus-launcher-dual-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn copies(config: &Path, t: Tool) -> Copies {
        Copies::of(config, t).unwrap()
    }

    #[test]
    fn only_claude_and_chatgpt_have_copies() {
        let config = Path::new("/Users/x/Library/Application Support/io.consus.launcher");
        for t in super::super::TOOLS {
            assert_eq!(Copies::of(config, t).is_some(), matches!(t, Tool::Desktop | Tool::ChatGpt), "{}", super::super::key(t));
        }
        let c = copies(config, Tool::Desktop);
        assert_eq!(c.versions, config.join("apps.noindex/Claude"));
        assert_eq!(c.home, config.join("homes/Claude"));
        assert_eq!(c.shared_clear(), config.join("homes/Claude.shared-clear"));
        assert_eq!(copies(config, Tool::ChatGpt).codex_home(), config.join("homes/ChatGPT/.codex"));
        assert!(c.versions.components().any(|p| p.as_os_str().to_string_lossy().ends_with(".noindex")), "kept out of Spotlight");
    }

    #[test]
    fn each_copy_gets_its_own_home_and_data_folders() {
        let config = Path::new("/c");
        let args = |c: &Command| c.get_args().map(|a| a.to_string_lossy().into_owned()).collect::<Vec<_>>();
        let env = |c: &Command, k: &str| c.get_envs().find(|(n, _)| *n == k).and_then(|(_, v)| v.map(|v| v.to_string_lossy().into_owned()));

        let claude = copies(config, Tool::Desktop);
        let cmd = claude.command(Path::new("/c/apps.noindex/Claude/ab/Claude.app"));
        assert_eq!(cmd.get_program(), "/c/apps.noindex/Claude/ab/Claude.app/Contents/MacOS/Claude");
        assert_eq!(args(&cmd), ["--user-data-dir=/c/homes/Claude/Library/Application Support/Claude"], "gateway settings from config.rs's profile folder of this home");
        assert_eq!(env(&cmd, "CFFIXED_USER_HOME").as_deref(), Some("/c/homes/Claude"));
        assert_eq!(env(&cmd, "CLAUDE_CONFIG_DIR").as_deref(), Some("/c/homes/Claude/.claude"), "the Code tab never writes ~/.claude");
        assert!(cmd.get_envs().all(|(k, _)| k != "HOME"), "the agent's commands keep the person's git and SSH settings");
        assert_eq!(
            crate::config::profile_dir(&claude.home),
            Path::new("/c/homes/Claude/Library/Application Support/Claude-3p"),
            "the -3p twin of --user-data-dir is where config.rs writes"
        );

        let chatgpt = copies(config, Tool::ChatGpt);
        let cmd = chatgpt.command(Path::new("/c/apps.noindex/ChatGPT/cd/ChatGPT.app"));
        assert_eq!(cmd.get_program(), "/c/apps.noindex/ChatGPT/cd/ChatGPT.app/Contents/MacOS/ChatGPT");
        let data = "/c/homes/ChatGPT/Library/Application Support/Codex";
        assert_eq!(args(&cmd), [format!("--user-data-dir={data}")]);
        for (k, v) in [
            ("HOME", "/c/homes/ChatGPT"),
            ("CFFIXED_USER_HOME", "/c/homes/ChatGPT"),
            ("CODEX_HOME", "/c/homes/ChatGPT/.codex"),
            ("CODEX_ELECTRON_USER_DATA_PATH", data),
            ("CODEX_SPARKLE_ENABLED", "false"),
        ] {
            assert_eq!(env(&cmd, k).as_deref(), Some(v), "{k}");
        }
        assert!(env(&cmd, "CONSUS_API_KEY").is_none(), "the key is the launch's to add");
    }

    #[test]
    fn the_keychain_link_is_made_before_the_first_start_and_put_right_after() {
        let root = temp("keychains");
        let person = root.join("person");
        let home = root.join("homes/Claude");
        assert!(ready_home(&home, &person).is_err(), "no keychain folder to link to: nothing starts");
        fs::create_dir_all(person.join("Library/Keychains")).unwrap();
        let link = home.join("Library/Keychains");
        ready_home(&home, &person).unwrap();
        assert_eq!(fs::read_link(&link).unwrap(), person.join("Library/Keychains"));
        ready_home(&home, &person).unwrap();

        // A link elsewhere is replaced.
        fs::remove_file(&link).unwrap();
        link_to(&root, &link).unwrap();
        ready_home(&home, &person).unwrap();
        assert_eq!(fs::read_link(&link).unwrap(), person.join("Library/Keychains"));

        // A folder an app made there is set aside with what is in it.
        fs::remove_file(&link).unwrap();
        fs::create_dir_all(&link).unwrap();
        fs::write(link.join("login.keychain-db"), "x").unwrap();
        ready_home(&home, &person).unwrap();
        assert_eq!(fs::read_link(&link).unwrap(), person.join("Library/Keychains"));
        let aside: Vec<_> = fs::read_dir(home.join("Library")).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with("Keychains.set-aside-")).collect();
        assert_eq!(aside.len(), 1);
        assert!(home.join("Library").join(&aside[0]).join("login.keychain-db").exists());
        assert!(person.join("Library/Keychains").read_dir().unwrap().next().is_none(), "the person's folder is only linked to");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_machine_wide_lock_is_any_of_the_apps_managed_files() {
        let claude: Vec<String> = lock_files(Tool::Desktop, Some("x")).iter().map(|p| p.display().to_string()).collect();
        assert_eq!(claude, ["/Library/Managed Preferences/com.anthropic.claudefordesktop.plist", "/Library/Managed Preferences/x/com.anthropic.claudefordesktop.plist"]);
        let chatgpt: Vec<String> = lock_files(Tool::ChatGpt, None).iter().map(|p| p.display().to_string()).collect();
        assert_eq!(chatgpt, ["/etc/codex/requirements.toml", "/etc/codex/managed_config.toml", "/Library/Managed Preferences/com.openai.codex.plist"]);
        assert!(lock_files(Tool::Code, Some("x")).is_empty());
        let said = locked_here(Tool::ChatGpt);
        assert!(said.starts_with("Your IT team's settings for ChatGPT") && said.matches(". ").count() == 0 && said.ends_with('.'), "one plain sentence: {said}");
    }

    #[test]
    fn processes_are_matched_by_path_never_by_name() {
        let out = "  101 /Applications/Claude.app/Contents/MacOS/Claude\n\
                   202 /c/apps.noindex/Claude/ab12/Claude.app/Contents/MacOS/Claude\n\
                   203 /c/apps.noindex/Claude/ab12/Claude.app/Contents/Frameworks/Claude Helper.app/Contents/MacOS/Claude Helper\n\
                   204 /c/apps.noindex/Claude/old9/Claude.app/Contents/MacOS/Claude\n\
                   303 Claude\n\
                   bad line\n";
        let procs = parse_ps(out);
        assert_eq!(procs.len(), 5);
        assert_eq!(procs[2].1, Path::new("/c/apps.noindex/Claude/ab12/Claude.app/Contents/Frameworks/Claude Helper.app/Contents/MacOS/Claude Helper"), "spaces kept");
        let c = copies(Path::new("/c"), Tool::Desktop);
        assert_eq!(c.main_pids(&procs), [202, 204], "every version's app, none of its helpers, never the person's own or a bare name");
        assert_eq!(pids_at(&procs, Path::new("/c/apps.noindex/Claude/ab12/Claude.app/Contents/MacOS/Claude")), [202]);
        assert!(c.running(&procs));
        assert!(runs_under(&procs, Path::new("/c/apps.noindex/Claude/old9")));
        assert!(!runs_under(&procs, Path::new("/c/apps.noindex/Claude/zz")));
        let person_only = parse_ps("101 /Applications/Claude.app/Contents/MacOS/Claude\n303 Claude\n");
        assert!(!c.running(&person_only) && c.main_pids(&person_only).is_empty(), "the person's own app is not the launcher's");
    }

    #[test]
    fn old_versions_go_once_nothing_runs_from_them() {
        let config = temp("prune");
        let c = copies(&config, Tool::Desktop);
        for v in ["new", "old", ".old.1.partial"] {
            fs::create_dir_all(c.versions.join(v).join("Claude.app/Contents/MacOS")).unwrap();
        }
        // ps here lists only real processes, none of which run from these.
        c.prune(&c.versions.join("new"));
        let left: Vec<_> = fs::read_dir(&c.versions).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        assert_eq!(left, ["new"]);
        let _ = fs::remove_dir_all(&config);
    }

    #[test]
    fn the_cdhash_and_the_requirement_are_read_as_codesign_writes_them() {
        let details = "Executable=/Applications/Claude.app/Contents/MacOS/Claude\nIdentifier=com.anthropic.claudefordesktop\nCandidateCDHash sha256=46c9dd19820133245fdeae3588def881c0930ce0\nCDHash=46C9DD19820133245FDEAE3588DEF881C0930CE0\nTeamIdentifier=Q6L2SF6YDW\n";
        assert_eq!(parse_cdhash(details).as_deref(), Some("46c9dd19820133245fdeae3588def881c0930ce0"));
        assert_eq!(parse_cdhash("Executable=/x\ncode object is not signed at all\n"), None);
        assert_eq!(parse_cdhash("CDHash=../../etc\n"), None, "only a hash names a folder");
        assert_eq!(
            requirement("com.openai.codex", "2DC432GLL2"),
            "=anchor apple generic and identifier \"com.openai.codex\" and certificate leaf[subject.OU] = \"2DC432GLL2\""
        );
    }

    /// The whole copy step on a stand-in app: an unsigned bundle has no
    /// hash, so nothing is copied or opened.
    #[test]
    fn an_unsigned_app_is_never_copied() {
        let root = temp("unsigned");
        let installed = root.join("Claude.app");
        fs::create_dir_all(installed.join("Contents/MacOS")).unwrap();
        fs::write(installed.join("Contents/MacOS/Claude"), "#!/bin/sh\n").unwrap();
        let c = copies(&root.join("config"), Tool::Desktop);
        let e = c.prepare(&installed).unwrap_err();
        assert!(e.contains("could not read Claude's version"), "{e}");
        assert!(!c.versions.exists());
        let _ = fs::remove_dir_all(&root);
    }

    /// Against the real apps in /Applications: each is cloned into a temp
    /// folder, never started, and its copy passes the pinned check; a copy
    /// changed by one byte does not. Opt-in (it clones the apps):
    ///   cargo test -- --ignored copies_with_the_real_apps
    #[test]
    #[ignore]
    fn copies_with_the_real_apps() {
        for t in [Tool::Desktop, Tool::ChatGpt] {
            let installed = Path::new("/Applications").join(app_spec(t).unwrap().app_name);
            if !installed.is_dir() {
                eprintln!("SKIPPED {}: not installed", name(t));
                continue;
            }
            let root = temp(&format!("real-{}", super::super::key(t)));
            let c = copies(&root, t);
            let bundle = c.prepare(&installed).unwrap();
            assert!(bundle.starts_with(&c.versions));
            assert_eq!(c.prepare(&installed).unwrap(), bundle, "the same version is reused");
            let plist = bundle.join("Contents/Info.plist");
            let mut text = fs::read(&plist).unwrap();
            text.push(b'\n');
            fs::write(&plist, text).unwrap();
            assert!(c.prepare(&installed).is_err(), "a changed copy is not opened");
            assert!(!bundle.exists(), "and goes, so the next start makes it again");
            assert!(c.prepare(&installed).is_ok());
            let _ = fs::remove_dir_all(&root);
        }
    }
}
