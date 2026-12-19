//! The folder the app in front works in, which says whose vocabulary a
//! dictation is heard with (`project`): the folder of the document its
//! window shows, as an editor's file or a terminal's directory, or, in
//! Herdr, the directory of the terminal with focus.
//!
//! A window names its document to Accessibility as a `file:` URL
//! (`AXDocument`): Terminal, Ghostty and iTerm2 name the shell's
//! directory, and an editor the file open. Herdr names none, so it is
//! asked: its app says which pane has focus (`status`) and which terminal
//! that is (`ls`), and its core where that terminal's program works
//! (`hc get`). Each is a command that answers the window or the core on
//! this machine over a local socket, in about 5 ms; `hc ls` is never run,
//! as it asks every machine, over SSH. A terminal on another machine has
//! no folder here.
//!
//! callbox holds the user's grants, the microphone's and Accessibility's,
//! and a program it runs has them too. So it runs Herdr's two commands
//! only where each is Herdr's own: on a Mac, code signed by Herdr's
//! developer and whole on disk (`signed`), checked once for each build
//! of each.
//!
//! All of it is local and has a deadline: `within` gives up after
//! `BUDGET`, whatever the lookup waits on, and a dictation is then heard
//! with the user's vocabulary alone. Herdr answers in 10 to 25 ms, as
//! `examples/folder_probe.rs` measures it; a window's document is two
//! calls to Accessibility.

use std::ffi::OsStr;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

/// The longest a dictation waits to learn the folder in front.
pub const BUDGET: Duration = Duration::from_millis(150);

/// What is in front: the app, by its executable, and the document its
/// focused window names, if it names one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Front {
    pub app: PathBuf,
    pub document: Option<String>,
}

/// What `lookup` finds, if it does within `budget`; it runs on a thread of
/// its own, left to end by itself where it has not by then.
pub fn within(
    budget: Duration,
    lookup: impl FnOnce() -> Option<PathBuf> + Send + 'static,
) -> Option<PathBuf> {
    let (found, answer) = channel();
    std::thread::Builder::new()
        .name("listen-focus".into())
        .spawn(move || {
            let _ = found.send(lookup());
        })
        .ok()?;
    answer.recv_timeout(budget).ok().flatten()
}

/// Whether a program is whose it looks to be, and so may be run.
pub type Trusted<'a> = &'a dyn Fn(&Path) -> bool;

/// The folder `front` works in, asked for until `deadline` at most: in
/// Herdr the focused terminal's, with `home` the user's home directory,
/// where Herdr's core is, each of Herdr's commands run only if `trusted`;
/// else the folder of the document in front.
pub fn folder(front: &Front, home: &Path, trusted: Trusted, deadline: Instant) -> Option<PathBuf> {
    if herdr::is(&front.app) {
        return herdr::folder(&front.app, &herdr::core(home), trusted, deadline);
    }
    folder_of(&file_url(front.document.as_deref()?)?)
}

/// The path a `file:` URL names, as a window names its document: on this
/// machine, absolute, its `%` escapes read as UTF-8. A plain absolute path
/// is itself. `None` for any other URL.
pub fn file_url(url: &str) -> Option<PathBuf> {
    let Some(rest) = url.strip_prefix("file://") else {
        return url.starts_with('/').then(|| PathBuf::from(url));
    };
    let path = rest.strip_prefix("localhost").unwrap_or(rest);
    if !path.starts_with('/') {
        return None;
    }
    let mut bytes = Vec::with_capacity(path.len());
    let mut rest = path.as_bytes();
    while let [first, tail @ ..] = rest {
        if *first == b'%' {
            let hex = std::str::from_utf8(tail.get(..2)?).ok()?;
            bytes.push(u8::from_str_radix(hex, 16).ok()?);
            rest = &tail[2..];
        } else {
            bytes.push(*first);
            rest = tail;
        }
    }
    String::from_utf8(bytes).ok().map(PathBuf::from)
}

/// The folder a document at `path` is in: `path` itself where it is one,
/// as a terminal's is. Blocks on the file system.
pub fn folder_of(path: &Path) -> Option<PathBuf> {
    if path.is_dir() {
        Some(path.to_path_buf())
    } else {
        path.parent().map(Path::to_path_buf)
    }
}

