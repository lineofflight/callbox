//! A project's vocabulary learned from its docs, once `[dictation]`'s
//! `learn_vocabulary` is on: the names its AGENTS.md and README.md use,
//! CLAUDE.md in AGENTS.md's place where there is none, which Apple's
//! on-device model picks out on a Mac, after the acronyms they use often,
//! and the project's own name, its root directory's. What is dictated in a
//! project is heard with these after its entry's terms in the config file
//! (`project`) and before the user's (`vocabulary`).
//!
//! The model takes seconds, and a dictation never waits for it. What it
//! learned last is kept in the cache directory, a file a project, under
//! the stamp of the docs it read: how it learned (`LEARNED`), their paths,
//! when each last changed and how long each is. A dictation reads that file, in well under a
//! millisecond; where there is none yet, or the docs have changed since,
//! the model reads them again on a thread of its own, for the dictations
//! after, while the terms learned before still count. Each stamp of a
//! project's docs is read once while callbox runs, learned or not.
//!
//! On a Mac the model is asked through the menu bar beside callbox, run as
//! `CallboxMenuBar --extract-vocab FILE...`, which prints a term a line.
//! What callbox runs has its grants, so it runs it only where it is
//! signed as callbox is (`focus::signed::ours`).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Instant, UNIX_EPOCH};

/// The most terms learned for a project.
pub const MOST: usize = 25;

/// How terms are learned, in each stamp: raised when the docs would give
/// others, so every project is learned again.
const LEARNED: u32 = 2;

/// Names a project's root may have that say nothing of it.
const GENERIC: [&str; 16] = [
    "src", "app", "web", "lib", "api", "www", "site", "docs", "code", "repo", "test", "tests",
    "main", "core", "server", "client",
];

/// Learns the terms in a project's docs: the model, or a test's stand-in.
/// `None` where it could not.
pub type Extract = Arc<dyn Fn(&[PathBuf]) -> Option<Vec<String>> + Send + Sync>;

/// Learns projects' terms into `dir`, and reads them back.
pub struct Learner {
    dir: PathBuf,
    extract: Extract,
    /// Each project's root, and the stamp of its docs last learned from.
    asked: Arc<Mutex<HashMap<PathBuf, String>>>,
}

/// What a project's docs give a dictation.
pub struct Learned {
    /// The terms, a line each, as a vocabulary file lists them.
    pub lines: String,
    /// How many there are.
    pub terms: usize,
    /// Learning them again, where they were missing or stale: done by
    /// itself, and waited on only by a test.
    pub learning: Option<JoinHandle<()>>,
}

impl Learner {
    pub fn new(dir: PathBuf, extract: Extract) -> Learner {
        Learner {
            dir,
            extract,
            asked: Arc::default(),
        }
    }

    /// The terms learned for the project `folder` is in, if any, and its
    /// name; learning them again, off this thread, where they are missing
    /// or the docs changed. Reads the file system, briefly.
    pub fn learned(&self, folder: &Path) -> Option<Learned> {
        let root = root(folder);
        let docs = docs(&root);
        let file = self.dir.join(file_name(&root));
        let (kept, terms) = read(&std::fs::read_to_string(&file).unwrap_or_default());
        let mut learning = None;
        if !docs.is_empty() {
            let stamp = stamp(&docs);
            if kept != stamp && self.ask(&root, &stamp) {
                learning = self.learn(docs, stamp, file);
            }
        }
        let mut seen = HashSet::new();
        let terms: Vec<String> = name(&root)
            .into_iter()
            .chain(terms)
            .filter(|term| seen.insert(term.to_lowercase()))
            .collect();
        (!terms.is_empty() || learning.is_some()).then(|| Learned {
            lines: terms.join("\n"),
            terms: terms.len(),
            learning,
        })
    }

