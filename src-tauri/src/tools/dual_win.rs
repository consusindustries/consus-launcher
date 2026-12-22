// Dual mode on Windows: Claude and ChatGPT open as Consus copies
// beside the person's own, as tools/dual.rs does on macOS.
//
// Unlike macOS there is no copy of the app. ChatGPT is a Store package, and
// Claude can be one or an ordinary install; Windows will not let anyone copy
// a Store package out and run it, so the Consus copy is the installed app
// started a second time with homes of its own:
// - Claude: --user-data-dir, and LOCALAPPDATA and APPDATA pointed into the
//   copy's home. Claude's code (read 2026-12-18 in Claude 19.9903.1 for
//   macOS, which carries the win32 branch) reads its gateway settings from
//   %LOCALAPPDATA%\Claude-3p on Windows; whether the data folder holds once
//   gateway mode moves it, and what redirecting APPDATA does to the tools
//   its agent runs, is still to check on Windows.
//   CLAUDE_CONFIG_DIR keeps its Code tab out of the person's ~/.claude.
//   USERPROFILE stays the person's, so the commands its agent runs keep
//   their git and SSH settings.
// - ChatGPT: CODEX_HOME, CODEX_ELECTRON_USER_DATA_PATH and --user-data-dir
//   (its APPDATA and LOCALAPPDATA stay the person's),
//   started inside its package (it stops without package identity, and
//   package activation passes no environment), through a small .cmd file
//   that sets the variables and starts the app.
//
// The homes are outside AppData (%USERPROFILE%\.consus-launcher\homes),
// because Windows redirects a Store app's writes under AppData into the
// package's own private copy.
//
// The person's app and the copy run the same program from the same folder,
// so a process is the copy's only when its command line carries a
// --user-data-dir inside the copy's home, or a process the copy started.
// Nothing here finds, quits or counts a process any other way.
//
// Run on Windows 11 (ARM64) on 2026-12-21: both copies open beside the
// person's own apps, and sign out closes only the copies. Claude there was
// the ordinary install; its Store package has not been run this way.

// Built everywhere so its tests run on macOS; used only by Windows builds.
#![cfg_attr(not(windows), allow(dead_code))]

use std::path::{Path, PathBuf};

use super::Tool;

/// One app's Consus home on Windows.
pub(super) struct WinCopy {
    pub t: Tool,
    pub home: PathBuf,
}

impl WinCopy {
    /// Claude's and ChatGPT's, under `person` (the person's own folder);
    /// None for any other tool.
    pub fn of(person: &Path, t: Tool) -> Option<WinCopy> {
        let folder = match t {
            Tool::Desktop => "Claude",
            Tool::ChatGpt => "ChatGPT",
            _ => return None,
        };
        Some(WinCopy { t, home: person.join(".consus-launcher").join("homes").join(folder) })
    }

    /// The copy's %LOCALAPPDATA%.
    pub fn local(&self) -> PathBuf {
        self.home.join("AppData").join("Local")
    }

    /// The copy's %APPDATA%.
    pub fn roaming(&self) -> PathBuf {
        self.home.join("AppData").join("Roaming")
    }

    /// The app's data folder, which its one-copy lock is keyed on.
    pub fn data_dir(&self) -> PathBuf {
        match self.t {
            Tool::ChatGpt => self.roaming().join("Codex"),
            _ => self.roaming().join("Claude"),
        }
    }

    /// ChatGPT's CODEX_HOME.
    pub fn codex_home(&self) -> PathBuf {
        self.home.join(".codex")
    }

    /// The argument that starts the copy, and finds it again.
    pub fn data_arg(&self) -> String {
        format!("--user-data-dir={}", self.data_dir().display())
    }

    /// The variables the copy starts with. Claude's LOCALAPPDATA is where
    /// it reads its gateway settings, and APPDATA its second place for
    /// them; ChatGPT needs neither, so its agent's tools keep the person's.
    pub fn env(&self) -> Vec<(&'static str, PathBuf)> {
        match self.t {
            Tool::ChatGpt => vec![("CODEX_HOME", self.codex_home()), ("CODEX_ELECTRON_USER_DATA_PATH", self.data_dir())],
            _ => vec![("LOCALAPPDATA", self.local()), ("APPDATA", self.roaming()), ("CLAUDE_CONFIG_DIR", self.home.join(".claude"))],
        }
    }