/// A command started, its output read on a thread of its own.
pub(crate) struct Running {
    child: Child,
    output: Receiver<String>,
}

/// Starts `program` with `args`, with nothing to read and its errors
/// dropped; `None` where it will not start.
pub(crate) fn start(program: &Path, args: &[impl AsRef<OsStr>]) -> Option<Running> {
    run(Command::new(program).args(args).stdin(Stdio::null()))
}

/// As `start`, `command` as it is made, its input told by it.
pub(crate) fn run(command: &mut Command) -> Option<Running> {
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take()?;
    let (read, output) = channel();
    std::thread::spawn(move || {
        let mut text = String::new();
        if stdout.read_to_string(&mut text).is_ok() {
            let _ = read.send(text);
        }
    });
    Some(Running { child, output })
}

impl Running {
    /// Gives it `text`, all it is to read.
    pub(crate) fn give(&mut self, text: &str) -> std::io::Result<()> {
        match self.child.stdin.take() {
            Some(mut stdin) => stdin.write_all(text.as_bytes()),
            None => Err(std::io::ErrorKind::BrokenPipe.into()),
        }
    }

    /// What it printed, if it has ended by `deadline`: else it is killed.
    pub(crate) fn finish(self, deadline: Instant) -> Option<String> {
        self.end(deadline).0
    }

    /// As `finish`, if it also exited successfully.
    pub(crate) fn succeeded(self, deadline: Instant) -> Option<String> {
        match self.end(deadline) {
            (Some(text), Some(status)) if status.success() => Some(text),
            _ => None,
        }
    }

    /// What it printed and how it exited, if it has ended by `deadline`:
    /// else it is killed.
    pub(crate) fn end(mut self, deadline: Instant) -> (Option<String>, Option<ExitStatus>) {
        let left = deadline.saturating_duration_since(Instant::now());
        let text = self.output.recv_timeout(left).ok();
        if text.is_none() {
            let _ = self.child.kill();
        }
        (text, self.child.wait().ok())
    }
}

/// Herdr, asked where its focused terminal works.
pub mod herdr {
    use super::{Instant, Path, PathBuf, Trusted, start};
    use serde_json::Value;

    /// Whether `app`, an executable, is Herdr's: `Herdr` in `Herdr.app`,
    /// which is also its command, `herdr-app`.
    pub fn is(app: &Path) -> bool {
        app.file_name().is_some_and(|name| name == "Herdr")
            && app.components().any(|part| part.as_os_str() == "Herdr.app")
    }

    /// Where Herdr's core, `hc`, is under `home`: in the bundle its
    /// installs keep at one path, else as the command they link.
    pub fn core(home: &Path) -> Vec<PathBuf> {
        vec![
            home.join(".local/share/herdr-core/current/Contents/MacOS/herdr-core"),
            home.join(".local/bin/hc"),
        ]
    }