    /// Whether the project at `root` is to be learned from its docs as
    /// `stamp` has them: once a stamp.
    fn ask(&self, root: &Path, stamp: &str) -> bool {
        let mut asked = self.asked.lock().unwrap_or_else(PoisonError::into_inner);
        if asked.get(root).is_some_and(|last| last == stamp) {
            return false;
        }
        asked.insert(root.to_path_buf(), stamp.to_string());
        true
    }

    /// Learns the terms in `docs`, as `stamp` has them, into `file`, on a
    /// thread of its own.
    fn learn(&self, docs: Vec<PathBuf>, stamp: String, file: PathBuf) -> Option<JoinHandle<()>> {
        let extract = self.extract.clone();
        let spawned = std::thread::Builder::new()
            .name("listen-learn".into())
            .spawn(move || {
                let started = Instant::now();
                let Some(terms) = extract(&docs) else {
                    tracing::warn!("could not learn a project's vocabulary from its docs");
                    return;
                };
                let terms = clean(terms);
                match write(&file, &stamp, &terms) {
                    // How many, never which: they are the project's words.
                    Ok(()) => tracing::info!(
                        "learned {} terms from a project's docs in {:.1} s",
                        terms.len(),
                        started.elapsed().as_secs_f32()
                    ),
                    Err(e) => tracing::warn!("could not keep a project's vocabulary: {e}"),
                }
            });
        match spawned {
            Ok(handle) => Some(handle),
            Err(e) => {
                tracing::warn!("could not learn a project's vocabulary: {e}");
                None
            }
        }
    }
}

/// The root of the project `folder` is in: the nearest directory, it or
/// above it, that is a repository's, with `.git` in it; else `folder`.
pub fn root(folder: &Path) -> PathBuf {
    let folder = common::project::canonical(folder);
    let found = folder.ancestors().find(|dir| dir.join(".git").exists());
    found.unwrap_or(&folder).to_path_buf()
}

/// The docs of the project at `root`, those there, the most telling first:
/// AGENTS.md, or CLAUDE.md where there is none, then README.md, each file
/// once, as one may be a link to the other.
pub fn docs(root: &Path) -> Vec<PathBuf> {
    let there = |name: &str| Some(root.join(name)).filter(|doc| doc.is_file());
    let agents = there("AGENTS.md").or_else(|| there("CLAUDE.md"));
    let mut seen = HashSet::new();
    agents
        .into_iter()
        .chain(there("README.md"))
        .filter(|doc| seen.insert(common::project::canonical(doc)))
        .collect()
}

/// What says whether to learn from `docs` again: how terms are learned,
/// then each one's path, when it last changed and how long it is, a line
/// each.
pub fn stamp(docs: &[PathBuf]) -> String {
    std::iter::once(format!("learned\t{LEARNED}\n"))
        .chain(docs.iter().map(|doc| {
            let meta = std::fs::metadata(doc).ok();
            let changed = meta
                .as_ref()
                .and_then(|meta| meta.modified().ok())
                .and_then(|at| at.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |at| at.as_nanos());
            let len = meta.map_or(0, |meta| meta.len());
            format!("{}\t{changed}\t{len}\n", doc.display())
        }))
        .collect()
}

/// The project's own name, its root's, as a term: where the root is a
/// repository's, and the name says something, with 3 letters or digits
/// at least and none of the names any project may have.
pub fn name(root: &Path) -> Option<String> {
    if !root.join(".git").exists() {
        return None;
    }
    let name = root.file_name()?.to_str()?;
    let said = name.chars().filter(|c| c.is_alphanumeric()).count() >= 3
        && !GENERIC.contains(&name.to_lowercase().as_str());
    (said && term(name)).then(|| name.to_string())
}

/// Whether `text` reads back from a vocabulary file as the one term it
/// is: on a line of its own, broken by nothing the file's reader takes
/// for a line's end, split by no comma or colon, and no comment, sound or
/// hidden file's name.
fn term(text: &str) -> bool {
    let broken = |c: char| common::vocabulary::is_newline(c) || c.is_control();
    !text.is_empty()
        && !text.contains(broken)
        && !text.contains([',', ':'])
        && !text.starts_with(['#', '~', '.'])
}

