//! Settings. `voice`, `volume`, `quiet_hours` and `character` come from the `[speech]`
//! table of `$XDG_CONFIG_HOME/callbox/config.toml`
//! (`~/.config/callbox/config.toml` when unset, macOS included), which the
//! daemon reads again whenever it changes (see `project`). A
//! `[projects."<dir>"]` entry in it can change the `voice` for the agents
//! working in that directory, and list a `vocabulary` of the project's
//! own, lines as `vocabulary.txt` holds them, which they are spoken with
//! and listen hears what is dictated there with; an `[agents.<name>]`
//! entry can change the voice for the agent of that name. The rest are
//! fixed. A bad value never stops say: it is logged and that key keeps
//! the value beneath it. The vocabulary sits
//! beside that file (see `vocabulary`). listen reads the same two files:
//! what is there for it alone, its `[dictation]` table, is left as it is.

use crate::mute::Window;
use crate::settings::{self, SETTINGS};
use crate::vocabulary::{Respelling, Vocabulary};
use crate::voices::{self, Voice};
#[cfg(test)]
use common::project::expand_on;
use common::project::{ESCAPE, expand};
use std::borrow::Cow;
use std::ops::Range;
use std::path::{MAIN_SEPARATOR, Path, PathBuf};
use std::sync::Arc;

pub const DEFAULT_VOLUME: f64 = 0.8;
pub const MIN_VOLUME: f64 = 0.1;
pub const MAX_VOLUME: f64 = 1.0;

/// The table of project entries in the user file.
pub const PROJECTS: &str = "projects";

/// The key, in a project's entry, for the vocabulary of its own: a list
/// of lines, each as `vocabulary.txt` holds one.
pub const VOCABULARY: &str = "vocabulary";

/// The table of agent entries in the user file.
pub const AGENTS: &str = "agents";

/// The table of say's user settings, named for the part as users know
/// it.
pub const SPEECH: &str = "speech";

/// listen's table in the user file, its `listen::config::TABLE`, read
/// past here without a warning.
pub const DICTATION: &str = "dictation";

/// The key, in `[speech]`, for the character agents speak in, in place
/// of `mcp::PERSONA`.
pub const CHARACTER: &str = "character";

/// The most characters a character may have.
pub const MAX_CHARACTER: usize = 500;

/// How an agent's replies are spoken. A project or an agent can change
/// the voice.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Settings {
    pub voice: &'static Voice,
    /// How loud speech plays, 1.0 being the loudest say plays it.
    pub volume: f64,
    /// The hours of every day agents are muted in, if any.
    pub quiet_hours: Option<Window>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            voice: voices::default_voice(),
            volume: DEFAULT_VOLUME,
            quiet_hours: None,
        }
    }
}

impl Settings {
    /// These settings with each key `file` sets replaced.
    pub fn overlay(self, file: Overrides) -> Self {
        Self {
            voice: file.voice.unwrap_or(self.voice),
            volume: file.volume.unwrap_or(self.volume),
            quiet_hours: file.quiet_hours.unwrap_or(self.quiet_hours),
        }
    }
}

/// The keys one table sets: the user file's `[speech]`, a project entry
/// or an agent entry. A key it leaves out, or sets to something unusable, is
/// `None` and keeps the value beneath it. A project or agent entry sets
/// only `voice`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Overrides {
    pub voice: Option<&'static Voice>,
    pub volume: Option<f64>,
    /// `Some(None)` where the table turns them off.
    pub quiet_hours: Option<Option<Window>>,
}

impl Overrides {
    /// A requested `voice` and `volume`, checked as a file's are, or why
    /// one is unusable. A number out of range is refused, not clamped.
    pub fn new(voice: Option<&str>, volume: Option<f64>) -> Result<Self, String> {
        Ok(Self {
            voice: voice.map(settings::voice).transpose()?,
            volume: volume.map(|n| settings::VOLUME.number(n)).transpose()?,
            quiet_hours: None,
        })
    }

    /// The keys `table` sets, and a warning naming the key and the problem
    /// for each value it cannot use. `base` is what the table overlays, so
    /// what an unusable value falls back to. A `project` entry takes only
    /// the settings a project may set. `other` ends the warning for a key
    /// it cannot take.
    fn parse(
        table: &toml::Table,
        base: Settings,
        project: bool,
        other: &str,
    ) -> (Self, Vec<String>) {
        let mut file = Self::default();
        let mut warnings = Vec::new();
        for (key, item) in table {
            let found = settings::find(key).filter(|s| s.per_project || !project);
            let Some(setting) = found else {
                warnings.push(format!("{key}: {other}"));
                continue;
            };
            let (value, warning) = setting.parse(item, setting.of(&base));
            if let Some(value) = value {
                setting.put(&mut file, value);
            }
            warnings.extend(warning);
        }
        (file, warnings)
    }
}

/// A `[projects."<dir>"]` entry: how agents working in `dir`, or under it,
/// sound.
#[derive(Debug, Clone, PartialEq)]
pub struct Project {
    /// The directory as written in the file, such as `~/code/website`.
    pub dir: String,
    /// `dir` with `~` expanded, canonical when it exists.
    pub path: PathBuf,
    pub overrides: Overrides,
    /// How its own vocabulary's terms are spoken, each as its respelling,
    /// before the user's vocabulary is read.
    pub said: Arc<[Respelling]>,
}

impl Project {
    /// The entries `projects` holds, `~` in them expanded against `home`,
    /// each warning about a value falling back to `user`. Anything unusable
    /// is warned about in `warnings` and ignored.
    fn parse_all(
        projects: toml::Value,
        user: Settings,
        home: Option<&Path>,
        warnings: &mut Vec<String>,
    ) -> Vec<Self> {
        let toml::Value::Table(projects) = projects else {
            warnings.push(format!(
                "{PROJECTS}: expected a table, found {}; ignored",
                projects.type_str()
            ));
            return Vec::new();
        };
        let other = format!(
            "only {} and {VOCABULARY} can be set per project; ignored",
            per_project()
        );
        let mut entries = Vec::new();
        for (dir, entry) in projects {
            let name = format!("{PROJECTS}.{}", quoted(cfg!(windows), &dir));
            let path = match expand(&dir, home) {
                Ok(path) => path,
                Err(e) => {
                    warnings.push(format!("{name}: {e}; ignored"));
                    continue;
                }
            };
            let toml::Value::Table(mut entry) = entry else {
                warnings.push(format!(
                    "{name}: expected a table, found {}; ignored",
                    entry.type_str()
                ));
                continue;
            };
            let (said, found) = entry.remove(VOCABULARY).map(said).unwrap_or_default();
            warnings.extend(
                found
                    .into_iter()
                    .map(|w| format!("{name}.{VOCABULARY}: {w}")),
            );
            let (overrides, found) = Overrides::parse(&entry, user, true, &other);
            warnings.extend(found.into_iter().map(|w| format!("{name}.{w}")));
            entries.push(Self {
                dir,
                path: std::fs::canonicalize(&path).unwrap_or(path),
                overrides,
                said: said.into(),
            });
        }
        entries
    }
}