    /// Whether a process's command line is the copy's: its --user-data-dir
    /// is the copy's home or inside it, quoted or not, in any letter case
    /// (Windows paths ignore it). Inside, not equal: Claude may move its
    /// data folder within LOCALAPPDATA once it is in gateway mode.
    pub fn is_ours(&self, command_line: &str) -> bool {
        let line = command_line.to_lowercase();
        let home = self.home.display().to_string().to_lowercase().replace('/', "\\");
        line.split("--user-data-dir=").skip(1).any(|rest| {
            let rest = rest.trim_start_matches('"');
            let end = rest.find('"').or_else(|| rest.find(" --")).unwrap_or(rest.len());
            let dir = rest[..end].trim_end().replace('/', "\\");
            dir == home || dir.starts_with(&format!("{home}\\"))
        })
    }

    /// The .cmd file that starts ChatGPT's copy inside its package: the
    /// variables, then the app with its data folder. Every value is a path
    /// the launcher made; one with a character cmd.exe would read as more
    /// than text is refused rather than escaped.
    pub fn wrapper(&self, exe: &Path) -> Result<String, String> {
        let mut lines = vec!["@echo off".to_string()];
        for (k, v) in self.env() {
            lines.push(format!("set \"{k}={}\"", plain(&v)?));
        }
        lines.push(format!("start \"\" /b \"{}\" \"--user-data-dir={}\"", plain(exe)?, plain(&self.data_dir())?));
        Ok(lines.join("\r\n") + "\r\n")
    }
}

/// A path as text, if it holds nothing cmd.exe treats as other than text.
fn plain(p: &Path) -> Result<String, String> {
    let s = p.display().to_string();
    if s.chars().any(|c| matches!(c, '"' | '%' | '^' | '&' | '|' | '<' | '>' | '!' | '\r' | '\n')) {
        return Err(format!("The folder {s} has a character the launcher does not pass to Windows' command line, so it did not open a Consus copy."));
    }
    Ok(s)
}

/// The PowerShell that runs `wrapper` inside a Store package, so the app
/// keeps its package identity, and the variables the wrapper sets reach it.
pub(super) fn in_package(family: &str, wrapper: &Path) -> Result<String, String> {
    let w = plain(wrapper)?;
    if family.chars().any(|c| !(c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))) {
        return Err(format!("{family} is not a Store package name."));
    }
    let w = w.replace('\'', "''");
    Ok(format!(
        "Invoke-CommandInDesktopPackage -PackageFamilyName '{family}' -AppId 'App' -Command \"$env:SystemRoot\\System32\\cmd.exe\" -Args '/d /c \"{w}\"' -PreventBreakaway"
    ))
}

/// A Store package's family name from its install folder,
/// <name>_<version>_<arch>__<publisher id>.
pub(super) fn family_of(dir: &Path) -> Option<String> {
    let folder = dir.file_name()?.to_str()?;
    let (head, publisher) = folder.rsplit_once("__")?;
    Some(format!("{}_{publisher}", head.split('_').next()?))
}

/// The pids of `rows` (pid, parent, command line) that are the copy's:
/// those carrying its data folder, and every process they started (ChatGPT's
/// codex.exe, a helper that carries no such argument).
pub(super) fn copy_pids(c: &WinCopy, rows: &[(u32, u32, String)]) -> Vec<u32> {
    let mut ours: Vec<u32> = rows.iter().filter(|(_, _, line)| c.is_ours(line)).map(|(pid, _, _)| *pid).collect();
    loop {
        let more: Vec<u32> = rows.iter().filter(|(pid, parent, _)| ours.contains(parent) && !ours.contains(pid)).map(|(pid, _, _)| *pid).collect();
        if more.is_empty() {
            return ours;
        }
        ours.extend(more);
    }
}

/// Whether the person's own app runs: a process of the app that is not the
/// copy's.
pub(super) fn own_running(c: &WinCopy, rows: &[(u32, u32, String)]) -> bool {
    let ours = copy_pids(c, rows);
    rows.iter().any(|(pid, _, _)| !ours.contains(pid))
}

/// Codex's files for the whole machine, which every ChatGPT process of the
/// user reads whatever its CODEX_HOME (the Windows twins of dual.rs's
/// /etc/codex files). Claude's is a registry policy (win::claude_desktop_policy).
pub(super) fn chatgpt_lock_files(program_data: &Path) -> [PathBuf; 2] {
    let dir = program_data.join("OpenAI").join("Codex");
    [dir.join("requirements.toml"), dir.join("managed_config.toml")]
}