/// `terms` as kept: trimmed, those a vocabulary file reads back as terms,
/// each once in any case, `MOST` at most.
fn clean(terms: Vec<String>) -> Vec<String> {
    let mut seen = HashSet::new();
    terms
        .iter()
        .map(|t| t.trim())
        .filter(|t| term(t) && seen.insert(t.to_lowercase()))
        .take(MOST)
        .map(String::from)
        .collect()
}

/// The file of the project at `root`, by a hash of its path.
fn file_name(root: &Path) -> String {
    // FNV-1a, which stays the same from one build to the next.
    let hash = root
        .as_os_str()
        .as_encoded_bytes()
        .iter()
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, &byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        });
    format!("{hash:016x}.txt")
}

/// A project's file: the stamp of the docs it was learned from, each line
/// marked as a comment, then a term a line.
fn write(file: &Path, stamp: &str, terms: &[String]) -> std::io::Result<()> {
    let mut text: String = stamp.lines().map(|line| format!("# {line}\n")).collect();
    for term in terms {
        text.push_str(term);
        text.push('\n');
    }
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // Whole or not at all, as a dictation may read it meanwhile.
    let partial = file.with_extension("partial");
    std::fs::write(&partial, text)?;
    std::fs::rename(&partial, file)
}

/// What a project's file holds: the stamp it was learned under, and its
/// terms.
fn read(text: &str) -> (String, Vec<String>) {
    let mut stamp = String::new();
    let mut terms = Vec::new();
    for line in text.lines() {
        match line.strip_prefix("# ") {
            Some(stamped) => {
                stamp.push_str(stamped);
                stamp.push('\n');
            }
            None if term(line) && terms.len() < MOST => terms.push(line.to_string()),
            None => {}
        }
    }
    (stamp, terms)
}

/// The menu bar's flag that has it learn from the docs named after it.
#[cfg(any(target_os = "macos", test))]
const FLAG: &str = "--extract-vocab";

/// The terms `app`, the menu bar, learns from `docs`, a line each, if
/// `trusted` and it ends well by `deadline`; else `None`, and it is
/// killed.
#[cfg(any(target_os = "macos", test))]
pub fn ask(
    app: &Path,
    docs: &[PathBuf],
    trusted: crate::focus::Trusted,
    deadline: Instant,
) -> Option<Vec<String>> {
    if !trusted(app) {
        tracing::warn!(
            "not running {}: it is not signed as callbox is",
            app.display()
        );
        return None;
    }
    let mut args = vec![std::ffi::OsStr::new(FLAG)];
    args.extend(docs.iter().map(|doc| doc.as_os_str()));
    let printed = crate::focus::start(app, &args)?.succeeded(deadline)?;
    let terms = printed
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty());
    Some(terms.map(String::from).collect())
}