    /// The space and the pane with focus.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Focus {
        pub space: String,
        pub pane: String,
    }

    /// What `herdr-app status` says has focus.
    pub fn focus(status: &str) -> Option<Focus> {
        let status: Value = serde_json::from_str(status).ok()?;
        Some(Focus {
            space: status.get("space")?.as_str()?.to_string(),
            pane: status.get("focused_pane")?.as_str()?.to_string(),
        })
    }

    /// Where a pane is: the terminal it shows, if it shows one, and the
    /// folder of its space.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Place {
        pub terminal: Option<String>,
        pub folder: Option<PathBuf>,
    }

    /// Where `herdr-app ls` puts `focus`; `None` for a space on another
    /// machine, whose folders are not this one's, or one not listed.
    pub fn place(ls: &str, focus: &Focus) -> Option<Place> {
        let ls: Value = serde_json::from_str(ls).ok()?;
        let space = space(&ls, focus)?;
        let here = |machine: &Value| machine.is_null() || machine.as_str() == Some("");
        if !space.get("machine").is_none_or(here) {
            return None;
        }
        let folder = space.get("folder").and_then(Value::as_str);
        Some(Place {
            // `machine/t7` is another machine's.
            terminal: shown(space, focus).filter(|terminal| !terminal.contains('/')),
            folder: folder.map(PathBuf::from),
        })
    }

    /// The terminal `herdr-app ls` says `focus` shows, as `hc` takes it:
    /// `t7`, or `machine/t7` on another machine.
    pub fn terminal(ls: &str, focus: &Focus) -> Option<String> {
        let ls: Value = serde_json::from_str(ls).ok()?;
        shown(space(&ls, focus)?, focus)
    }

    /// The space of `ls` that `focus` is in.
    fn space<'a>(ls: &'a Value, focus: &Focus) -> Option<&'a Value> {
        ls.get("spaces")?
            .as_array()?
            .iter()
            .find(|space| space.get("id").and_then(Value::as_str) == Some(&focus.space))
    }

    /// The terminal `focus` shows in `space`, if it shows one.
    fn shown(space: &Value, focus: &Focus) -> Option<String> {
        space
            .get("tabs")?
            .as_array()?
            .iter()
            .filter_map(|tab| tab.get("terminals")?.as_array())
            .flatten()
            .filter(|terminal| terminal.get("pane").and_then(Value::as_str) == Some(&focus.pane))
            .find_map(|terminal| terminal.get("terminal")?.as_str())
            .map(String::from)
    }

    /// Where the terminal `hc get` describes works: the folder of the
    /// program in front in it, else the one it was started in. Nothing
    /// else of the answer is read: it holds the terminal's command line.
    pub fn cwd(get: &str) -> Option<PathBuf> {
        let get: Value = serde_json::from_str(get).ok()?;
        let front = get.get("foreground").and_then(|front| front.get("cwd"));
        let folder = front.or_else(|| get.get("cwd"))?.as_str()?;
        Path::new(folder)
            .is_absolute()
            .then(|| PathBuf::from(folder))
    }

    /// The folder Herdr's focused terminal works in, asked of `app`,
    /// Herdr's command, and the first of `core`, its core's, that is
    /// there, until `deadline`: else its space's folder. Neither is run
    /// unless `trusted`.
    pub fn folder(
        app: &Path,
        core: &[PathBuf],
        trusted: Trusted,
        deadline: Instant,
    ) -> Option<PathBuf> {
        let (focus, ls) = asked(app, trusted, deadline)?;
        let place = place(&ls, &focus)?;
        let asked = place.terminal.as_deref().and_then(|terminal| {
            let core = core.iter().find(|core| core.exists())?;
            if !trusted(core) {
                return None;
            }
            cwd(&start(core, &["get", terminal])?.finish(deadline)?)
        });
        asked.or(place.folder)
    }

    /// What has focus in `app`, Herdr's command, and its listing, asked
    /// until `deadline`; `app` is not run unless `trusted`.
    pub(crate) fn asked(
        app: &Path,
        trusted: Trusted,
        deadline: Instant,
    ) -> Option<(Focus, String)> {
        if !trusted(app) {
            return None;
        }
        // Both at once: neither needs the other's answer.
        let status = start(app, &["status"]);
        let ls = start(app, &["ls"]);
        let status = status.and_then(|status| status.finish(deadline));
        let ls = ls.and_then(|ls| ls.finish(deadline));
        Some((focus(&status?)?, ls?))
    }
}

/// Whose a program is, by its signature, on a Mac.
#[cfg(target_os = "macos")]
pub mod signed {
    use core_foundation::base::{CFType, CFTypeRef, TCFType};
    use core_foundation::string::{CFString, CFStringRef};
    use core_foundation::url::{CFURL, CFURLRef};
    use std::os::unix::fs::MetadataExt;
    use std::path::{Path, PathBuf};
    use std::sync::{Mutex, PoisonError};

    #[link(name = "Security", kind = "framework")]
    unsafe extern "C" {
        fn SecCodeCopySelf(flags: u32, code: *mut CFTypeRef) -> i32;
        fn SecCodeCopyDesignatedRequirement(
            code: CFTypeRef,
            flags: u32,
            requirement: *mut CFTypeRef,
        ) -> i32;
        fn SecRequirementCopyString(
            requirement: CFTypeRef,
            flags: u32,
            text: *mut CFStringRef,
        ) -> i32;
        fn SecStaticCodeCreateWithPath(path: CFURLRef, flags: u32, code: *mut CFTypeRef) -> i32;
        fn SecRequirementCreateWithString(
            text: CFStringRef,
            flags: u32,
            requirement: *mut CFTypeRef,
        ) -> i32;
        fn SecStaticCodeCheckValidity(code: CFTypeRef, flags: u32, requirement: CFTypeRef) -> i32;
    }