/// The PowerShell that lists the processes running from the app's install
/// folder as `pid<TAB>parent<TAB>command line`, one per line; copy_pids
/// then keeps the copy's, and the rest are the person's own.
pub(super) fn rows_script(dir: &Path) -> String {
    let d = dir.display().to_string().replace('\'', "''");
    format!(
        "Get-CimInstance Win32_Process | Where-Object {{ $_.ExecutablePath -and $_.ExecutablePath.StartsWith('{d}', [StringComparison]::OrdinalIgnoreCase) }} | ForEach-Object {{ \"$($_.ProcessId)`t$($_.ParentProcessId)`t$($_.CommandLine)\" }}"
    )
}

/// Rows from rows_script's output: (pid, parent, command line).
pub(super) fn parse_rows(out: &str) -> Vec<(u32, u32, String)> {
    out.lines()
        .filter_map(|l| {
            let mut it = l.splitn(3, '\t');
            Some((it.next()?.trim().parse().ok()?, it.next()?.trim().parse().ok()?, it.next().unwrap_or("").trim().to_string()))
        })
        .collect()
}

/// The copy's main process: the copy's one that no other of the copy's
/// started.
pub(super) fn main_pid(c: &WinCopy, rows: &[(u32, u32, String)]) -> Option<u32> {
    let ours = copy_pids(c, rows);
    rows.iter().find(|(pid, parent, _)| ours.contains(pid) && !ours.contains(parent)).map(|(pid, _, _)| *pid)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn copy(t: Tool) -> WinCopy {
        WinCopy::of(Path::new("C:\\Users\\pat"), t).unwrap()
    }

    #[test]
    fn only_claude_and_chatgpt_have_copies() {
        for t in super::super::TOOLS {
            assert_eq!(WinCopy::of(Path::new("/u"), t).is_some(), matches!(t, Tool::Desktop | Tool::ChatGpt));
        }
    }

    #[test]
    fn homes_sit_outside_appdata() {
        for t in [Tool::Desktop, Tool::ChatGpt] {
            let c = WinCopy::of(Path::new("/u"), t).unwrap();
            assert!(c.home.starts_with("/u/.consus-launcher/homes"));
            assert!(!c.home.components().any(|p| p.as_os_str().eq_ignore_ascii_case("AppData")), "Store apps' AppData writes are redirected");
        }
    }

    #[test]
    fn claude_reads_its_gateway_settings_from_its_own_local_appdata() {
        let c = WinCopy::of(Path::new("/u"), Tool::Desktop).unwrap();
        let env = c.env();
        let get = |k: &str| env.iter().find(|(n, _)| *n == k).map(|(_, v)| v.clone());
        assert_eq!(get("LOCALAPPDATA"), Some(c.local()));
        let chatgpt = WinCopy::of(Path::new("/u"), Tool::ChatGpt).unwrap().env();
        assert!(chatgpt.iter().all(|(k, _)| *k != "APPDATA" && *k != "LOCALAPPDATA"), "ChatGPT's agent keeps the person's");
        assert_eq!(get("APPDATA"), Some(c.roaming()));
        assert_eq!(get("CLAUDE_CONFIG_DIR"), Some(c.home.join(".claude")));
        assert!(get("USERPROFILE").is_none() && get("HOME").is_none(), "the agent keeps the person's git and SSH settings");
        assert!(get("CODEX_HOME").is_none());
    }

    #[test]
    fn chatgpt_gets_its_own_codex_home() {
        let c = WinCopy::of(Path::new("/u"), Tool::ChatGpt).unwrap();
        let env = c.env();
        let get = |k: &str| env.iter().find(|(n, _)| *n == k).map(|(_, v)| v.clone());
        assert_eq!(get("CODEX_HOME"), Some(Path::new("/u/.consus-launcher/homes/ChatGPT/.codex").to_path_buf()));
        assert_eq!(get("CODEX_ELECTRON_USER_DATA_PATH"), Some(c.data_dir()));
    }

    #[test]
    fn a_process_is_the_copys_only_with_the_copys_data_folder() {
        let c = copy(Tool::Desktop);
        let dir = c.data_dir().display().to_string();
        assert!(c.is_ours(&format!("\"C:\\Program Files\\WindowsApps\\Claude_1_x64__abc\\app\\Claude.exe\" --user-data-dir={dir}")));
        assert!(c.is_ours(&format!("Claude.exe \"--user-data-dir={dir}\" --type=renderer")));
        assert!(c.is_ours(&format!("claude.exe --USER-DATA-DIR={}", dir.to_uppercase())), "Windows paths ignore case");
        assert!(!c.is_ours("\"C:\\Program Files\\WindowsApps\\Claude_1_x64__abc\\app\\Claude.exe\""), "the person's own");
        assert!(!c.is_ours(&format!("Claude.exe --user-data-dir={}", copy(Tool::ChatGpt).data_dir().display())));
        let out = format!("1\t0\tClaude.exe\r\n2\t1\tClaude.exe --user-data-dir={dir}\r\n3\t2\tClaude.exe --type=gpu --user-data-dir={dir}\r\nnot a row\r\n");
        let rows = parse_rows(&out);
        assert_eq!(rows.len(), 3);
        assert_eq!(copy_pids(&c, &rows), [2, 3]);
        assert_eq!(main_pid(&c, &rows), Some(2), "its parent is the person's, not the copy's");
        assert_eq!(main_pid(&c, &rows[..1]), None, "only the person's is open");
        assert!(own_running(&c, &rows));
        assert!(!own_running(&c, &rows[1..]), "only the copy");
        let moved = format!("{}", c.home.join("AppData").join("Local").join("Claude-3p").display());
        let child = vec![(7, 1, format!("Claude.exe --user-data-dir=\"{moved}\" --type=renderer")), (8, 7, "codex.exe app-server".to_string())];
        assert_eq!(copy_pids(&c, &child), [7, 8], "a data folder moved inside the home, and what the copy started");
        assert!(!c.is_ours(&format!("Claude.exe --user-data-dir={}2\\x", c.home.display())), "a sibling home is not this one");
        assert!(rows_script(Path::new("C:/Apps/O'Brien")).contains("StartsWith('C:/Apps/O''Brien'"), "PowerShell quote doubled");
    }

    #[test]
    fn the_wrapper_sets_the_variables_then_starts_the_app() {
        let c = copy(Tool::ChatGpt);
        let w = c.wrapper(Path::new("C:\\Program Files\\WindowsApps\\OpenAI.Codex_26_x64__2p2nqsd0c76g0\\app\\ChatGPT.exe")).unwrap();
        let lines: Vec<&str> = w.lines().collect();
        assert_eq!(lines[0], "@echo off");
        assert!(lines.contains(&format!("set \"CODEX_HOME={}\"", c.codex_home().display()).as_str()));
        assert!(lines.last().unwrap().starts_with("start \"\" /b \"C:\\Program Files\\WindowsApps\\OpenAI.Codex_26_x64__2p2nqsd0c76g0\\app\\ChatGPT.exe\" \"--user-data-dir="));
        assert!(w.ends_with("\r\n"));
    }

    #[test]
    fn nothing_cmd_would_read_as_a_command_reaches_it() {
        let c = WinCopy::of(Path::new("C:\\Users\\a&b"), Tool::ChatGpt).unwrap();
        assert!(c.wrapper(Path::new("C:\\x.exe")).is_err());
        for bad in ["C:\\Users\\%PATH%", "C:\\Users\\a\"b", "C:\\Users\\a^b", "C:\\Users\\a!b"] {
            assert!(WinCopy::of(Path::new(bad), Tool::ChatGpt).unwrap().wrapper(Path::new("C:\\x.exe")).is_err(), "{bad}");
        }
        assert!(in_package("OpenAI.Codex_2p2nqsd0c76g0", Path::new("C:\\w\\a'b.cmd")).unwrap().contains("a''b.cmd"), "PowerShell quote doubled");
        assert!(in_package("x'; rm -r C:\\", Path::new("C:\\w.cmd")).is_err());
    }

    #[test]
    fn chatgpts_machine_files_match_the_policy_document() {
        let [req, managed] = chatgpt_lock_files(Path::new("C:\\ProgramData"));
        assert_eq!(req, Path::new("C:\\ProgramData").join("OpenAI").join("Codex").join("requirements.toml"));
        assert!(managed.ends_with("managed_config.toml"));
        let doc = include_str!("../../../policy/launcher-policy.json");
        assert!(doc.contains("C:\\\\ProgramData\\\\OpenAI\\\\Codex\\\\requirements.toml"), "the path the portal's lock script writes");
    }

    #[test]
    fn the_package_family_comes_from_its_folder() {
        assert_eq!(family_of(&Path::new("WindowsApps").join("OpenAI.Codex_26.1123.0.0_x64__2p2nqsd0c76g0")).as_deref(), Some("OpenAI.Codex_2p2nqsd0c76g0"));
        assert_eq!(family_of(&Path::new("x").join("NotAPackage")), None);
    }
}