/// What learns on this system: on a Mac, the menu bar beside callbox,
/// where there is one, into callbox's cache; nothing elsewhere.
pub fn system() -> Option<Learner> {
    #[cfg(target_os = "macos")]
    {
        /// The most the model may take over a project's docs.
        const WAIT: std::time::Duration = std::time::Duration::from_secs(120);
        let app = std::env::current_exe()
            .ok()?
            .with_file_name("CallboxMenuBar");
        if !app.is_file() {
            return None;
        }
        let dir = common::paths::cache_dir().join("project-vocab");
        let extract: Extract = Arc::new(move |docs: &[PathBuf]| {
            ask(
                &app,
                docs,
                &crate::focus::signed::ours,
                Instant::now() + WAIT,
            )
        });
        Some(Learner::new(dir, extract))
    }
    #[cfg(not(target_os = "macos"))]
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// A fresh directory `name` under `root`.
    fn dir(root: &Path, name: &str) -> PathBuf {
        let dir = root.join(name);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A repository named `name` under `root`, with `docs`, each a name
    /// and what it holds.
    fn repository(root: &Path, name: &str, docs: &[(&str, &str)]) -> PathBuf {
        let repo = dir(root, name);
        dir(&repo, ".git");
        for (doc, text) in docs {
            fs::write(repo.join(doc), text).unwrap();
        }
        repo
    }

    #[test]
    fn the_root_is_the_nearest_repository_or_the_folder() {
        let tmp = tempfile::tempdir().unwrap();
        // Where it really is: a temporary directory is under a link.
        let tmp = common::project::canonical(tmp.path());
        let app = repository(&tmp, "app", &[]);
        let deep = dir(&app, "src/deep");
        assert_eq!(root(&deep), app);
        assert_eq!(root(&app), app);
        // A worktree's .git is a file.
        let worktree = dir(&app, ".worktrees/x");
        fs::write(worktree.join(".git"), "gitdir: ../../.git/worktrees/x\n").unwrap();
        assert_eq!(root(&dir(&worktree, "src")), worktree);
        let other = dir(&tmp, "other/notes");
        assert_eq!(root(&other), other, "none above it");
    }

    /// CLAUDE.md is mostly out of date where AGENTS.md is kept.
    #[test]
    fn the_docs_are_agents_and_readme_with_claude_only_where_there_is_no_agents() {
        let tmp = tempfile::tempdir().unwrap();
        let app = repository(tmp.path(), "app", &[("README.md", "# App")]);
        assert_eq!(docs(&app), [app.join("README.md")]);
        fs::write(app.join("CLAUDE.md"), "# Claude").unwrap();
        assert_eq!(docs(&app), [app.join("CLAUDE.md"), app.join("README.md")]);
        fs::write(app.join("AGENTS.md"), "# Agents").unwrap();
        assert_eq!(docs(&app), [app.join("AGENTS.md"), app.join("README.md")]);
        fs::remove_file(app.join("README.md")).unwrap();
        assert_eq!(docs(&app), [app.join("AGENTS.md")]);
        // A README.md that is the other through a link is read once.
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(app.join("AGENTS.md"), app.join("README.md")).unwrap();
            assert_eq!(docs(&app), [app.join("AGENTS.md")]);
        }
        let bare = repository(tmp.path(), "bare", &[]);
        dir(&bare, "README.md");
        assert!(docs(&bare).is_empty(), "a directory is no doc");
        // Nor does one named AGENTS.md take CLAUDE.md's place.
        dir(&bare, "AGENTS.md");
        fs::write(bare.join("CLAUDE.md"), "# Claude").unwrap();
        assert_eq!(docs(&bare), [bare.join("CLAUDE.md")]);
    }

    #[test]
    fn the_stamp_changes_with_the_docs() {
        let tmp = tempfile::tempdir().unwrap();
        let app = repository(tmp.path(), "app", &[("README.md", "# App")]);
        let before = stamp(&docs(&app));
        assert_eq!(stamp(&docs(&app)), before, "nothing changed");
        assert!(before.contains("README.md"), "{before}");
        assert!(
            before.starts_with(&format!("learned\t{LEARNED}\n")),
            "and with how they are learned: {before}"
        );
        fs::write(app.join("README.md"), "# App, longer").unwrap();
        let longer = stamp(&docs(&app));
        assert_ne!(longer, before);
        fs::write(app.join("AGENTS.md"), "# Agents").unwrap();
        assert_ne!(stamp(&docs(&app)), longer, "a doc added");
        let file = fs::File::options()
            .write(true)
            .open(app.join("AGENTS.md"))
            .unwrap();
        let then = stamp(&docs(&app));
        file.set_modified(std::time::SystemTime::UNIX_EPOCH)
            .unwrap();
        assert_ne!(stamp(&docs(&app)), then, "as long, changed at another time");
    }

    /// A repository's name is how its people say it, and the model may
    /// miss it: "isbnio", heard as "ISV NIO".
    #[test]
    fn a_repository_s_own_name_is_a_term() {
        let tmp = tempfile::tempdir().unwrap();
        let name = |dir: &str| super::name(&repository(tmp.path(), dir, &[]));
        assert_eq!(name("isbnio").as_deref(), Some("isbnio"));
        assert_eq!(name("Herdr-app").as_deref(), Some("Herdr-app"));
        for generic in ["src", "app", "web", "Docs"] {
            assert_eq!(name(generic), None, "{generic}");
        }
        for unsaid in ["ab", "a-b", ".dotfiles", "a,b,c", "~tmp", "#ops"] {
            assert_eq!(name(unsaid), None, "{unsaid}");
        }
        // A colon can't be in a folder's name on Windows: ask `term`.
        assert!(!term("x:yz"));
        // A folder in no repository has no name to give: it is anything.
        assert_eq!(super::name(&dir(tmp.path(), "Downloads")), None);
    }

    /// A stand-in for the model: counts what it is asked, and learns
    /// `terms`, or nothing.
    fn extract(terms: Option<&[&str]>, asked: Arc<AtomicUsize>) -> Extract {
        let terms: Option<Vec<String>> = terms.map(|t| t.iter().map(|s| s.to_string()).collect());
        Arc::new(move |docs: &[PathBuf]| {
            assert!(!docs.is_empty());
            asked.fetch_add(1, Ordering::SeqCst);
            terms.clone()
        })
    }

    #[test]
    fn a_project_s_terms_are_learned_off_the_dictation_and_read_back_after() {
        let tmp = tempfile::tempdir().unwrap();
        let app = repository(tmp.path(), "isbnio", &[("README.md", "# isbn.io")]);
        let asked = Arc::new(AtomicUsize::new(0));
        let cache = tmp.path().join("cache");
        let learner = Learner::new(
            cache.clone(),
            extract(Some(&["ISBN", "MARC"]), asked.clone()),
        );
        let first = learner.learned(&dir(&app, "src")).unwrap();
        assert_eq!(
            (first.lines.as_str(), first.terms),
            ("isbnio", 1),
            "its name alone"
        );
        first.learning.expect("learning").join().unwrap();
        assert_eq!(asked.load(Ordering::SeqCst), 1);
        let files: Vec<_> = fs::read_dir(&cache).unwrap().collect();
        assert_eq!(files.len(), 1, "a file a project");
        let then = learner.learned(&app).unwrap();
        assert_eq!((then.lines.as_str(), then.terms), ("isbnio\nISBN\nMARC", 3));
        assert!(then.learning.is_none(), "learned already");
        // Read back by another, as after a restart.
        let again = Learner::new(cache, extract(None, asked.clone()))
            .learned(&app)
            .unwrap();
        assert_eq!(again.lines, "isbnio\nISBN\nMARC");
        assert!(again.learning.is_none());
        assert_eq!(asked.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn changed_docs_are_learned_again_while_the_last_terms_count() {
        let tmp = tempfile::tempdir().unwrap();
        let app = repository(tmp.path(), "isbnio", &[("README.md", "# isbn.io")]);
        let asked = Arc::new(AtomicUsize::new(0));
        let cache = tmp.path().join("cache");
        let learner = Learner::new(cache.clone(), extract(Some(&["ISBN"]), asked.clone()));
        learner
            .learned(&app)
            .unwrap()
            .learning
            .unwrap()
            .join()
            .unwrap();
        fs::write(app.join("AGENTS.md"), "# Agents").unwrap();
        let learner = Learner::new(cache, extract(Some(&["DNB"]), asked.clone()));
        let stale = learner.learned(&app).unwrap();
        assert_eq!(stale.lines, "isbnio\nISBN", "the last terms, meanwhile");
        stale.learning.expect("learning again").join().unwrap();
        assert_eq!(learner.learned(&app).unwrap().lines, "isbnio\nDNB");
        assert_eq!(asked.load(Ordering::SeqCst), 2);
    }

    /// A project learned by an older callbox, under its docs' stamp alone,
    /// is learned again as this one learns, its docs unchanged.
    #[test]
    fn a_project_learned_another_way_is_learned_again() {
        let tmp = tempfile::tempdir().unwrap();
        let app = repository(tmp.path(), "isbnio", &[("README.md", "# isbn.io")]);
        let cache = tmp.path().join("cache");
        let now = stamp(&docs(&app));
        let before: String = now.lines().skip(1).map(|l| format!("{l}\n")).collect();
        let file = cache.join(file_name(&root(&app)));
        write(&file, &before, &["DNB".into()]).unwrap();
        let asked = Arc::new(AtomicUsize::new(0));
        let learner = Learner::new(cache, extract(Some(&["ISBN"]), asked));
        let stale = learner.learned(&app).unwrap();
        assert_eq!(stale.lines, "isbnio\nDNB", "the last terms, meanwhile");
        stale.learning.expect("learning again").join().unwrap();
        assert_eq!(learner.learned(&app).unwrap().lines, "isbnio\nISBN");
    }

    #[test]
    fn docs_the_model_could_not_read_are_not_asked_about_again_until_they_change() {
        let tmp = tempfile::tempdir().unwrap();
        let app = repository(tmp.path(), "isbnio", &[("README.md", "# isbn.io")]);
        let asked = Arc::new(AtomicUsize::new(0));
        let learner = Learner::new(tmp.path().join("cache"), extract(None, asked.clone()));
        learner
            .learned(&app)
            .unwrap()
            .learning
            .unwrap()
            .join()
            .unwrap();
        let then = learner.learned(&app).unwrap();
        assert_eq!(then.lines, "isbnio");
        assert!(then.learning.is_none());
        fs::write(app.join("README.md"), "# isbn.io, again").unwrap();
        learner
            .learned(&app)
            .unwrap()
            .learning
            .unwrap()
            .join()
            .unwrap();
        assert_eq!(asked.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn a_folder_with_no_docs_and_no_name_learns_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let asked = Arc::new(AtomicUsize::new(0));
        let learner = Learner::new(
            tmp.path().join("cache"),
            extract(Some(&["X"]), asked.clone()),
        );
        assert!(learner.learned(&dir(tmp.path(), "Downloads")).is_none());
        let src = repository(tmp.path(), "src", &[]);
        assert!(learner.learned(&src).is_none());
        // A name alone, with no docs to learn from.
        let bare = repository(tmp.path(), "nearfine", &[]);
        let learned = learner.learned(&bare).unwrap();
        assert_eq!(learned.lines, "nearfine");
        assert!(learned.learning.is_none());
        assert_eq!(asked.load(Ordering::SeqCst), 0);
        assert!(!tmp.path().join("cache").exists());
    }

    /// What the model gives is kept only as a vocabulary file can read it
    /// back: a term a line, each once, no more than `MOST`.
    #[test]
    fn what_is_learned_is_kept_as_terms_alone() {
        let tmp = tempfile::tempdir().unwrap();
        let app = repository(tmp.path(), "isbnio", &[("README.md", "# isbn.io")]);
        let mut terms = vec![
            "  ISBN ",
            "",
            "   ",
            "a, b",
            "x: y",
            "# heading",
            "~girls",
            "isbn",
            "MARC",
            "Isbnio",
            // Lines of their own to a vocabulary file, as many terms.
            "A\u{2028}B\u{2028}C",
            "D\u{85}E",
            "F\u{0B}G",
        ];
        let many: Vec<String> = (0..40).map(|i| format!("Term{i}")).collect();
        terms.extend(many.iter().map(String::as_str));
        let asked = Arc::new(AtomicUsize::new(0));
        let learner = Learner::new(tmp.path().join("cache"), extract(Some(&terms), asked));
        learner
            .learned(&app)
            .unwrap()
            .learning
            .unwrap()
            .join()
            .unwrap();
        let learned = learner.learned(&app).unwrap();
        let lines: Vec<&str> = learned.lines.lines().collect();
        assert_eq!(&lines[..5], ["isbnio", "ISBN", "MARC", "Term0", "Term1"]);
        // Its name, and the 25 kept but the one that is its name again.
        assert_eq!(lines.len(), MOST, "{lines:?}");
        let vocabulary = crate::vocabulary::Vocabulary::layered("", &learned.lines, "");
        assert_eq!(vocabulary.terms().len(), MOST, "as many as it read back");
        // A project's file, however it came to hold more, is read back as
        // `MOST` terms at most, and its name.
        let file = fs::read_dir(tmp.path().join("cache"))
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        let more: String = (0..40).map(|i| format!("More{i}\nA\u{2028}B\n")).collect();
        let kept = fs::read_to_string(&file).unwrap();
        fs::write(&file, kept + &more).unwrap();
        let read = learner.learned(&app).unwrap();
        // The 25 it wrote, one of them its name.
        assert_eq!(read.terms, MOST);
        assert!(!read.lines.contains("More"));
        assert!(!read.lines.contains('\u{2028}'));
        assert_eq!(learned.terms, MOST);
    }

    /// Commands that stand in for the menu bar: each prints `out` and
    /// exits with `code`, or hangs.
    #[cfg(unix)]
    fn app(dir: &Path, name: &str, script: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join(name);
        fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    #[test]
    #[cfg(unix)]
    fn the_menu_bar_is_asked_with_the_docs_and_prints_a_term_a_line() {
        let tmp = tempfile::tempdir().unwrap();
        let said = tmp.path().join("said");
        let script = format!(
            "printf '%s\\n' \"$@\" > {:?}\nprintf 'ISBN\\n\\n  MARC \\nDNB\\n'",
            said.to_str().unwrap()
        );
        let menu_bar = app(tmp.path(), "CallboxMenuBar", &script);
        let docs = [tmp.path().join("AGENTS.md"), tmp.path().join("README.md")];
        let soon = Instant::now() + std::time::Duration::from_secs(5);
        let terms = ask(&menu_bar, &docs, &|_| true, soon).unwrap();
        assert_eq!(terms, ["ISBN", "MARC", "DNB"]);
        let args = fs::read_to_string(&said).unwrap();
        assert_eq!(
            args,
            format!(
                "--extract-vocab\n{}\n{}\n",
                docs[0].display(),
                docs[1].display()
            )
        );
        let failed = app(tmp.path(), "failed", "echo ISBN; exit 1");
        assert_eq!(ask(&failed, &docs, &|_| true, soon), None, "it failed");
    }

    /// What callbox runs has its grants: a menu bar not signed as callbox
    /// is never run, and one that hangs is killed.
    #[test]
    #[cfg(unix)]
    fn a_menu_bar_untrusted_or_hung_learns_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let hung = app(tmp.path(), "hung", "sleep 5");
        let docs = [tmp.path().join("README.md")];
        let started = Instant::now();
        let later = started + std::time::Duration::from_secs(5);
        assert_eq!(ask(&hung, &docs, &|_| false, later), None);
        assert!(
            started.elapsed() < std::time::Duration::from_secs(1),
            "never run"
        );
        let soon = Instant::now() + std::time::Duration::from_millis(200);
        assert_eq!(ask(&hung, &docs, &|_| true, soon), None);
        assert!(
            started.elapsed() < std::time::Duration::from_secs(2),
            "killed"
        );
    }

    /// A test's binary has no menu bar beside it, so nothing it runs
    /// learns with the real one.
    #[test]
    fn a_test_has_no_menu_bar_to_learn_with() {
        assert!(system().is_none());
    }
}