    /// Signed with a Developer ID of Herdr, Inc.'s, as its app and its
    /// core are: what `codesign -d -r-` gives as their requirement, less
    /// the identifier, which differs between the two.
    pub const HERDR: &str = "anchor apple generic \
        and certificate 1[field.1.2.840.113635.100.6.2.6] \
        and certificate leaf[field.1.2.840.113635.100.6.1.13] \
        and certificate leaf[subject.OU] = \"2W9652Q7QR\"";

    /// The same of Rex's developer, as its app and its command are signed.
    pub const REX: &str = "anchor apple generic \
        and certificate 1[field.1.2.840.113635.100.6.2.6] \
        and certificate leaf[field.1.2.840.113635.100.6.1.13] \
        and certificate leaf[subject.OU] = \"AG92C3PT77\"";

    /// Whether the code at `path`, a program or the bundle it is in, is
    /// whole on disk as it was signed, and its signature meets
    /// `requirement`. For an app, every file in its bundle is checked,
    /// which takes about 100 ms.
    pub fn satisfies(path: &Path, requirement: &str) -> bool {
        let Some(url) = CFURL::from_path(path, false) else {
            return false;
        };
        let text = CFString::new(requirement);
        // SAFETY: each call is given objects that live through it, and
        // what it creates is ours, released by wrapping it under the
        // create rule.
        unsafe {
            let mut code: CFTypeRef = std::ptr::null();
            if SecStaticCodeCreateWithPath(url.as_concrete_TypeRef(), 0, &mut code) != 0
                || code.is_null()
            {
                return false;
            }
            let code = CFType::wrap_under_create_rule(code);
            let mut wanted: CFTypeRef = std::ptr::null();
            if SecRequirementCreateWithString(text.as_concrete_TypeRef(), 0, &mut wanted) != 0
                || wanted.is_null()
            {
                return false;
            }
            let wanted = CFType::wrap_under_create_rule(wanted);
            SecStaticCodeCheckValidity(code.as_CFTypeRef(), 0, wanted.as_CFTypeRef()) == 0
        }
    }

    /// What this program, callbox, is signed as, as a requirement's text:
    /// its identifier, and the developer whose Developer ID signed it.
    /// Built ad hoc, its own hash alone, which nothing else meets.
    pub fn own() -> Option<String> {
        // SAFETY: as in `satisfies`; the string is ours, under the create
        // rule.
        unsafe {
            let mut code: CFTypeRef = std::ptr::null();
            if SecCodeCopySelf(0, &mut code) != 0 || code.is_null() {
                return None;
            }
            let code = CFType::wrap_under_create_rule(code);
            let mut requirement: CFTypeRef = std::ptr::null();
            if SecCodeCopyDesignatedRequirement(code.as_CFTypeRef(), 0, &mut requirement) != 0
                || requirement.is_null()
            {
                return None;
            }
            let requirement = CFType::wrap_under_create_rule(requirement);
            let mut text: CFStringRef = std::ptr::null();
            if SecRequirementCopyString(requirement.as_CFTypeRef(), 0, &mut text) != 0
                || text.is_null()
            {
                return None;
            }
            Some(CFString::wrap_under_create_rule(text).to_string())
        }
    }

    /// Whether the program at `path` is callbox's own: signed as callbox
    /// is (`own`), as the menu bar in its bundle is. Checked each time,
    /// never remembered, as what callbox runs has its grants: a file
    /// swapped for another as long and as old is not the one checked.
    pub fn ours(path: &Path) -> bool {
        own().is_some_and(|requirement| satisfies(path, &requirement))
    }

    /// The very file checked: its device, inode and length, and when it
    /// last changed, in seconds and nanoseconds. That is not when it was
    /// last written, which whoever writes it can set back.
    type File = (u64, u64, u64, i64, i64);

    /// A program as last checked: where it is, the file there, and
    /// whether it was whose it looked to be.
    type Checked = (PathBuf, File, bool);

