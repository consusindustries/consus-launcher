// Starting Claude and ChatGPT so that each answers for itself (macOS).
//
// macOS gives every process a "responsible process", inherited from its
// parent: privacy prompts (TCC) name it, and its grants apply. Started with
// Command::spawn, Claude and ChatGPT (the Consus copies, and the person's
// own apps in locked mode) had the launcher as theirs: ChatGPT reaching its
// own helper app asked whether "Consus Launcher" may control it, and what
// the person allowed the launcher (Accessibility, Automation of System
// Events, to place windows) could reach the apps and the commands their
// agents run.
//
// So on macOS the app is started with posix_spawn and the spawn attribute
// that disclaims responsibility (responsibility_spawnattrs_setdisclaim), as
// Chromium, LLDB and Xcode's tools start theirs. The app is then responsible
// for itself, as when opened from the Finder, and so is everything it
// starts in turn (its helpers, ChatGPT's second process, its agents'
// commands), which inherit it from the app. The app is still the launcher's
// child: its pid, waiting and reaping, and closing it by pid are unchanged.
// The call is private to macOS, so it is looked up when first needed; where
// it is missing, or refuses, the app starts as before (Command::spawn).
//
// LaunchServices (NSWorkspace) would also make the app responsible for
// itself, but the app would not be the launcher's child (no pid to wait on
// or reap, no environment of the launcher's to scrub), and it hands a launch
// to a running app of the same bundle id unless told not to: for a Consus
// copy, that is the person's own app.
//
// What the command sets is kept: its program (a full path), arguments, and
// the variables it sets and removes, over the launcher's own environment,
// as Command does; the key goes in the environment, as before, never in the
// arguments. Its stdin, stdout and stderr are always /dev/null, here and in
// the fallback. Beyond those three, no descriptor of the launcher's reaches
// the app (POSIX_SPAWN_CLOEXEC_DEFAULT), and signals start at their defaults
// with none blocked. The working folder is the launcher's, as with Command;
// a command that sets one of its own is started by the fallback.

use std::io;
use std::process::{Child, Command, Stdio};

/// An app the launcher started: its pid, and waiting for it.
pub(super) struct Started(Inner);

enum Inner {
    Child(Child),
    /// Started by posix_spawn: the pid, and its exit code once reaped.
    #[cfg(target_os = "macos")]
    Own(u32, Option<Option<i32>>),
}

impl Started {
    pub fn id(&self) -> u32 {
        match &self.0 {
            Inner::Child(c) => c.id(),
            #[cfg(target_os = "macos")]
            Inner::Own(pid, _) => *pid,
        }
    }

    /// Waits for the app to exit and reaps it. Its exit code; None when a
    /// signal ended it.
    pub fn wait(&mut self) -> io::Result<Option<i32>> {
        match &mut self.0 {
            Inner::Child(c) => c.wait().map(|s| s.code()),
            #[cfg(target_os = "macos")]
            Inner::Own(pid, done) => {
                if let Some(code) = *done {
                    return Ok(code);
                }
                let code = mac::wait(*pid)?;
                *done = Some(code);
                Ok(code)
            }
        }
    }

    /// Whether it was started by posix_spawn, not the fallback.
    #[cfg(all(test, target_os = "macos"))]
    fn own(&self) -> bool {
        matches!(self.0, Inner::Own(..))
    }
}

/// Starts `cmd` with null stdio; on macOS responsible for itself where the
/// system allows (above).
pub(super) fn spawn(cmd: &mut Command) -> io::Result<Started> {
    #[cfg(target_os = "macos")]
    {
        spawn_with(cmd, *mac::DISCLAIM)
    }
    #[cfg(not(target_os = "macos"))]
    {
        fallback(cmd)
    }
}

fn fallback(cmd: &mut Command) -> io::Result<Started> {
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    cmd.spawn().map(|c| Started(Inner::Child(c)))
}