/// How the terms of `lines`, a project's `vocabulary`, are spoken, and a
/// warning for each thing wrong with it. The lines are listen's to hear
/// with too, so only what speech cannot use of them is warned about.
fn said(lines: toml::Value) -> (Vec<Respelling>, Vec<String>) {
    let toml::Value::Array(lines) = lines else {
        let found = lines.type_str();
        return (
            Vec::new(),
            vec![format!(
                "expected a list of lines, each as in {}, found {found}; ignored",
                crate::vocabulary::FILE
            )],
        );
    };
    let mut warnings = Vec::new();
    let mut text = String::new();
    for (i, line) in lines.iter().enumerate() {
        match line.as_str() {
            Some(line) => {
                text.push_str(line);
                text.push('\n');
            }
            None => warnings.push(format!(
                "line {}: expected a string, found {}; ignored",
                i + 1,
                line.type_str()
            )),
        }
    }
    let (said, found) = crate::vocabulary::respellings(&text);
    warnings.extend(found);
    (said, warnings)
}

/// An `[agents.<name>]` entry: how the agent named exactly `name` sounds,
/// wherever it works. Its name is the agent name as `/health` reports it
/// (an MCP client name, else the command's, else its process name).
#[derive(Debug, Clone, PartialEq)]
pub struct Agent {
    pub name: String,
    pub overrides: Overrides,
}

impl Agent {
    /// The entries `agents` holds, each warning about a value falling
    /// back to `user`. Anything unusable is warned about in `warnings`
    /// and ignored. Unlike a project, a name is matched exactly and needs
    /// no expanding or canonicalising.
    fn parse_all(agents: toml::Value, user: Settings, warnings: &mut Vec<String>) -> Vec<Self> {
        let toml::Value::Table(agents) = agents else {
            warnings.push(format!(
                "{AGENTS}: expected a table, found {}; ignored",
                agents.type_str()
            ));
            return Vec::new();
        };
        let other = format!("only {} can be set per agent; ignored", per_project());
        let mut entries = Vec::new();
        for (name, entry) in agents {
            let key = format!("{AGENTS}.{name}");
            let toml::Value::Table(entry) = entry else {
                warnings.push(format!(
                    "{key}: expected a table, found {}; ignored",
                    entry.type_str()
                ));
                continue;
            };
            let (overrides, found) = Overrides::parse(&entry, user, true, &other);
            warnings.extend(found.into_iter().map(|w| format!("{key}.{w}")));
            entries.push(Self { name, overrides });
        }
        entries
    }
}

/// The keys a project or an agent can set, as a list: "voice".
fn per_project() -> String {
    let keys: Vec<_> = SETTINGS
        .iter()
        .filter(|s| s.per_project)
        .map(|s| s.key)
        .collect();
    match keys.split_last() {
        Some((last, [])) => last.to_string(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
        None => String::new(),
    }
}

/// A project's key as a warning names it: as the file writes one, in
/// double quotes. On Windows a key with a `\` in it goes in the single
/// quotes that take one as it is, where they can hold the key.
fn quoted(windows: bool, dir: &str) -> String {
    let unheld = |c: char| c == '\'' || c.is_control();
    if windows && dir.contains('\\') && !dir.contains(unheld) {
        format!("'{dir}'")
    } else {
        format!("{dir:?}")
    }
}

/// Why `text` is not TOML, as `settings::invalid` puts it. On Windows,
/// where the parser stopped after a `\`, it also says how a path is
/// written.
pub fn invalid(text: &str, span: Option<Range<usize>>, message: &str) -> String {
    invalid_on(cfg!(windows), text, span, message)
}

/// As `invalid`, as Windows has it when `windows`.
fn invalid_on(windows: bool, text: &str, span: Option<Range<usize>>, message: &str) -> String {
    // The line the parser stopped on, up to where it did.
    let line = span
        .as_ref()
        .and_then(|span| text.get(..span.start))
        .and_then(|before| before.rsplit('\n').next());
    let escape = windows && line.is_some_and(|line| line.contains('\\'));
    let invalid = settings::invalid(text, span, message);
    if escape {
        format!("{invalid}; {ESCAPE}")
    } else {
        invalid
    }
}

/// `path` without the `\\?\` that `canonicalize` puts before it on
/// Windows, which no message should show. The same path elsewhere, and
/// where that is not all there is to take off: see `unverbatim`.
pub fn plain(path: &Path) -> Cow<'_, Path> {
    #[cfg(windows)]
    if let Some(plain) = path.to_str().and_then(unverbatim) {
        return Cow::Owned(plain.into());
    }
    Cow::Borrowed(path)
}

/// A Windows path without the `\\?\` before its drive or its share:
/// `\\?\C:\code` is `C:\code`, and `\\?\UNC\host\share` is
/// `\\host\share`. `None` for a path that starts any other way.
#[cfg(any(windows, test))]
fn unverbatim(path: &str) -> Option<String> {
    let rest = path.strip_prefix(r"\\?\")?;
    if let Some(share) = rest.strip_prefix(r"UNC\") {
        return Some(format!(r"\\{share}"));
    }
    let drive = match rest.as_bytes() {
        [letter, b':'] | [letter, b':', b'\\', ..] => letter.is_ascii_alphabetic(),
        _ => false,
    };
    drive.then(|| rest.to_string())
}

/// `path` from `~` when it is under `home`, as project keys are written
/// and paths shown: `~/code/website`, or `~` for home itself. On Windows
/// `~\code\website`, as paths are written there, without the `\\?\` a
/// canonical one starts with.
pub fn tilde(path: &Path, home: Option<&Path>) -> String {
    let path = plain(path);
    match home.and_then(|home| path.strip_prefix(home).ok()) {
        Some(rest) if rest.as_os_str().is_empty() => "~".into(),
        Some(rest) => format!("~{MAIN_SEPARATOR}{}", rest.display()),
        None => path.display().to_string(),
    }
}

#[derive(Debug, Clone)]
pub struct Config {
    /// `CALLBOX_PORT` moves the daemon, and every command that talks to it,
    /// off 8642, so tests and a development daemon never reach the user's
    /// own.
    pub port: u16,
    pub voice: &'static Voice,
    /// How loud speech plays, 1.0 being the loudest say plays it.
    pub volume: f64,
    /// The hours of every day agents are muted in, if any.
    pub quiet_hours: Option<Window>,
    pub speak_max_chars: usize,
    /// The user's vocabulary. The defaults have none.
    pub vocabulary: Vocabulary,
    /// The project entries, each over `voice`.
    pub projects: Vec<Project>,
    /// The agent entries, each over `voice`, and over a matching
    /// project's too.
    pub agents: Vec<Agent>,
    /// The character agents speak in, written by the user; `None` for
    /// `mcp::PERSONA`.
    pub character: Option<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            port: common::DEFAULT_PORT,
            voice: voices::default_voice(),
            volume: DEFAULT_VOLUME,
            quiet_hours: None,
            speak_max_chars: 600,
            vocabulary: Vocabulary::default(),
            projects: Vec::new(),
            agents: Vec::new(),
            character: None,
        }
    }
}

impl Config {
    pub fn base_url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    /// The user settings, before any project's.
    pub fn settings(&self) -> Settings {
        Settings {
            voice: self.voice,
            volume: self.volume,
            quiet_hours: self.quiet_hours,
        }
    }