    /// Whether the program at `path` is Herdr's own (`HERDR`), checked
    /// again only once the file has changed.
    pub fn herdr(path: &Path) -> bool {
        checked(path, HERDR)
    }

    /// Whether the program at `path` is Rex's own (`REX`), as `herdr`
    /// tells Herdr's.
    pub fn rex(path: &Path) -> bool {
        checked(path, REX)
    }

    /// Whether the program at `path` meets `requirement`, the one it is
    /// always asked of, checked again only once the file has changed.
    fn checked(path: &Path, requirement: &str) -> bool {
        static CHECKED: Mutex<Vec<Checked>> = Mutex::new(Vec::new());
        let Ok(meta) = std::fs::metadata(path) else {
            return false;
        };
        let file = (
            meta.dev(),
            meta.ino(),
            meta.len(),
            meta.ctime(),
            meta.ctime_nsec(),
        );
        let known = |checked: &Vec<Checked>| {
            checked
                .iter()
                .find(|(p, f, _)| p == path && *f == file)
                .map(|&(.., own)| own)
        };
        let checked = CHECKED.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(own) = known(&checked) {
            return own;
        }
        // Not held while it checks, which takes a while.
        drop(checked);
        let own = satisfies(path, requirement);
        let mut checked = CHECKED.lock().unwrap_or_else(PoisonError::into_inner);
        checked.retain(|(p, ..)| p != path);
        checked.push((path.to_path_buf(), file, own));
        own
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// Apple's own programs are signed, and not by Herdr; a script is
        /// signed by no one.
        #[test]
        fn a_program_is_herdr_s_only_by_its_signature() {
            let ls = Path::new("/bin/ls");
            assert!(satisfies(ls, "anchor apple"));
            assert!(!satisfies(ls, HERDR));
            assert!(!herdr(ls));
            assert!(!herdr(ls), "as last checked");
            let dir = tempfile::tempdir().unwrap();
            let script = dir.path().join("Herdr");
            std::fs::write(&script, "#!/bin/sh\n").unwrap();
            assert!(!satisfies(&script, "anchor apple"));
            assert!(!herdr(&script));
            assert!(!herdr(&dir.path().join("none")));
            let ls = Path::new("/bin/ls");
            assert!(!satisfies(ls, REX) && !rex(ls));
            assert!(!satisfies(ls, "not a requirement"));
        }

        /// What callbox runs as its own, its menu bar, is signed as callbox
        /// is: by the same developer, as the same app. Apple's programs are
        /// not, nor is a script.
        #[test]
        fn a_program_is_callbox_s_own_only_by_its_signature() {
            assert!(!ours(Path::new("/bin/ls")));
            let dir = tempfile::tempdir().unwrap();
            let script = dir.path().join("CallboxMenuBar");
            std::fs::write(&script, "#!/bin/sh\n").unwrap();
            assert!(!ours(&script));
            assert!(!ours(&dir.path().join("none")));
            // Built ad hoc, as a test is, by its own hash: itself alone.
            let own = own().unwrap();
            assert!(ours(&std::env::current_exe().unwrap()), "{own}");
        }

        /// Herdr's and Rex's are remembered, but no file swapped for one
        /// checked passes for it, as long as it and its time set back.
        #[test]
        fn a_program_swapped_since_it_was_checked_is_checked_again() {
            let dir = tempfile::tempdir().unwrap();
            let copy = dir.path().join("rex");
            std::fs::copy(std::env::current_exe().unwrap(), &copy).unwrap();
            let own = own().unwrap();
            assert!(checked(&copy, &own));
            assert!(checked(&copy, &own), "as last checked");
            let meta = std::fs::metadata(&copy).unwrap();
            let mut swapped = b"#!/bin/sh\n".to_vec();
            swapped.resize(meta.len() as usize, b' ');
            std::fs::write(&copy, swapped).unwrap();
            let file = std::fs::File::options().write(true).open(&copy).unwrap();
            file.set_modified(meta.modified().unwrap()).unwrap();
            assert!(!checked(&copy, &own));
        }

        /// What callbox runs has its grants, so its signature is checked
        /// each time: a file swapped for another as long, its time set
        /// back, is not taken for the one checked before.
        #[test]
        fn a_program_is_checked_again_each_time() {
            let dir = tempfile::tempdir().unwrap();
            let copy = dir.path().join("CallboxMenuBar");
            std::fs::copy(std::env::current_exe().unwrap(), &copy).unwrap();
            assert!(ours(&copy));
            let meta = std::fs::metadata(&copy).unwrap();
            let mut swapped = b"#!/bin/sh\n".to_vec();
            swapped.resize(meta.len() as usize, b' ');
            std::fs::write(&copy, swapped).unwrap();
            let file = std::fs::File::options().write(true).open(&copy).unwrap();
            file.set_modified(meta.modified().unwrap()).unwrap();
            assert!(!ours(&copy));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::herdr::{Focus, Place};
    use super::*;

    #[test]
    fn a_file_url_names_a_path_on_this_machine() {
        let path = |url| file_url(url).map(|path| path.to_str().unwrap().to_string());
        assert_eq!(
            path("file:///Users/me/code/app/src/main.rs").as_deref(),
            Some("/Users/me/code/app/src/main.rs")
        );
        assert_eq!(
            path("file:///Users/me/My%20Project/").as_deref(),
            Some("/Users/me/My Project/")
        );
        assert_eq!(
            path("file://localhost/Users/me/G%C3%BClsu").as_deref(),
            Some("/Users/me/Gülsu")
        );
        assert_eq!(path("/Users/me/code").as_deref(), Some("/Users/me/code"));
        for url in [
            "https://example.com/Users/me",
            "file://server/share/app",
            "file:///Users/me/100%",
            "file:///Users/me/%zz",
            "file:///Users/me/%ff",
            "file://",
            "Users/me",
            "",
        ] {
            assert_eq!(path(url), None, "{url}");
        }
    }

    #[test]
    fn a_document_s_folder_is_the_one_it_is_in() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("main.rs");
        std::fs::write(&file, "").unwrap();
        assert_eq!(folder_of(&file).as_deref(), Some(root.path()));
        assert_eq!(folder_of(root.path()).as_deref(), Some(root.path()));
        // One not saved yet is still in its folder.
        assert_eq!(
            folder_of(&root.path().join("new.rs")).as_deref(),
            Some(root.path())
        );
    }

    // Only a Mac's windows name a document, as a Unix path.
    #[test]
    #[cfg(unix)]
    fn a_window_s_document_says_where_its_app_works() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("notes.md");
        std::fs::write(&file, "").unwrap();
        let front = |document: Option<String>| Front {
            app: PathBuf::from("/Applications/Zed.app/Contents/MacOS/zed"),
            document,
        };
        let deadline = Instant::now() + BUDGET;
        let url = format!("file://{}", file.display());
        let folder = |front: Front| folder(&front, root.path(), &|_| false, deadline);
        assert_eq!(folder(front(Some(url))).as_deref(), Some(root.path()));
        assert_eq!(folder(front(None)), None);
        let web = Some("https://example.com".to_string());
        assert_eq!(folder(front(web)), None);
    }