/// `spawn`, with the disclaim call given (None: as before), so the tests
/// can start a child both ways.
#[cfg(target_os = "macos")]
fn spawn_with(cmd: &mut Command, disclaim: Option<mac::Disclaim>) -> io::Result<Started> {
    match disclaim {
        Some(d) => match mac::spawn(cmd, d)? {
            Some(pid) => Ok(Started(Inner::Own(pid, None))),
            None => fallback(cmd),
        },
        None => fallback(cmd),
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use std::collections::BTreeMap;
    use std::ffi::{c_char, c_int, c_void, CStr, CString, OsStr, OsString};
    use std::io;
    use std::os::unix::ffi::OsStrExt as _;
    use std::path::Path;
    use std::process::Command;
    use std::ptr;
    use std::sync::LazyLock;

    /// `int responsibility_spawnattrs_setdisclaim(posix_spawnattr_t *, int)`
    pub type Disclaim = unsafe extern "C" fn(*mut libc::posix_spawnattr_t, c_int) -> c_int;

    /// Found once, by name, in what the launcher already has loaded.
    pub static DISCLAIM: LazyLock<Option<Disclaim>> = LazyLock::new(|| {
        // SAFETY: dlsym with RTLD_DEFAULT and a NUL-terminated name.
        let p = unsafe { libc::dlsym(libc::RTLD_DEFAULT, c"responsibility_spawnattrs_setdisclaim".as_ptr()) };
        // SAFETY: a non-null result is that function, whose signature is
        // Disclaim (as Chromium and LLDB declare it).
        (!p.is_null()).then(|| unsafe { std::mem::transmute::<*mut c_void, Disclaim>(p) })
    });

    struct Attr(libc::posix_spawnattr_t);
    impl Drop for Attr {
        fn drop(&mut self) {
            // SAFETY: initialized by posix_spawnattr_init.
            unsafe { libc::posix_spawnattr_destroy(&mut self.0) };
        }
    }

    struct Actions(libc::posix_spawn_file_actions_t);
    impl Drop for Actions {
        fn drop(&mut self) {
            // SAFETY: initialized by posix_spawn_file_actions_init.
            unsafe { libc::posix_spawn_file_actions_destroy(&mut self.0) };
        }
    }

    fn nz(r: c_int) -> io::Result<()> {
        if r == 0 {
            Ok(())
        } else {
            Err(io::Error::from_raw_os_error(r))
        }
    }

    fn c(s: &OsStr) -> io::Result<CString> {
        CString::new(s.as_bytes()).map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "a NUL byte in the command"))
    }

    /// The environment `cmd` gives its program: the launcher's own, with
    /// what `cmd` sets and removes.
    pub fn environment(cmd: &Command) -> BTreeMap<OsString, OsString> {
        let mut env: BTreeMap<OsString, OsString> = std::env::vars_os().collect();
        for (k, v) in cmd.get_envs() {
            match v {
                Some(v) => env.insert(k.to_owned(), v.to_owned()),
                None => env.remove(k),
            };
        }
        env
    }

    /// Starts `cmd` responsible for itself. Its pid; None when it is to be
    /// started the ordinary way instead (a program not given by its full
    /// path, a working folder of its own, or the disclaim refused).
    pub fn spawn(cmd: &Command, disclaim: Disclaim) -> io::Result<Option<u32>> {
        if !Path::new(cmd.get_program()).is_absolute() || cmd.get_current_dir().is_some() {
            return Ok(None);
        }
        let program = c(cmd.get_program())?;
        let mut args = vec![program.clone()];
        for a in cmd.get_args() {
            args.push(c(a)?);
        }
        let mut env = Vec::new();
        for (k, v) in environment(cmd) {
            let mut kv = k;
            kv.push("=");
            kv.push(v);
            env.push(c(&kv)?);
        }
        let argv: Vec<*mut c_char> = args.iter().map(|a| a.as_ptr().cast_mut()).chain([ptr::null_mut()]).collect();
        let envp: Vec<*mut c_char> = env.iter().map(|e| e.as_ptr().cast_mut()).chain([ptr::null_mut()]).collect();

        // SAFETY: every pointer passed below is to a live, initialized value
        // or NUL-terminated string owned above, alive until posix_spawn
        // returns; the attribute and actions are destroyed on drop.
        unsafe {
            let mut attr = Attr(ptr::null_mut());
            nz(libc::posix_spawnattr_init(&mut attr.0))?;
            let mut actions = Actions(ptr::null_mut());
            nz(libc::posix_spawn_file_actions_init(&mut actions.0))?;

            let null: &CStr = c"/dev/null";
            for (fd, flags) in [(0, libc::O_RDONLY), (1, libc::O_WRONLY), (2, libc::O_WRONLY)] {
                nz(libc::posix_spawn_file_actions_addopen(&mut actions.0, fd, null.as_ptr(), flags, 0))?;
            }
            let mut none: libc::sigset_t = 0;
            libc::sigemptyset(&mut none);
            nz(libc::posix_spawnattr_setsigmask(&mut attr.0, &none))?;
            let mut all: libc::sigset_t = 0;
            libc::sigfillset(&mut all);
            nz(libc::posix_spawnattr_setsigdefault(&mut attr.0, &all))?;
            let flags = libc::POSIX_SPAWN_CLOEXEC_DEFAULT | libc::POSIX_SPAWN_SETSIGDEF | libc::POSIX_SPAWN_SETSIGMASK;
            nz(libc::posix_spawnattr_setflags(&mut attr.0, flags as libc::c_short))?;
            if disclaim(&mut attr.0, 1) != 0 {
                return Ok(None);
            }

            let mut pid: libc::pid_t = 0;
            nz(libc::posix_spawn(&mut pid, program.as_ptr(), &actions.0, &attr.0, argv.as_ptr(), envp.as_ptr()))?;
            Ok(Some(pid as u32))
        }
    }

    /// waitpid for a child started here, through interruptions.
    pub fn wait(pid: u32) -> io::Result<Option<i32>> {
        let mut status: c_int = 0;
        loop {
            // SAFETY: a plain call with a valid out pointer.
            let r = unsafe { libc::waitpid(pid as libc::pid_t, &mut status, 0) };
            if r == pid as libc::pid_t {
                break;
            }
            let e = io::Error::last_os_error();
            if e.raw_os_error() != Some(libc::EINTR) {
                return Err(e);
            }
        }
        Ok(libc::WIFEXITED(status).then(|| libc::WEXITSTATUS(status)))
    }

    /// The pid macOS holds responsible for `pid`, by the private call TCC's
    /// own tools use. None where it is missing.
    #[cfg(test)]
    pub fn responsible_for(pid: u32) -> Option<u32> {
        type Get = unsafe extern "C" fn(libc::pid_t) -> libc::pid_t;
        // SAFETY: as DISCLAIM.
        let p = unsafe { libc::dlsym(libc::RTLD_DEFAULT, c"responsibility_get_pid_responsible_for_pid".as_ptr()) };
        if p.is_null() {
            return None;
        }
        // SAFETY: that function's signature is Get.
        let get = unsafe { std::mem::transmute::<*mut c_void, Get>(p) };
        // SAFETY: a plain call.
        let r = unsafe { get(pid as libc::pid_t) };
        (r > 0).then_some(r as u32)
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;
    use std::ffi::OsStr;
    use std::thread;
    use std::time::{Duration, Instant};

    fn alive(pid: u32) -> bool {
        // SAFETY: signal 0 only checks the pid.
        unsafe { libc::kill(pid as libc::pid_t, 0) == 0 }
    }

    fn end(started: &mut Started) -> Option<i32> {
        // SAFETY: a child of this test, not yet reaped.
        unsafe { libc::kill(started.id() as libc::pid_t, libc::SIGTERM) };
        started.wait().unwrap()
    }

    #[test]
    fn the_disclaim_call_is_there_on_this_mac() {
        assert!(mac::DISCLAIM.is_some(), "responsibility_spawnattrs_setdisclaim not found: apps would start as the launcher's");
        assert!(mac::responsible_for(std::process::id()).is_some());
    }

    /// The point of it all: a child started here is responsible for
    /// itself, and one started the old way is the test's.
    #[test]
    fn a_child_answers_for_itself_and_is_still_waited_on_and_reaped() {
        let ours = mac::responsible_for(std::process::id()).unwrap();

        let mut own = spawn(Command::new("/bin/sleep").arg("30")).unwrap();
        assert!(own.own(), "started by posix_spawn, not the fallback");
        let pid = own.id();
        assert_eq!(mac::responsible_for(pid), Some(pid), "responsible for itself");
        let ps = Command::new("ps").args(["-o", "ppid=", "-p", &pid.to_string()]).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&ps.stdout).trim(), std::process::id().to_string(), "still the launcher's child");
        assert!(alive(pid));

        let mut old = spawn_with(Command::new("/bin/sleep").arg("30"), None).unwrap();
        assert!(!old.own());
        assert_eq!(mac::responsible_for(old.id()), Some(ours), "the old way: whoever is responsible for the launcher");
        assert_ne!(ours, pid);

        assert_eq!(end(&mut own), None, "ended by a signal");
        assert!(!alive(pid), "reaped, not left a zombie");
        assert_eq!(own.wait().unwrap(), None, "a second wait answers the same");
        end(&mut old);
    }

    /// The grandchildren of an app started here answer to the app, never to
    /// the launcher: ChatGPT's second process and the agents' commands.
    #[test]
    fn what_the_app_starts_answers_to_the_app() {
        let dir = std::env::temp_dir().join(format!("consus-launcher-spawn-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let out = dir.join("grandchild");
        let script = format!("/bin/sleep 30 & echo $! > '{}'; wait", out.display());
        let mut app = spawn(Command::new("/bin/sh").args(["-c", &script])).unwrap();
        let start = Instant::now();
        let grandchild = loop {
            if let Some(pid) = std::fs::read_to_string(&out).ok().and_then(|s| s.trim().parse::<u32>().ok()) {
                break pid;
            }
            assert!(start.elapsed() < Duration::from_secs(10), "no grandchild");
            thread::sleep(Duration::from_millis(50));
        };
        assert_eq!(mac::responsible_for(grandchild), Some(app.id()));
        // SAFETY: the grandchild's pid, read just now.
        unsafe { libc::kill(grandchild as libc::pid_t, libc::SIGTERM) };
        assert_eq!(app.wait().unwrap(), Some(0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What Command::spawn gave the app, the app still gets: its arguments
    /// as given, the variables set and removed, /dev/null for stdio, and no
    /// other descriptor of the launcher's.
    #[test]
    fn the_command_is_kept_and_nothing_else_leaks() {
        // A descriptor without close-on-exec, which a plain exec would pass on.
        let file = std::fs::File::open("/dev/zero").unwrap();
        // SAFETY: dup of a descriptor this test holds open.
        let open = unsafe { libc::dup(std::os::fd::AsRawFd::as_raw_fd(&file)) };
        assert!(open > 2);
        let check = "if read x; then exit 3; fi;\
                     [ -e /dev/fd/$1 ] && exit 4;\
                     [ -n \"${HOME+set}\" ] && exit 5;\
                     [ \"$SET\" = \"two words\" ] || exit 6;\
                     [ \"$2\" = \"an arg\" ] || exit 7;\
                     [ -n \"$PATH\" ] || exit 8;\
                     echo to-null; echo to-null >&2; exit 0";
        let mut cmd = Command::new("/bin/sh");
        cmd.args(["-c", check, "sh", &open.to_string(), "an arg"]).env("SET", "two words").env_remove("HOME");
        let mut own = spawn(&mut cmd).unwrap();
        assert!(own.own());
        assert_eq!(own.wait().unwrap(), Some(0), "3 stdin, 4 descriptor leaked, 5 HOME kept, 6 SET lost, 7 args, 8 PATH lost");
        // The check has teeth: Command::spawn passes that descriptor on.
        let mut old = spawn_with(&mut cmd, None).unwrap();
        assert_eq!(old.wait().unwrap(), Some(4));
        // SAFETY: the dup above.
        unsafe { libc::close(open) };

        let env = mac::environment(&cmd);
        assert!(!env.contains_key(OsStr::new("HOME")));
        assert_eq!(env.get(OsStr::new("SET")).map(|v| v.to_string_lossy().into_owned()).as_deref(), Some("two words"));
    }

    /// The key travels in the environment only: what ps shows of the
    /// process, its arguments, never has it.
    #[test]
    fn a_variable_never_shows_in_the_arguments() {
        let secret = format!("not-a-key-{}", std::process::id());
        let mut own = spawn(Command::new("/bin/sleep").arg("30").env("CONSUS_API_KEY", &secret)).unwrap();
        let ps = Command::new("ps").args(["-o", "args=", "-p", &own.id().to_string()]).output().unwrap();
        let args = String::from_utf8_lossy(&ps.stdout);
        assert_eq!(args.trim(), "/bin/sleep 30");
        end(&mut own);
    }

    /// Both ways the launcher opens Claude and ChatGPT go through here.
    #[test]
    fn the_desktop_apps_are_started_here() {
        let src = include_str!("../tools.rs");
        for f in ["fn launch_app(", "fn launch_copy("] {
            let body = src.split(f).nth(1).and_then(|rest| rest.split("\n}\n").next()).unwrap();
            assert!(body.contains("spawn::spawn(&mut cmd)"), "{f} starts its app with spawn::spawn");
            assert!(!body.contains(".spawn()"), "{f} must not use Command::spawn");
        }
    }

    /// Anything spawn cannot carry over goes the old way, never lost.
    #[test]
    fn a_relative_program_or_a_working_folder_falls_back() {
        let mut rel = spawn(&mut Command::new("true")).unwrap();
        assert!(!rel.own());
        assert_eq!(rel.wait().unwrap(), Some(0));
        let mut cwd = spawn(Command::new("/usr/bin/true").current_dir("/")).unwrap();
        assert!(!cwd.own());
        assert_eq!(cwd.wait().unwrap(), Some(0));
        let e = spawn(&mut Command::new("/nonexistent/app")).err().unwrap();
        assert_eq!(e.kind(), io::ErrorKind::NotFound, "{e}");
    }
}