    /// The defaults with the config file's settings applied, logging every
    /// problem with it, and the user's vocabulary. No file means the
    /// defaults. The user's voices are found first, so the file can name
    /// one.
    pub fn load() -> Self {
        voices::scan(&common::paths::voices_dir());
        let vocabulary = Vocabulary::user();
        let config = path().map_or_else(Self::default, |path| {
            let (config, warnings) = Self::read(&path);
            for warning in warnings {
                tracing::warn!("config {}: {warning}", path.display());
            }
            config
        });
        Self {
            vocabulary,
            port: common::port(),
            ..config
        }
    }

    /// The settings in the file at `path`; the defaults when there is no
    /// file.
    fn read(path: &Path) -> (Self, Vec<String>) {
        match read_text(path) {
            Ok(text) => Self::parse(&text, home().as_deref()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Self::default(), Vec::new()),
            Err(e) => (
                Self::default(),
                vec![format!("cannot read it ({e}); using the defaults")],
            ),
        }
    }

    /// The defaults with `text`'s settings applied, and its project
    /// entries, `~` in them expanded against `home` and each directory
    /// canonicalised when it exists; and a warning naming the key and the
    /// problem for each one it cannot use. The canonicalising blocks on
    /// the file system, one call per entry.
    pub fn parse(text: &str, home: Option<&Path>) -> (Self, Vec<String>) {
        let mut table = match text.parse::<toml::Table>() {
            Ok(table) => table,
            Err(e) => {
                let invalid = invalid(text, e.span(), e.message());
                return (
                    Self::default(),
                    vec![format!("{invalid}; using the defaults")],
                );
            }
        };
        const UNKNOWN: &str = "unknown key, ignored";
        let mut warnings = Vec::new();
        let mut speech = match table.remove(SPEECH) {
            None => toml::Table::new(),
            Some(toml::Value::Table(speech)) => speech,
            Some(other) => {
                warnings.push(format!(
                    "{SPEECH}: expected a table, found {}; ignored",
                    other.type_str()
                ));
                toml::Table::new()
            }
        };
        let projects = table.remove(PROJECTS);
        let agents = table.remove(AGENTS);
        table.remove(DICTATION);
        let written = speech.remove(CHARACTER);
        let defaults = Settings::default();
        let (file, found) = Overrides::parse(&speech, defaults, false, UNKNOWN);
        warnings.extend(found.into_iter().map(|w| format!("{SPEECH}.{w}")));
        let character = written.and_then(|item| {
            let text = item.as_str().ok_or_else(|| {
                format!("{CHARACTER}: expected a string, found {}", item.type_str())
            });
            text.and_then(character)
                .map_err(|e| warnings.push(format!("{SPEECH}.{e}; using the default")))
                .ok()
                .flatten()
        });
        warnings.extend(table.keys().map(|key| format!("{key}: {UNKNOWN}")));
        let user = defaults.overlay(file);
        let projects = projects
            .map(|projects| Project::parse_all(projects, user, home, &mut warnings))
            .unwrap_or_default();
        let agents = agents
            .map(|agents| Agent::parse_all(agents, user, &mut warnings))
            .unwrap_or_default();
        let Settings {
            voice,
            volume,
            quiet_hours,
        } = user;
        let config = Self {
            voice,
            volume,
            quiet_hours,
            projects,
            agents,
            character,
            ..Self::default()
        };
        (config, warnings)
    }
}

/// `text` as a character: its spaces and line breaks run together into
/// one space each, as it reads in the instructions; `None` for an empty
/// one or `mcp::PERSONA`, the default; or why it is too long.
pub fn character(text: &str) -> Result<Option<String>, String> {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let n = text.chars().count();
    if n > MAX_CHARACTER {
        Err(format!(
            "{CHARACTER}: {n} characters, over the {MAX_CHARACTER} it can be"
        ))
    } else if text.is_empty() || text == crate::mcp::PERSONA {
        Ok(None)
    } else {
        Ok(Some(text))
    }
}

/// The text of the user file at `path`, without the byte order mark an
/// editor on Windows may start one with. A file in UTF-16, as PowerShell
/// 5's `>` writes one, is an error saying so and how to fix it.
pub fn read_text(path: &Path) -> std::io::Result<String> {
    decode(std::fs::read(path)?)
        .map_err(|why| std::io::Error::new(std::io::ErrorKind::InvalidData, why))
}

/// The text `bytes` are in UTF-8, less a byte order mark; or why they are
/// none, put as `read_to_string` puts it but for UTF-16.
fn decode(bytes: Vec<u8>) -> Result<String, &'static str> {
    if bytes.starts_with(&[0xFF, 0xFE]) || bytes.starts_with(&[0xFE, 0xFF]) {
        return Err("it is UTF-16, as PowerShell's > writes it; save it as UTF-8");
    }
    let mut text = String::from_utf8(bytes).map_err(|_| "stream did not contain valid UTF-8")?;
    if text.starts_with('\u{FEFF}') {
        text.drain(..'\u{FEFF}'.len_utf8());
    }
    Ok(text)
}

/// `config.toml` in callbox's config directory (see `common::paths`).
pub fn path() -> Option<PathBuf> {
    Some(common::paths::config_file())
}

/// The user's home directory, which `~` stands for.
pub fn home() -> Option<PathBuf> {
    Some(common::paths::home())
}