    #[test]
    fn a_lookup_is_given_up_on_after_its_budget() {
        let found = within(BUDGET, || Some(PathBuf::from("/code")));
        assert_eq!(found, Some(PathBuf::from("/code")));
        assert_eq!(within(BUDGET, || None), None);
        let started = Instant::now();
        let slow = within(Duration::from_millis(20), || {
            std::thread::sleep(Duration::from_secs(2));
            Some(PathBuf::from("/code"))
        });
        assert_eq!(slow, None);
        assert!(started.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn herdr_is_told_by_its_bundle() {
        assert!(herdr::is(Path::new(
            "/Applications/Herdr.app/Contents/MacOS/Herdr"
        )));
        assert!(herdr::is(Path::new(
            "/Users/me/Applications/Herdr.app/Contents/MacOS/Herdr"
        )));
        assert!(!herdr::is(Path::new(
            "/Applications/Ghostty.app/Contents/MacOS/ghostty"
        )));
        assert!(!herdr::is(Path::new("/usr/local/bin/Herdr")));
    }

    const STATUS: &str = r#"{
      "zoom": 1.0,
      "space": "sp2",
      "tab": "tb3",
      "focused_pane": "p4",
      "layout": "main",
      "agent": "t9",
      "overlays": ["loops"],
      "errors": ["layout omarchy: cannot reach omarchy"]
    }"#;

    const LS: &str = r#"{"spaces": [
      {"id": "sp1", "name": "agent", "folder": "/Users/me/code/agent", "machine": null,
       "tabs": [{"id": "tb1", "terminals": [{"terminal": "t1", "pane": "p1", "sub_agents": []}]}]},
      {"id": "sp2", "name": "callbox", "folder": "/Users/me/code/callbox", "machine": null,
       "tabs": [
         {"id": "tb2", "terminals": [{"terminal": "t2", "pane": "p2"}]},
         {"id": "tb3", "terminals": [{"terminal": "t3", "pane": "p3"}, {"terminal": "t4", "pane": "p4"}]}
       ]},
      {"id": "sp3", "name": "remote", "folder": "/srv/api", "machine": "vps",
       "tabs": [{"id": "tb4", "terminals": [{"terminal": "vps/t7", "pane": "p7"}]}]}
    ]}"#;

    fn focused(space: &str, pane: &str) -> Focus {
        Focus {
            space: space.into(),
            pane: pane.into(),
        }
    }

    #[test]
    fn herdr_s_status_says_which_pane_has_focus() {
        assert_eq!(herdr::focus(STATUS), Some(focused("sp2", "p4")));
        for status in [
            "",
            "{}",
            "[]",
            r#"{"space": "sp2"}"#,
            r#"{"space": 2, "focused_pane": 4}"#,
        ] {
            assert_eq!(herdr::focus(status), None, "{status}");
        }
    }

    #[test]
    fn herdr_s_listing_says_which_terminal_a_pane_shows() {
        let callbox = Some(PathBuf::from("/Users/me/code/callbox"));
        assert_eq!(
            herdr::place(LS, &focused("sp2", "p4")),
            Some(Place {
                terminal: Some("t4".into()),
                folder: callbox.clone(),
            })
        );
        // A pane that shows no terminal, as a mod's, is still in its space.
        assert_eq!(
            herdr::place(LS, &focused("sp2", "p9")),
            Some(Place {
                terminal: None,
                folder: callbox,
            })
        );
        // Another machine's folders are not this one's.
        assert_eq!(herdr::place(LS, &focused("sp3", "p7")), None);
        let named = LS.replace(r#""machine": "vps""#, r#""machine": """#);
        assert!(herdr::place(&named, &focused("sp3", "p9")).is_some());
        assert_eq!(herdr::place(LS, &focused("sp9", "p4")), None);
        assert_eq!(herdr::place("{}", &focused("sp2", "p4")), None);
        assert_eq!(herdr::place("", &focused("sp2", "p4")), None);
    }

    /// Words go to a terminal wherever it runs: its core reaches another
    /// machine's.
    #[test]
    fn herdr_s_listing_names_a_terminal_on_any_machine() {
        let terminal = |space, pane| herdr::terminal(LS, &focused(space, pane));
        assert_eq!(terminal("sp2", "p4").as_deref(), Some("t4"));
        assert_eq!(terminal("sp3", "p7").as_deref(), Some("vps/t7"));
        assert_eq!(terminal("sp2", "p9"), None);
        assert_eq!(terminal("sp9", "p4"), None);
        assert_eq!(herdr::terminal("", &focused("sp2", "p4")), None);
    }

    // Its folders are Unix paths, which are not absolute on Windows.
    #[test]
    #[cfg(unix)]
    fn herdr_s_core_says_where_a_terminal_works() {
        let get = r#"{"address": "t4", "argv": ["claude", "--token", "secret"],
          "cwd": "/Users/me/code/callbox",
          "foreground": {"argv": ["claude"], "cwd": "/Users/me/code/callbox/.worktrees/x", "pid": 7}}"#;
        assert_eq!(
            herdr::cwd(get),
            Some(PathBuf::from("/Users/me/code/callbox/.worktrees/x"))
        );
        let started = r#"{"address": "t4", "cwd": "/Users/me/code/callbox", "foreground": null}"#;
        assert_eq!(
            herdr::cwd(started),
            Some(PathBuf::from("/Users/me/code/callbox"))
        );
        for get in [
            "",
            "{}",
            r#"{"cwd": 3}"#,
            r#"{"cwd": "relative"}"#,
            r#"{"error": {"kind": "not_found"}}"#,
        ] {
            assert_eq!(herdr::cwd(get), None, "{get}");
        }
    }

    /// Commands that stand in for Herdr's: each prints what `answers`
    /// holds for its first argument.
    #[cfg(unix)]
    fn command(dir: &Path, name: &str, answers: &[(&str, &str)]) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let mut script = String::from("#!/bin/sh\ncase \"$1\" in\n");
        for (i, (argument, answer)) in answers.iter().enumerate() {
            let file = dir.join(format!("{name}-{i}"));
            std::fs::write(&file, answer).unwrap();
            script += &format!("{argument}) cat {:?};;\n", file.to_str().unwrap());
        }
        script += "*) sleep 5;;\nesac\n";
        let path = dir.join(name);
        std::fs::write(&path, script).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    #[test]
    #[cfg(unix)]
    fn herdr_is_asked_for_the_focused_terminal_s_folder() {
        let dir = tempfile::tempdir().unwrap();
        let app = command(dir.path(), "app", &[("status", STATUS), ("ls", LS)]);
        let get =
            r#"{"cwd": "/Users/me/code/callbox", "foreground": {"cwd": "/Users/me/code/agent"}}"#;
        let core = command(dir.path(), "core", &[("get", get)]);
        let soon = || Instant::now() + Duration::from_secs(5);
        let none = dir.path().join("none");
        assert_eq!(
            herdr::folder(&app, &[none.clone(), core], &|_| true, soon()),
            Some(PathBuf::from("/Users/me/code/agent")),
            "where the terminal's program works, from the first core there"
        );
        // With no core to ask, the space's folder.
        assert_eq!(
            herdr::folder(&app, std::slice::from_ref(&none), &|_| true, soon()),
            Some(PathBuf::from("/Users/me/code/callbox"))
        );
        assert_eq!(
            herdr::folder(&none, &[], &|_| true, soon()),
            None,
            "no Herdr"
        );
    }

    /// What callbox runs has its grants, the microphone's among them, so a
    /// command it cannot trust to be Herdr's own is never run: these
    /// would hang until the deadline if they were.
    #[test]
    #[cfg(unix)]
    fn a_command_that_is_not_herdr_s_own_is_never_run() {
        let dir = tempfile::tempdir().unwrap();
        let hung = command(dir.path(), "hung", &[]);
        let app = command(dir.path(), "app", &[("status", STATUS), ("ls", LS)]);
        let started = Instant::now();
        let later = started + Duration::from_secs(5);
        assert_eq!(herdr::folder(&hung, &[], &|_| false, later), None);
        // A core that is not: the space's folder, without asking it.
        let only_app = |path: &Path| path == app;
        assert_eq!(
            herdr::folder(&app, std::slice::from_ref(&hung), &only_app, later),
            Some(PathBuf::from("/Users/me/code/callbox"))
        );
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "{:?}",
            started.elapsed()
        );
        let front = Front {
            app: PathBuf::from("/tmp/Herdr.app/Contents/MacOS/Herdr"),
            document: Some(format!("file://{}", dir.path().display())),
        };
        assert_eq!(folder(&front, dir.path(), &|_| false, later), None);
    }

    /// A Herdr that does not answer is killed at the deadline, and the
    /// dictation goes on without a folder.
    #[test]
    #[cfg(unix)]
    fn a_herdr_that_does_not_answer_is_given_up_on() {
        let dir = tempfile::tempdir().unwrap();
        let hung = command(dir.path(), "hung", &[]);
        let started = Instant::now();
        let deadline = started + Duration::from_millis(100);
        assert_eq!(herdr::folder(&hung, &[], &|_| true, deadline), None);
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "{:?}",
            started.elapsed()
        );
        // A core that hangs leaves the space's folder.
        let app = command(dir.path(), "app", &[("status", STATUS), ("ls", LS)]);
        let started = Instant::now();
        let deadline = started + Duration::from_millis(300);
        assert_eq!(
            herdr::folder(&app, &[hung], &|_| true, deadline),
            Some(PathBuf::from("/Users/me/code/callbox"))
        );
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "{:?}",
            started.elapsed()
        );
    }
}