/// callbox's config directory (see `common::paths`).
pub fn dir() -> Option<PathBuf> {
    Some(common::paths::config_dir())
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: &str = "/Users/me";

    /// An absolute directory in this platform's form, existing nowhere.
    const ABSOLUTE: &str = if cfg!(windows) {
        r"C:\nowhere\api"
    } else {
        "/nowhere/api"
    };

    /// `text` parsed with `HOME` as the home directory.
    fn parse(text: &str) -> (Config, Vec<String>) {
        Config::parse(text, Some(Path::new(HOME)))
    }

    #[test]
    fn defaults_match_spec() {
        let c = Config::default();
        assert_eq!(c.port, 8642);
        assert_eq!(c.voice.id, "charles");
        assert_eq!(c.volume, 0.8);
        assert_eq!(c.speak_max_chars, 600);
        assert!(c.vocabulary.terms().is_empty());
        assert_eq!(c.base_url(), "http://127.0.0.1:8642");
    }

    #[test]
    fn a_missing_or_empty_file_means_the_defaults_without_warnings() {
        let dir = tempfile::tempdir().unwrap();
        let (c, warnings) = Config::read(&dir.path().join("config.toml"));
        assert_eq!((c.voice.id, c.volume), ("charles", 0.8));
        assert!(warnings.is_empty(), "{warnings:?}");

        let (c, warnings) = parse("");
        assert_eq!((c.voice.id, c.volume), ("charles", 0.8));
        assert!(warnings.is_empty(), "{warnings:?}");
    }

    #[test]
    fn an_unreadable_file_warns_and_uses_the_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let (c, warnings) = Config::read(dir.path());
        assert_eq!((c.voice.id, c.volume), ("charles", 0.8));
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(warnings[0].starts_with("cannot read it"), "{warnings:?}");
    }

    /// Notepad may start a file with one, and PowerShell 5 does whenever
    /// it is told to write UTF-8.
    #[test]
    fn a_user_file_is_read_without_its_byte_order_mark() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("config.toml");
        std::fs::write(&file, "\u{FEFF}[speech]\r\nvolume = 0.5\r\n").unwrap();
        assert_eq!(read_text(&file).unwrap(), "[speech]\r\nvolume = 0.5\r\n");
        let (c, warnings) = Config::read(&file);
        assert_eq!(c.volume, 0.5);
        assert!(warnings.is_empty(), "{warnings:?}");

        std::fs::write(&file, "volume = 0.6\n").unwrap();
        assert_eq!(read_text(&file).unwrap(), "volume = 0.6\n", "none to lose");
        let missing = read_text(&dir.path().join("missing")).unwrap_err();
        assert_eq!(missing.kind(), std::io::ErrorKind::NotFound);
    }

    /// PowerShell 5's `>` writes UTF-16, little end first.
    #[test]
    fn a_file_in_utf16_says_so_and_how_to_fix_it() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("config.toml");
        let units = "\u{FEFF}volume = 0.5\r\n".encode_utf16();
        std::fs::write(&file, units.flat_map(u16::to_le_bytes).collect::<Vec<_>>()).unwrap();
        let (c, warnings) = Config::read(&file);
        assert_eq!(
            warnings,
            [
                "cannot read it (it is UTF-16, as PowerShell's > writes it; save it as UTF-8); using the defaults"
            ]
        );
        assert_eq!(c.volume, 0.8, "the default");

        let units = "\u{FEFF}volume = 0.5\n".encode_utf16();
        std::fs::write(&file, units.flat_map(u16::to_be_bytes).collect::<Vec<_>>()).unwrap();
        let big = read_text(&file).unwrap_err();
        assert!(big.to_string().starts_with("it is UTF-16"), "{big}");

        // Any other bytes that are not UTF-8 read as they always have.
        std::fs::write(&file, [b's', 0xFF, b'p']).unwrap();
        let other = read_text(&file).unwrap_err();
        assert_eq!(other.kind(), std::io::ErrorKind::InvalidData);
        assert_eq!(other.to_string(), "stream did not contain valid UTF-8");
        assert_eq!(
            other.to_string(),
            std::fs::read_to_string(&file).unwrap_err().to_string()
        );
    }

    #[test]
    fn a_valid_file_sets_voice_and_volume() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("config.toml");
        std::fs::write(
            &file,
            "# comment\n[speech]\nvoice = \"eve\"  # Eve\nvolume = 0.5\n",
        )
        .unwrap();
        let (c, warnings) = Config::read(&file);
        assert_eq!((c.voice.id, c.volume), ("eve", 0.5));
        assert!(warnings.is_empty(), "{warnings:?}");

        let (c, warnings) = parse("[speech]\nvolume = 1");
        assert_eq!(c.volume, 1.0, "an integer is a volume too");
        assert!(warnings.is_empty(), "{warnings:?}");
        let (c, _) = parse("[speech]\nvolume = 0.1\nvoice = \"paul\"");
        assert_eq!((c.voice.id, c.volume), ("paul", 0.1));
        assert_eq!(parse("[speech]\nvolume = 1.0").0.volume, 1.0);
    }

    #[test]
    fn quiet_hours_are_a_window_of_the_day_or_off() {
        let (c, warnings) = parse("[speech]\nquiet_hours = \"22:00-07:00\"");
        assert_eq!(c.quiet_hours, crate::mute::hours("22:00-07:00").unwrap());
        assert!(c.quiet_hours.is_some());
        assert_eq!(c.settings().quiet_hours, c.quiet_hours);
        assert!(warnings.is_empty(), "{warnings:?}");

        for text in ["", "[speech]\nquiet_hours = \"off\""] {
            let (c, warnings) = parse(text);
            assert_eq!(c.quiet_hours, None, "{text}");
            assert!(warnings.is_empty(), "{warnings:?}");
        }

        let (c, warnings) = parse("[speech]\nquiet_hours = \"soon\"\nvolume = 0.5");
        assert_eq!((c.quiet_hours, c.volume), (None, 0.5));
        assert_eq!(
            warnings,
            [
                "speech.quiet_hours: \"soon\" is neither off nor a window of the day; try 22:00-07:00; using off"
            ]
        );
        let (_, warnings) = parse("[speech]\nquiet_hours = 22");
        assert_eq!(
            warnings,
            ["speech.quiet_hours: expected a string, found integer; using off"]
        );
        let (_, warnings) = parse("[agents.codex]\nquiet_hours = \"22:00-07:00\"");
        assert_eq!(warnings.len(), 1, "an agent has none: {warnings:?}");
    }

    #[test]
    fn any_voice_is_a_voice_whatever_its_language() {
        for id in ["estelle", "alba", "azelma"] {
            let (c, warnings) = parse(&format!("[speech]\nvoice = \"{id}\""));
            assert_eq!(c.voice.id, id);
            assert!(warnings.is_empty(), "{warnings:?}");
        }
        let (c, _) = parse("[speech]\nvoice = \"estelle\"");
        assert_eq!(c.voice.language, Some(crate::language::Language::French));
    }

    #[test]
    fn a_user_voice_set_in_the_file_is_the_voice() {
        let voices = tempfile::tempdir().unwrap();
        std::fs::create_dir(voices.path().join("config-me")).unwrap();
        assert_eq!(voices::scan(voices.path()), 1);
        let (c, warnings) = parse("[speech]\nvoice = \"config-me\"");
        assert_eq!(c.settings().voice.id, "config-me");
        assert!(warnings.is_empty(), "{warnings:?}");
    }

    #[test]
    fn a_bad_voice_warns_and_keeps_the_default_voice_only() {
        for text in [
            "[speech]\nvoice = \"xx_nobody\"\nvolume = 0.5",
            "[speech]\nvoice = \"ff_nobody\"\nvolume = 0.5",
            "[speech]\nvoice = \"CHARLES\"\nvolume = 0.5",
            "[speech]\nvoice = 3\nvolume = 0.5",
            "[speech]\nvoice = [\"eve\"]\nvolume = 0.5",
        ] {
            let (c, warnings) = parse(text);
            assert_eq!(c.voice.id, "charles", "{text}");
            assert_eq!(c.volume, 0.5, "other keys still apply: {text}");
            assert_eq!(warnings.len(), 1, "{text}: {warnings:?}");
            assert!(warnings[0].starts_with("speech.voice: "), "{warnings:?}");
            assert!(warnings[0].ends_with("using charles"), "{warnings:?}");
        }
        let (_, warnings) = parse("[speech]\nvoice = \"ff_nobody\"");
        assert!(warnings[0].contains("\"ff_nobody\" is not a voice"));
        let (_, warnings) = parse("[speech]\nvoice = 3");
        assert!(warnings[0].contains("expected a string, found integer"));
    }

    /// A file written before say spoke through Pocket names a Kokoro
    /// voice, `bf_emma` most of all, its default.
    #[test]
    fn a_removed_voice_warns_and_falls_back_rather_than_erroring() {
        let (c, warnings) = parse("[speech]\nvoice = \"bf_emma\"");
        assert_eq!(c.voice.id, "charles");
        assert_eq!(
            warnings,
            ["speech.voice: \"bf_emma\" is not a voice (see `callbox config`); using charles"]
        );

        let (c, warnings) = parse(
            "[speech]\nvoice = \"eve\"\n\n[projects.\"~/code/website\"]\nvoice = \"af_heart\"\n",
        );
        assert_eq!(
            c.projects[0].overrides.voice, None,
            "falls back to the user voice, not an error"
        );
        assert_eq!(
            warnings,
            [
                "projects.\"~/code/website\".voice: \"af_heart\" is not a voice (see `callbox config`); using eve"
            ]
        );
    }

    /// A file written while callbox offered the 8 voices cloned from
    /// Kokoro's may name one anywhere a voice goes: each falls back as an
    /// id callbox never knew does.
    #[test]
    fn a_dropped_voice_warns_and_falls_back_wherever_it_is_named() {
        for id in [
            "emma", "heart", "bella", "nicole", "siwis", "alex", "dora", "sara",
        ] {
            let (c, warnings) = parse(&format!(
                "[speech]\nvoice = \"{id}\"\n\n[projects.\"~/code/website\"]\nvoice = \"{id}\"\n\n[agents.codex]\nvoice = \"{id}\"\n"
            ));
            assert_eq!(c.voice.id, "charles", "{id}");
            assert_eq!(c.projects[0].overrides.voice, None, "{id}");
            assert_eq!(c.agents[0].overrides.voice, None, "{id}");
            let not = format!("\"{id}\" is not a voice (see `callbox config`); using charles");
            assert_eq!(
                warnings,
                [
                    format!("speech.voice: {not}"),
                    format!("projects.\"~/code/website\".voice: {not}"),
                    format!("agents.codex.voice: {not}"),
                ]
            );
        }
    }

    #[test]
    fn a_number_out_of_range_is_clamped_with_a_warning() {
        for (text, want) in [
            ("volume = 2.0", 1.0),
            ("volume = 0.01", 0.1),
            ("volume = -1", 0.1),
            ("volume = inf", 1.0),
            ("volume = -inf", 0.1),
        ] {
            let (c, warnings) = parse(&format!("[speech]\n{text}"));
            assert_eq!(c.volume, want, "{text}");
            assert_eq!(warnings.len(), 1, "{text}: {warnings:?}");
            assert!(warnings[0].starts_with("speech.volume: "), "{warnings:?}");
            assert!(warnings[0].contains("outside 0.1 to 1.0"), "{warnings:?}");
        }
    }

    #[test]
    fn a_number_that_is_not_one_warns_and_keeps_the_default() {
        for text in ["volume = \"loud\"", "volume = nan", "volume = true"] {
            let (c, warnings) = parse(&format!("[speech]\n{text}\nvoice = \"mary\""));
            assert_eq!(c.volume, 0.8, "{text}");
            assert_eq!(c.voice.id, "mary", "other keys still apply: {text}");
            assert_eq!(warnings.len(), 1, "{text}: {warnings:?}");
            assert!(warnings[0].starts_with("speech.volume: "), "{warnings:?}");
            assert!(warnings[0].ends_with("using 0.8"), "{warnings:?}");
        }
    }

    #[test]
    fn a_volume_is_read_and_clamped_into_its_range() {
        assert_eq!(parse("").0.volume, 0.8, "0.8 by default");
        assert_eq!(parse("[speech]\nvolume = 0.5").0.volume, 0.5);
        for (text, want) in [("volume = 2", 1.0), ("volume = 0", 0.1)] {
            let (c, warnings) = parse(&format!("[speech]\n{text}"));
            assert_eq!(c.volume, want, "{text}");
            assert_eq!(warnings.len(), 1, "{text}: {warnings:?}");
            assert!(warnings[0].starts_with("speech.volume: "), "{warnings:?}");
            assert!(warnings[0].contains("outside 0.1 to 1.0"), "{warnings:?}");
        }
    }

    #[test]
    fn unknown_keys_are_warned_about_and_ignored() {
        let (c, warnings) = parse("[speech]\nvoice = \"jane\"\npitch = 3\n[extra]\nx = 1");
        assert_eq!(c.voice.id, "jane");
        assert_eq!(
            warnings,
            [
                "speech.pitch: unknown key, ignored",
                "extra: unknown key, ignored"
            ]
        );
    }

    /// A setting at the top of the file, where speech's were before they
    /// had a table, or one of listen's old table, is unknown, as any
    /// other key is; so is a setting removed since, such as `speed`.
    #[test]
    fn a_setting_outside_its_table_is_an_unknown_key() {
        let (c, warnings) = parse(
            "voice = \"jane\"\nvolume = 0.5\ncharacter = \"Calm.\"\nkey = \"fn\"\n\n[listen]\nkey = \"fn\"\n\n[speech]\nspeed = 1.2\n",
        );
        assert_eq!(
            (c.voice.id, c.volume, c.character),
            ("charles", 0.8, None),
            "the defaults"
        );
        assert_eq!(
            warnings,
            [
                "speech.speed: unknown key, ignored",
                "character: unknown key, ignored",
                "key: unknown key, ignored",
                "listen: unknown key, ignored",
                "voice: unknown key, ignored",
                "volume: unknown key, ignored",
            ]
        );

        // In an entry they were never a setting.
        let (_, warnings) = parse("[agents.codex]\nkey = \"space\"\nspeed = 0.9");
        assert_eq!(
            warnings,
            [
                "agents.codex.key: only voice can be set per agent; ignored",
                "agents.codex.speed: only voice can be set per agent; ignored",
            ]
        );
    }

    #[test]
    fn speech_must_be_a_table() {
        let (c, warnings) = parse("speech = \"eve\"\n[agents.codex]\nvoice = \"paul\"");
        assert_eq!(c.voice.id, "charles");
        assert_eq!(c.agents.len(), 1, "the rest of the file still counts");
        assert_eq!(
            warnings,
            ["speech: expected a table, found string; ignored"]
        );
    }

    #[test]
    fn a_character_is_read_with_its_spaces_run_together() {
        let (c, warnings) = parse("[speech]\ncharacter = \"  Calm,\\n  and brief.  \"");
        assert_eq!(
            (c.character.as_deref(), warnings),
            (Some("Calm, and brief."), vec![])
        );
    }

    #[test]
    fn an_empty_character_or_the_default_one_is_none() {
        for text in [
            "[speech]\ncharacter = \"  \"".to_string(),
            format!("[speech]\ncharacter = {:?}", crate::mcp::PERSONA),
        ] {
            let (c, warnings) = parse(&text);
            assert_eq!((c.character, warnings), (None, vec![]), "{text}");
        }
    }

    #[test]
    fn a_character_too_long_or_not_text_warns_and_keeps_the_default() {
        let long = "a".repeat(MAX_CHARACTER + 1);
        let (c, warnings) = parse(&format!("[speech]\ncharacter = \"{long}\""));
        assert_eq!(c.character, None);
        assert_eq!(
            warnings,
            ["speech.character: 501 characters, over the 500 it can be; using the default"]
        );
        let (c, warnings) = parse("[speech]\ncharacter = 3");
        assert_eq!(c.character, None);
        assert_eq!(
            warnings,
            ["speech.character: expected a string, found integer; using the default"]
        );
    }

    /// How each term of the first entry's vocabulary is said.
    fn said(c: &Config) -> Vec<(&str, &str)> {
        c.projects[0]
            .said
            .iter()
            .map(|(term, said)| (term.as_str(), said.as_str()))
            .collect()
    }

    #[test]
    fn a_project_may_list_a_vocabulary_of_its_own() {
        let (c, warnings) = parse(
            "[projects.\"~/code/website\"]\nvoice = \"paul\"\nvocabulary = [\n  \"Gülsu: ~girls, goolsu, gulsa\",\n  \"mise: meez\",\n  \"Claude Code: cloud code\",\n  \"nginx: /ˌɛnʤɪnˈɛks/\",\n  \"Kokoro, Herdr: ~herder\",\n]\n",
        );
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(c.projects[0].overrides.voice, Some(voice("paul")));
        // The respellings alone: the rest is how listen hears the terms.
        assert_eq!(said(&c), [("Gülsu", "goolsu"), ("mise", "meez")]);

        let (c, warnings) = parse("[projects.\"~/code/website\"]\nvocabulary = []\n");
        assert!(warnings.is_empty(), "{warnings:?}");
        assert!(c.projects[0].said.is_empty());
    }

    #[test]
    fn a_project_s_vocabulary_that_is_no_list_of_lines_is_warned_about() {
        let name = "projects.\"~/code/website\".vocabulary";
        let (c, warnings) = parse("[projects.\"~/code/website\"]\nvocabulary = \"mise: meez\"\n");
        assert!(c.projects[0].said.is_empty());
        assert_eq!(
            warnings,
            [format!(
                "{name}: expected a list of lines, each as in vocabulary.txt, found string; ignored"
            )]
        );
        // A line that is none is left out, and one whose pronunciation
        // cannot be used is said so, as the vocabulary file's is.
        let (c, warnings) = parse(
            "[projects.\"~/code/website\"]\nvocabulary = [\"mise: meez\", 3, \"k8s: kates\"]\n",
        );
        assert_eq!(said(&c), [("mise", "meez")]);
        assert_eq!(
            warnings,
            [
                format!("{name}: line 2: expected a string, found integer; ignored"),
                format!(
                    "{name}: the pronunciation of k8s is ignored: a pronunciation needs a word written in letters"
                ),
            ]
        );
        // An agent has none.
        let (_, warnings) = parse("[agents.codex]\nvocabulary = [\"mise: meez\"]\n");
        assert_eq!(
            warnings,
            ["agents.codex.vocabulary: only voice can be set per agent; ignored"]
        );
    }

    #[test]
    fn dictation_s_table_is_neither_a_setting_nor_a_warning() {
        let (c, warnings) = Config::parse(
            "[speech]\nvoice = \"eve\"\n\n[dictation]\nkey = \"right-option\"\nbackground.volume = 20\n",
            None,
        );
        assert_eq!(c.voice.id, "eve");
        assert!(warnings.is_empty(), "{warnings:?}");
    }

    #[test]
    fn malformed_toml_warns_once_and_uses_every_default() {
        for text in [
            "voice = \"eve\"\nvolume = ",
            "voice = eve",
            "voice = \"eve\"\nvoice = \"mary\"",
        ] {
            let (c, warnings) = parse(text);
            assert_eq!((c.voice.id, c.volume), ("charles", 0.8), "{text}");
            assert_eq!(warnings.len(), 1, "{text}: {warnings:?}");
            assert!(warnings[0].starts_with("not valid TOML"), "{warnings:?}");
            assert!(warnings[0].contains("using the defaults"), "{warnings:?}");
        }
        let (_, warnings) = parse("voice = \"eve\"\nvolume = ");
        assert!(warnings[0].contains("at line 2"), "{warnings:?}");
    }

    fn voice(id: &str) -> &'static Voice {
        voices::find(id).unwrap()
    }

    #[test]
    fn each_layer_overrides_the_one_beneath_key_by_key() {
        let defaults = Settings::default();
        // The user settings, and the first entry's over them.
        let layers = |text| {
            let (c, warnings) = parse(text);
            assert!(warnings.is_empty(), "{warnings:?}");
            let entry = c.projects.first().map(|p| p.overrides).unwrap_or_default();
            (c.settings(), c.settings().overlay(entry))
        };

        let (user, _) = layers("[speech]\nvoice = \"paul\"");
        assert_eq!((user.voice.id, user.volume), ("paul", 0.8));

        let (user, project) = layers(
            "[speech]\nvoice = \"paul\"\nvolume = 0.5\n[projects.\"~/app\"]\nvoice = \"eve\"",
        );
        assert_eq!(
            (project.voice.id, project.volume),
            ("eve", 0.5),
            "the user volume stays"
        );

        let (_, project) = layers("[speech]\nvoice = \"paul\"\nvolume = 0.5\n[projects.\"~/app\"]");
        assert_eq!(project, user, "an empty entry changes nothing");
        assert_eq!(defaults.overlay(Overrides::default()), defaults);
    }

    #[test]
    fn requested_overrides_follow_the_file_rules_but_are_never_clamped() {
        assert_eq!(Overrides::new(None, None), Ok(Overrides::default()));
        assert_eq!(
            Overrides::new(Some("eve"), Some(0.5)),
            Ok(Overrides {
                voice: Some(voice("eve")),
                volume: Some(0.5),
                quiet_hours: None,
            })
        );
        assert_eq!(Overrides::new(None, Some(0.1)).unwrap().volume, Some(0.1));
        for (voice, volume, want) in [
            (
                Some("CHARLES"),
                Some(0.5),
                "voice: \"CHARLES\" is not a voice (see `callbox config`)",
            ),
            (None, Some(2.0), "volume: 2.0 is outside 0.1 to 1.0"),
            (
                None,
                Some(f64::NEG_INFINITY),
                "volume: -inf is outside 0.1 to 1.0",
            ),
            (None, Some(f64::NAN), "volume: nan is not a volume"),
            (None, Some(0.0), "volume: 0.0 is outside 0.1 to 1.0"),
        ] {
            assert_eq!(Overrides::new(voice, volume), Err(want.to_string()));
        }
    }

    #[test]
    fn project_entries_set_the_voice_for_a_directory() {
        let (c, warnings) = parse(&format!(
            "[speech]\nvoice = \"charles\"\n\n[projects.\"~/code/website\"]\nvoice = \"michael\"\n\n[projects.{ABSOLUTE:?}]\nvoice = \"paul\"\n\n[projects.\"~\"]\n",
        ));
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(c.voice.id, "charles", "the user settings");
        assert_eq!(
            c.projects,
            [
                Project {
                    dir: ABSOLUTE.into(),
                    path: ABSOLUTE.into(),
                    overrides: Overrides {
                        voice: Some(voice("paul")),
                        ..Overrides::default()
                    },
                    said: Arc::default(),
                },
                Project {
                    dir: "~".into(),
                    path: HOME.into(),
                    overrides: Overrides::default(),
                    said: Arc::default(),
                },
                Project {
                    dir: "~/code/website".into(),
                    path: "/Users/me/code/website".into(),
                    overrides: Overrides {
                        voice: Some(voice("michael")),
                        ..Overrides::default()
                    },
                    said: Arc::default(),
                },
            ]
        );
    }

    #[test]
    fn agent_entries_set_the_voice_by_name() {
        let (c, warnings) = parse(
            "[speech]\nvoice = \"charles\"\n\n[agents.codex]\nvoice = \"michael\"\n\n[agents.pi-psst]\nvoice = \"paul\"\n",
        );
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(c.voice.id, "charles", "the user settings");
        assert_eq!(
            c.agents,
            [
                Agent {
                    name: "codex".into(),
                    overrides: Overrides {
                        voice: Some(voice("michael")),
                        ..Overrides::default()
                    },
                },
                Agent {
                    name: "pi-psst".into(),
                    overrides: Overrides {
                        voice: Some(voice("paul")),
                        ..Overrides::default()
                    },
                },
            ],
            "sorted by name, matched exactly, no path expanding"
        );
    }

    #[test]
    fn agents_and_each_entry_must_be_tables() {
        let (c, warnings) = parse("agents = \"codex\"\n[speech]\nvoice = \"eve\"");
        assert_eq!(c.voice.id, "eve", "the user settings still apply");
        assert_eq!(c.agents, []);
        assert_eq!(
            warnings,
            ["agents: expected a table, found string; ignored"]
        );

        let (c, warnings) = parse("[agents]\ncodex = \"michael\"\nagy = { voice = \"vera\" }");
        assert_eq!(c.agents.len(), 1, "an inline table is a table");
        assert_eq!(c.agents[0].name, "agy");
        assert_eq!(
            warnings,
            ["agents.codex: expected a table, found string; ignored"]
        );
    }

    #[test]
    fn an_agent_sets_only_the_voice() {
        let (c, warnings) = parse(
            "[speech]\nvolume = 0.5\n[agents.codex]\nvoice = \"michael\"\nvolume = 0.9\nhold_key = \"fn\"\nagents = 1",
        );
        assert_eq!(
            c.agents[0].overrides,
            Overrides {
                voice: Some(voice("michael")),
                ..Overrides::default()
            }
        );
        assert_eq!(
            warnings,
            [
                "agents.codex.agents: only voice can be set per agent; ignored",
                "agents.codex.hold_key: only voice can be set per agent; ignored",
                "agents.codex.volume: only voice can be set per agent; ignored",
            ]
        );
        assert_eq!(c.volume, 0.5, "the user's stays");
    }

    #[test]
    fn bad_agent_values_warn_and_fall_back_to_the_user_settings() {
        let (c, warnings) = parse(
            "[speech]\nvoice = \"eve\"\n\n[agents.codex]\nvoice = \"xx\"\n\n[agents.agy]\nvoice = 3\n",
        );
        assert_eq!(
            warnings,
            [
                "agents.agy.voice: expected a string, found integer; using eve",
                "agents.codex.voice: \"xx\" is not a voice (see `callbox config`); using eve",
            ]
        );
        let user = c.settings();
        let codex = c.agents[1].overrides;
        assert_eq!(codex, Overrides::default(), "agy sorts before codex");
        assert_eq!(user.overlay(codex), user, "the user's values");
        assert_eq!(c.agents[0].overrides, Overrides::default());
    }

    /// What Windows says of a key that names no directory.
    const NO_DRIVE: &str = r"expected a directory starting with a drive, such as C:\, or with ~\";

    /// What this platform says of one.
    const NO_DIRECTORY: &str = if cfg!(windows) {
        NO_DRIVE
    } else {
        "expected a directory starting with / or ~/"
    };

    #[test]
    fn a_project_is_a_directory_from_root_or_home() {
        for (text, key) in [
            (
                "[projects.\"code/website\"]\nvoice = \"michael\"",
                "projects.\"code/website\"",
            ),
            ("[projects.\"\"]\nvoice = \"michael\"", "projects.\"\""),
            (
                "[projects.\"~me/code\"]\nvoice = \"michael\"",
                "projects.\"~me/code\"",
            ),
        ] {
            let (c, warnings) = parse(text);
            assert_eq!(c.projects, [], "{text}");
            assert_eq!(
                warnings,
                [format!("{key}: {NO_DIRECTORY}; ignored")],
                "{text}"
            );
        }

        let text = format!(
            "[projects.\"~/code\"]\nvoice = \"eve\"\n[projects.{ABSOLUTE:?}]\nvoice = \"vera\""
        );
        let (c, warnings) = Config::parse(&text, None);
        assert_eq!(
            warnings,
            ["projects.\"~/code\": no home directory to expand ~ against; ignored"]
        );
        assert_eq!(c.projects.len(), 1, "an absolute path needs no home");
        assert_eq!(c.projects[0].dir, ABSOLUTE);
    }

    #[test]
    fn on_windows_a_project_takes_either_separator() {
        let home = Some(Path::new(HOME));
        let under = |rest: &str| Ok(Path::new(HOME).join(rest));
        assert_eq!(
            expand_on(true, r"~\code\website", home),
            under(r"code\website")
        );
        assert_eq!(
            expand_on(true, "~/code/website", home),
            under("code/website")
        );
        assert_eq!(expand_on(true, r"~\", home), under(""));
        assert_eq!(expand_on(true, "~", home), under(""));
        for dir in [r"~me\code", r"code\website", ""] {
            assert_eq!(expand_on(true, dir, home), Err(NO_DRIVE), "{dir:?}");
        }
        assert_eq!(
            expand_on(true, r"~\code", None),
            Err("no home directory to expand ~ against")
        );
        // Elsewhere `\` is a character like any other, and may be in a name.
        assert_eq!(
            expand_on(false, r"~\code", home),
            Err("expected a directory starting with / or ~/")
        );
    }

    /// Only Windows tells a drive from a name, so only it can run this.
    #[cfg(windows)]
    #[test]
    fn a_project_is_a_directory_from_a_drive_or_home() {
        for dir in [r"C:\code\app", "C:/code/app", r"\\host\share\app"] {
            assert_eq!(expand(dir, None), Ok(PathBuf::from(dir)), "{dir:?}");
        }
        for dir in [r"\code\app", "/code/app", "C:code", r"code\app"] {
            assert_eq!(expand(dir, None), Err(NO_DRIVE), "{dir:?}");
        }
        let home = Path::new(r"C:\Users\me");
        assert_eq!(
            expand(r"~\code\app", Some(home)),
            Ok(PathBuf::from(r"C:\Users\me\code\app"))
        );
        assert_eq!(
            tilde(Path::new(r"C:\Users\me\code\app"), Some(home)),
            r"~\code\app"
        );
        assert_eq!(tilde(Path::new(r"D:\code\app"), Some(home)), r"D:\code\app");
    }

    /// `[projects."C:\Users\me"]`, as a path is first written by hand, is
    /// not TOML, or is and names somewhere else.
    #[test]
    fn on_windows_a_path_in_double_quotes_is_told_how_to_be_written() {
        let how = r"inside double quotes \ starts an escape, so put the path in single quotes or write it with /";
        for (text, line) in [
            ("[projects.\"C:\\Users\\me\\code\"]\nvoice = \"eve\"", 1),
            ("volume = 0.5\n[projects.\"~\\code\\x\"]", 2),
        ] {
            let e = text.parse::<toml::Table>().unwrap_err();
            let plain = settings::invalid(text, e.span(), e.message());
            let at = format!("not valid TOML at line {line} (");
            assert!(plain.starts_with(&at), "{plain}");
            assert_eq!(
                invalid_on(true, text, e.span(), e.message()),
                format!("{plain}; {how}")
            );
            assert_eq!(
                invalid_on(false, text, e.span(), e.message()),
                plain,
                "elsewhere as ever"
            );
        }
        // Any other slip says nothing of paths, whatever an earlier line holds.
        for text in ["volume = ", "voice = 'a\\b'\nvolume = "] {
            let e = text.parse::<toml::Table>().unwrap_err();
            assert_eq!(
                invalid_on(true, text, e.span(), e.message()),
                settings::invalid(text, e.span(), e.message()),
                "{text:?}"
            );
        }
        // `\t` and `\n` are escapes: TOML, for a path with a tab and a line
        // break in it.
        let text = "[projects.\"C:\\temp\\new\"]";
        let table: toml::Table = text.parse().unwrap();
        let dir = table[PROJECTS].as_table().unwrap().keys().next().unwrap();
        assert_eq!(dir, "C:\temp\new");
        assert_eq!(expand_on(true, dir, None), Err(how));
        assert_eq!(
            expand_on(true, "~\\code\new", Some(Path::new(HOME))),
            Err(how)
        );
    }

    #[test]
    fn on_windows_a_warning_names_a_project_as_the_file_writes_it() {
        assert_eq!(quoted(true, r"C:\Users\me\code"), r"'C:\Users\me\code'");
        assert_eq!(quoted(true, r"~\code\x"), r"'~\code\x'");
        assert_eq!(quoted(true, "~/code/x"), r#""~/code/x""#);
        // What single quotes cannot hold stays in double quotes, escaped.
        assert_eq!(quoted(true, r"C:\it's"), r#""C:\\it's""#);
        assert_eq!(quoted(true, "C:\temp"), r#""C:\temp""#);
        // Elsewhere as ever.
        for dir in [r"/tmp/a\b", "~/code/x"] {
            assert_eq!(quoted(false, dir), format!("{dir:?}"));
        }
    }

    /// callbox writes such a key in single quotes, or with each `\` doubled.
    #[test]
    fn a_windows_path_callbox_writes_reads_back_as_written() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("config.toml");
        let dirs = [r"C:\Users\me\code", r"C:\it's\here", r"~\code\website"];
        for dir in dirs {
            settings::save_project(&file, dir, "voice", settings::Value::Voice(voice("eve")))
                .unwrap();
        }
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains(r"[projects.'C:\Users\me\code']"), "{text}");
        let table: toml::Table = text.parse().unwrap();
        let keys: Vec<_> = table[PROJECTS].as_table().unwrap().keys().collect();
        assert_eq!(keys, dirs);
    }

    #[test]
    fn projects_and_each_entry_must_be_tables() {
        let (c, warnings) = parse("projects = \"~/code\"\n[speech]\nvoice = \"eve\"");
        assert_eq!(c.voice.id, "eve", "the user settings still apply");
        assert_eq!(c.projects, []);
        assert_eq!(
            warnings,
            ["projects: expected a table, found string; ignored"]
        );

        let (c, warnings) =
            parse("[projects]\n\"~/code\" = \"michael\"\n\"~/app\" = { voice = \"vera\" }");
        assert_eq!(c.projects.len(), 1, "an inline table is a table");
        assert_eq!(c.projects[0].dir, "~/app");
        assert_eq!(
            warnings,
            ["projects.\"~/code\": expected a table, found string; ignored"]
        );
    }

    #[test]
    fn a_project_sets_only_the_voice() {
        let (c, warnings) = parse(
            "[speech]\nvolume = 0.5\n[projects.\"~/code/website\"]\nvoice = \"michael\"\nvolume = 0.9\nhold_key = \"fn\"\nprojects = 1",
        );
        assert_eq!(
            c.projects[0].overrides,
            Overrides {
                voice: Some(voice("michael")),
                ..Overrides::default()
            }
        );
        assert_eq!(
            warnings,
            [
                "projects.\"~/code/website\".hold_key: only voice and vocabulary can be set per project; ignored",
                "projects.\"~/code/website\".projects: only voice and vocabulary can be set per project; ignored",
                "projects.\"~/code/website\".volume: only voice and vocabulary can be set per project; ignored",
            ]
        );
        let over = c.settings().overlay(c.projects[0].overrides);
        assert_eq!(over.volume, 0.5, "the user's stays");
    }

    #[test]
    fn bad_project_values_warn_and_fall_back_to_the_user_settings() {
        let (c, warnings) = parse(
            "[speech]\nvoice = \"eve\"\n\n[projects.\"~/code/website\"]\nvoice = \"xx\"\n\n[projects.\"~/code/api\"]\nvoice = 3\n",
        );
        assert_eq!(
            warnings,
            [
                "projects.\"~/code/api\".voice: expected a string, found integer; using eve",
                "projects.\"~/code/website\".voice: \"xx\" is not a voice (see `callbox config`); using eve",
            ]
        );
        let user = c.settings();
        let website = c.projects[1].overrides;
        assert_eq!(website, Overrides::default());
        assert_eq!(user.overlay(website), user, "the user's values");
        assert_eq!(c.projects[0].overrides, Overrides::default());
    }

    #[test]
    fn paths_under_home_are_written_from_tilde() {
        let home = Some(Path::new(HOME));
        // Joined as the system joins a path: `~\code\website` on Windows.
        let sep = std::path::MAIN_SEPARATOR;
        assert_eq!(
            tilde(&Path::new(HOME).join("code").join("website"), home),
            format!("~{sep}code{sep}website")
        );
        if cfg!(unix) {
            assert_eq!(
                tilde(Path::new("/Users/me/code/website"), home),
                "~/code/website"
            );
            assert_eq!(
                tilde(Path::new("/Users/me/.config/callbox/config.toml"), home),
                "~/.config/callbox/config.toml"
            );
        }
        assert_eq!(tilde(Path::new("/Users/me"), home), "~");
        assert_eq!(tilde(Path::new("/Users/meadow/x"), home), "/Users/meadow/x");
        assert_eq!(tilde(Path::new("/srv/app"), home), "/srv/app");
        assert_eq!(tilde(Path::new("/Users/me/x"), None), "/Users/me/x");
    }

    #[test]
    fn a_canonical_windows_path_loses_its_prefix() {
        for (canonical, plain) in [
            (r"\\?\C:\Users\me\code", Some(r"C:\Users\me\code")),
            (r"\\?\d:\", Some(r"d:\")),
            (r"\\?\C:", Some("C:")),
            (r"\\?\UNC\host\share\code", Some(r"\\host\share\code")),
            // A volume has no plainer name, and the rest have no prefix.
            (
                r"\\?\Volume{b75e2c83-0000-0000-0000-602f00000000}\code",
                None,
            ),
            (r"\\?\C:code", None),
            (r"\\?\", None),
            (r"C:\Users\me", None),
            (r"\\host\share", None),
            (r"\\.\COM1", None),
            ("/Users/me", None),
            ("", None),
        ] {
            assert_eq!(unverbatim(canonical).as_deref(), plain, "{canonical}");
        }
        // Only Windows reads the prefix as one: elsewhere it is a name.
        let named = Path::new(r"\\?\C:\code");
        let shown = if cfg!(windows) {
            r"C:\code"
        } else {
            r"\\?\C:\code"
        };
        assert_eq!(plain(named), Path::new(shown));
    }

    /// Canonical here is canonical with `\\?\` before it on Windows.
    #[test]
    fn a_canonical_path_is_shown_without_what_windows_puts_before_it() {
        let temp = tempfile::tempdir().unwrap();
        let home = plain(&temp.path().canonicalize().unwrap()).into_owned();
        std::fs::create_dir(home.join("code")).unwrap();
        let canonical = home.join("code").canonicalize().unwrap();
        assert_eq!(plain(&canonical), home.join("code"));
        assert_eq!(
            plain(&canonical).canonicalize().unwrap(),
            canonical,
            "the same directory"
        );
        let sep = std::path::MAIN_SEPARATOR;
        assert_eq!(tilde(&canonical, Some(&home)), format!("~{sep}code"));
        assert!(!tilde(&canonical, None).starts_with(r"\\?\"));
    }
}
