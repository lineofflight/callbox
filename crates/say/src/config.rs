//! Settings. `voice`, `speed` and `volume` come from
//! `$XDG_CONFIG_HOME/voice/config.toml` (`~/.config/voice/config.toml` when
//! unset, macOS included), which the daemon reads again whenever it
//! changes (see `project`). A `[projects."<dir>"]` entry in it can change
//! `voice` and `speed` for the agents working in that directory, and an
//! `[agents.<name>]` entry for the agent of that name. The rest are fixed.
//! A bad value never stops say: it is logged and that key keeps the value
//! beneath it. The vocabulary sits beside that file (see `vocabulary`).
//! listen reads the same two files: what is there for it alone, its
//! `[listen]` table, is left as it is.

use crate::settings::{self, SETTINGS};
use crate::vocabulary::Vocabulary;
use crate::voices::{self, Voice};
use std::borrow::Cow;
use std::ops::Range;
use std::path::{MAIN_SEPARATOR, Path, PathBuf};

pub const DEFAULT_SPEED: f64 = 1.0;
pub const MIN_SPEED: f64 = 0.7;
pub const MAX_SPEED: f64 = 1.5;
pub const DEFAULT_VOLUME: f64 = 0.8;
pub const MIN_VOLUME: f64 = 0.1;
pub const MAX_VOLUME: f64 = 1.0;

/// The table of project entries in the user file.
pub const PROJECTS: &str = "projects";

/// The table of agent entries in the user file.
pub const AGENTS: &str = "agents";

/// listen's table in the user file, read past here without a warning.
pub const LISTEN: &str = "listen";

/// listen's settings, which go under `[listen]`. At the top of the file,
/// where a PSST that dictated kept them, neither part reads them, so the
/// warning says whose they are and where they go. `volume` at the top is
/// say's own.
const LISTENS: [&str; 5] = ["key", "latency", "sounds", "on_start", "history"];

/// How an agent's replies are spoken. A project or an agent can change
/// the voice and the speed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Settings {
    pub voice: &'static Voice,
    /// Kokoro's speaking rate, 1.0 being its natural pace.
    pub speed: f64,
    /// How loud speech plays, 1.0 being the loudest say plays it.
    pub volume: f64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            voice: voices::default_voice(),
            speed: DEFAULT_SPEED,
            volume: DEFAULT_VOLUME,
        }
    }
}

impl Settings {
    /// These settings with each key `file` sets replaced.
    pub fn overlay(self, file: Overrides) -> Self {
        Self {
            voice: file.voice.unwrap_or(self.voice),
            speed: file.speed.unwrap_or(self.speed),
            volume: file.volume.unwrap_or(self.volume),
        }
    }
}

/// The keys one table sets: the user file's top level, a project entry or
/// an agent entry. A key it leaves out, or sets to something unusable, is
/// `None` and keeps the value beneath it. A project or agent entry sets
/// only `voice` and `speed`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Overrides {
    pub voice: Option<&'static Voice>,
    pub speed: Option<f64>,
    pub volume: Option<f64>,
}

impl Overrides {
    /// A requested `voice`, `speed` and `volume`, checked as a file's are,
    /// or why one is unusable. A number out of range is refused, not clamped.
    pub fn new(
        voice: Option<&str>,
        speed: Option<f64>,
        volume: Option<f64>,
    ) -> Result<Self, String> {
        Ok(Self {
            voice: voice.map(settings::voice).transpose()?,
            speed: speed.map(|n| settings::SPEED.number(n)).transpose()?,
            volume: volume.map(|n| settings::VOLUME.number(n)).transpose()?,
        })
    }

    /// The keys `table` sets, and a warning naming the key and the problem
    /// for each value it cannot use. `base` is what the table overlays, so
    /// what an unusable value falls back to. A `project` entry takes only
    /// the settings a project may set. `other` ends the warning for a key
    /// it cannot take; at the top of the file, one of listen's is named
    /// as such instead.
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
                if !project && LISTENS.contains(&key.as_str()) {
                    warnings.push(format!(
                        "{key}: listen's setting; put it under `[{LISTEN}]`"
                    ));
                } else {
                    warnings.push(format!("{key}: {other}"));
                }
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
        let other = format!("only {} can be set per project; ignored", per_project());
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
            let toml::Value::Table(entry) = entry else {
                warnings.push(format!(
                    "{name}: expected a table, found {}; ignored",
                    entry.type_str()
                ));
                continue;
            };
            let (overrides, found) = Overrides::parse(&entry, user, true, &other);
            warnings.extend(found.into_iter().map(|w| format!("{name}.{w}")));
            entries.push(Self {
                dir,
                path: std::fs::canonicalize(&path).unwrap_or(path),
                overrides,
            });
        }
        entries
    }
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

/// The keys a project or an agent can set, as a list: "voice and speed".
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

/// What a `\` in double quotes comes to in TOML, where a Windows path
/// written by hand has one: `[projects."C:\Users\me"]`.
const ESCAPE: &str =
    r"inside double quotes \ starts an escape, so put the path in single quotes or write it with /";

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

/// The directory a project key names: `~` or `~/…` under `home`, or an
/// absolute path; or why it names none.
fn expand(dir: &str, home: Option<&Path>) -> Result<PathBuf, &'static str> {
    expand_on(cfg!(windows), dir, home)
}

/// As `expand`, as Windows has it when `windows`: `\` separates there as
/// `/` does, and a control character is what `\t` or `\n` in double
/// quotes made of a path.
fn expand_on(windows: bool, dir: &str, home: Option<&Path>) -> Result<PathBuf, &'static str> {
    let separates = |c| c == '/' || (windows && c == '\\');
    if windows && dir.contains(char::is_control) {
        return Err(ESCAPE);
    }
    match dir.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with(separates) => {
            let home = home.ok_or("no home directory to expand ~ against")?;
            Ok(home.join(rest.trim_start_matches(separates)))
        }
        _ if Path::new(dir).is_absolute() => Ok(PathBuf::from(dir)),
        _ if windows => Err(r"expected a directory starting with a drive, such as C:\, or with ~\"),
        _ => Err("expected a directory starting with / or ~/"),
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
    /// `VOICE_PORT` moves the daemon, and every command that talks to it,
    /// off 8642, so tests and a development daemon never reach the user's
    /// own.
    pub port: u16,
    pub voice: &'static Voice,
    /// Kokoro's speaking rate, 1.0 being its natural pace.
    pub speed: f64,
    /// How loud speech plays, 1.0 being the loudest say plays it.
    pub volume: f64,
    pub speak_max_chars: usize,
    /// The user's vocabulary. The defaults have none.
    pub vocabulary: Vocabulary,
    /// The project entries, each over `voice` and `speed`.
    pub projects: Vec<Project>,
    /// The agent entries, each over `voice` and `speed`, and over a
    /// matching project's too.
    pub agents: Vec<Agent>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            port: common::DEFAULT_PORT,
            voice: voices::default_voice(),
            speed: DEFAULT_SPEED,
            volume: DEFAULT_VOLUME,
            speak_max_chars: 600,
            vocabulary: Vocabulary::default(),
            projects: Vec::new(),
            agents: Vec::new(),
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
            speed: self.speed,
            volume: self.volume,
        }
    }

    /// The defaults with the config file's settings applied, logging every
    /// problem with it, and the user's vocabulary. No file means the
    /// defaults.
    pub fn load() -> Self {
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
        let projects = table.remove(PROJECTS);
        let agents = table.remove(AGENTS);
        table.remove(LISTEN);
        let defaults = Settings::default();
        let (file, mut warnings) =
            Overrides::parse(&table, defaults, false, "unknown key, ignored");
        let user = defaults.overlay(file);
        let projects = projects
            .map(|projects| Project::parse_all(projects, user, home, &mut warnings))
            .unwrap_or_default();
        let agents = agents
            .map(|agents| Agent::parse_all(agents, user, &mut warnings))
            .unwrap_or_default();
        let Settings {
            voice,
            speed,
            volume,
        } = user;
        let config = Self {
            voice,
            speed,
            volume,
            projects,
            agents,
            ..Self::default()
        };
        (config, warnings)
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

/// `config.toml` in voice's config directory (see `common::paths`).
pub fn path() -> Option<PathBuf> {
    Some(common::paths::config_file())
}

/// The user's home directory, which `~` stands for.
pub fn home() -> Option<PathBuf> {
    Some(common::paths::home())
}

/// voice's config directory (see `common::paths`).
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
        assert_eq!(c.voice.id, "bf_emma");
        assert_eq!(c.speed, 1.0);
        assert_eq!(c.volume, 0.8);
        assert_eq!(c.speak_max_chars, 600);
        assert!(c.vocabulary.terms().is_empty());
        assert_eq!(c.base_url(), "http://127.0.0.1:8642");
    }

    #[test]
    fn a_missing_or_empty_file_means_the_defaults_without_warnings() {
        let dir = tempfile::tempdir().unwrap();
        let (c, warnings) = Config::read(&dir.path().join("config.toml"));
        assert_eq!((c.voice.id, c.speed), ("bf_emma", 1.0));
        assert!(warnings.is_empty(), "{warnings:?}");

        let (c, warnings) = parse("");
        assert_eq!((c.voice.id, c.speed), ("bf_emma", 1.0));
        assert!(warnings.is_empty(), "{warnings:?}");
    }

    #[test]
    fn an_unreadable_file_warns_and_uses_the_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let (c, warnings) = Config::read(dir.path());
        assert_eq!((c.voice.id, c.speed), ("bf_emma", 1.0));
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(warnings[0].starts_with("cannot read it"), "{warnings:?}");
    }

    /// Notepad may start a file with one, and PowerShell 5 does whenever
    /// it is told to write UTF-8.
    #[test]
    fn a_user_file_is_read_without_its_byte_order_mark() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("config.toml");
        std::fs::write(&file, "\u{FEFF}speed = 1.2\r\n").unwrap();
        assert_eq!(read_text(&file).unwrap(), "speed = 1.2\r\n");
        let (c, warnings) = Config::read(&file);
        assert_eq!(c.speed, 1.2);
        assert!(warnings.is_empty(), "{warnings:?}");

        std::fs::write(&file, "speed = 1.3\n").unwrap();
        assert_eq!(read_text(&file).unwrap(), "speed = 1.3\n", "none to lose");
        let missing = read_text(&dir.path().join("missing")).unwrap_err();
        assert_eq!(missing.kind(), std::io::ErrorKind::NotFound);
    }

    /// PowerShell 5's `>` writes UTF-16, little end first.
    #[test]
    fn a_file_in_utf16_says_so_and_how_to_fix_it() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("config.toml");
        let units = "\u{FEFF}speed = 1.2\r\n".encode_utf16();
        std::fs::write(&file, units.flat_map(u16::to_le_bytes).collect::<Vec<_>>()).unwrap();
        let (c, warnings) = Config::read(&file);
        assert_eq!(
            warnings,
            [
                "cannot read it (it is UTF-16, as PowerShell's > writes it; save it as UTF-8); using the defaults"
            ]
        );
        assert_eq!(c.speed, 1.0, "the default");

        let units = "\u{FEFF}speed = 1.2\n".encode_utf16();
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
    fn a_valid_file_sets_voice_and_speed() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("config.toml");
        std::fs::write(
            &file,
            "# comment\nvoice = \"af_heart\"  # American\nspeed = 1.2\n",
        )
        .unwrap();
        let (c, warnings) = Config::read(&file);
        assert_eq!((c.voice.id, c.speed), ("af_heart", 1.2));
        assert!(warnings.is_empty(), "{warnings:?}");

        let (c, warnings) = parse("speed = 1");
        assert_eq!(c.speed, 1.0, "an integer is a speed too");
        assert!(warnings.is_empty(), "{warnings:?}");
        let (c, _) = parse("speed = 0.7\nvoice = \"bm_george\"");
        assert_eq!((c.voice.id, c.speed), ("bm_george", 0.7));
        assert_eq!(parse("speed = 1.5").0.speed, 1.5);
    }

    #[test]
    fn any_kokoro_voice_is_a_voice_whatever_its_accent() {
        for id in ["ff_siwis", "jm_kumo", "pf_dora"] {
            let (c, warnings) = parse(&format!("voice = \"{id}\""));
            assert_eq!(c.voice.id, id);
            assert!(warnings.is_empty(), "{warnings:?}");
        }
        let (c, _) = parse("voice = \"ff_siwis\"");
        assert_eq!(c.voice.accent(), voices::Accent::French);
    }

    #[test]
    fn a_bad_voice_warns_and_keeps_the_default_voice_only() {
        for text in [
            "voice = \"xx_nobody\"\nspeed = 1.1",
            "voice = \"ff_nobody\"\nspeed = 1.1",
            "voice = \"BF_EMMA\"\nspeed = 1.1",
            "voice = 3\nspeed = 1.1",
            "voice = [\"af_heart\"]\nspeed = 1.1",
        ] {
            let (c, warnings) = parse(text);
            assert_eq!(c.voice.id, "bf_emma", "{text}");
            assert_eq!(c.speed, 1.1, "other keys still apply: {text}");
            assert_eq!(warnings.len(), 1, "{text}: {warnings:?}");
            assert!(warnings[0].starts_with("voice: "), "{warnings:?}");
            assert!(warnings[0].ends_with("using bf_emma"), "{warnings:?}");
        }
        let (_, warnings) = parse("voice = \"ff_nobody\"");
        assert!(warnings[0].contains("\"ff_nobody\" is not a Kokoro voice"));
        let (_, warnings) = parse("voice = 3");
        assert!(warnings[0].contains("expected a string, found integer"));
    }

    #[test]
    fn a_removed_voice_warns_and_falls_back_rather_than_erroring() {
        // bf_alice was a Kokoro voice once; graded D and dropped.
        let (c, warnings) = parse("voice = \"bf_alice\"");
        assert_eq!(c.voice.id, "bf_emma");
        assert_eq!(
            warnings,
            ["voice: \"bf_alice\" is not a Kokoro voice (see `voice config`); using bf_emma"]
        );

        let (c, warnings) =
            parse("voice = \"af_heart\"\n\n[projects.\"~/code/website\"]\nvoice = \"bf_alice\"\n");
        assert_eq!(
            c.projects[0].overrides.voice, None,
            "falls back to the user voice, not an error"
        );
        assert_eq!(
            warnings,
            [
                "projects.\"~/code/website\".voice: \"bf_alice\" is not a Kokoro voice (see `voice config`); using af_heart"
            ]
        );
    }

    #[test]
    fn a_speed_out_of_range_is_clamped_with_a_warning() {
        for (text, want) in [
            ("speed = 2.0", 1.5),
            ("speed = 0.1", 0.7),
            ("speed = -1", 0.7),
            ("speed = inf", 1.5),
            ("speed = -inf", 0.7),
        ] {
            let (c, warnings) = parse(text);
            assert_eq!(c.speed, want, "{text}");
            assert_eq!(warnings.len(), 1, "{text}: {warnings:?}");
            assert!(warnings[0].starts_with("speed: "), "{warnings:?}");
            assert!(warnings[0].contains("outside 0.7 to 1.5"), "{warnings:?}");
        }
    }

    #[test]
    fn a_speed_that_is_not_a_number_warns_and_keeps_the_default() {
        for text in ["speed = \"fast\"", "speed = nan", "speed = true"] {
            let (c, warnings) = parse(&format!("{text}\nvoice = \"af_sky\""));
            assert_eq!(c.speed, 1.0, "{text}");
            assert_eq!(c.voice.id, "af_sky", "other keys still apply: {text}");
            assert_eq!(warnings.len(), 1, "{text}: {warnings:?}");
            assert!(warnings[0].starts_with("speed: "), "{warnings:?}");
            assert!(warnings[0].ends_with("using 1.0"), "{warnings:?}");
        }
    }

    #[test]
    fn a_volume_is_read_and_clamped_into_its_range() {
        assert_eq!(parse("").0.volume, 0.8, "0.8 by default");
        assert_eq!(parse("volume = 0.5").0.volume, 0.5);
        for (text, want) in [("volume = 2", 1.0), ("volume = 0", 0.1)] {
            let (c, warnings) = parse(text);
            assert_eq!(c.volume, want, "{text}");
            assert_eq!(warnings.len(), 1, "{text}: {warnings:?}");
            assert!(warnings[0].starts_with("volume: "), "{warnings:?}");
            assert!(warnings[0].contains("outside 0.1 to 1.0"), "{warnings:?}");
        }
    }

    #[test]
    fn unknown_keys_are_warned_about_and_ignored() {
        let (c, warnings) = parse("voice = \"af_nova\"\npitch = 3\n[extra]\nx = 1");
        assert_eq!(c.voice.id, "af_nova");
        assert_eq!(
            warnings,
            ["extra: unknown key, ignored", "pitch: unknown key, ignored"]
        );
    }

    /// A file may still name a setting PSST once had; one that is
    /// listen's now is named as such.
    #[test]
    fn a_setting_psst_no_longer_has_is_an_unknown_key() {
        let (c, warnings) = parse("sounds = false\nvoice = \"af_nova\"");
        assert_eq!(c.voice.id, "af_nova", "the rest of the file still counts");
        assert_eq!(
            warnings,
            ["sounds: listen's setting; put it under `[listen]`"]
        );
    }

    /// The same file served a PSST that dictated, whose own settings at
    /// the top are read by neither part now: each is named, those that
    /// are listen's with where they go.
    #[test]
    fn the_settings_of_a_psst_that_dictates_are_read_past_without_a_word() {
        let (c, warnings) = parse(
            "key = \"right-option\"\ndictation = \"tap\"\nlanguage = \"auto\"\nhistory = false\nspeed = 1.2",
        );
        assert_eq!(c.speed, 1.2);
        assert_eq!(
            warnings,
            [
                "dictation: unknown key, ignored",
                "history: listen's setting; put it under `[listen]`",
                "key: listen's setting; put it under `[listen]`",
                "language: unknown key, ignored",
            ]
        );

        // In an entry they were never a setting.
        let (_, warnings) = parse("[agents.codex]\nkey = \"space\"");
        assert_eq!(
            warnings,
            ["agents.codex.key: only voice and speed can be set per agent; ignored"]
        );
    }

    /// Each of listen's settings written above `[listen]`, where neither
    /// part reads it, is named as listen's; `volume` at the top is say's
    /// own, and taken.
    #[test]
    fn listen_s_settings_at_the_top_level_are_named_as_listen_s() {
        let (c, warnings) = parse(
            "key = \"fn\"\nlatency = 320\nsounds = false\non_start = \"x\"\nhistory = false\nvolume = 0.5",
        );
        assert_eq!(c.volume, 0.5);
        assert_eq!(
            warnings,
            [
                "history: listen's setting; put it under `[listen]`",
                "key: listen's setting; put it under `[listen]`",
                "latency: listen's setting; put it under `[listen]`",
                "on_start: listen's setting; put it under `[listen]`",
                "sounds: listen's setting; put it under `[listen]`",
            ]
        );
    }

    #[test]
    fn listen_s_table_is_neither_a_setting_nor_a_warning() {
        let (c, warnings) = Config::parse(
            "voice = \"bf_emma\"\n\n[listen]\nkey = \"right-option\"\nvolume = 20\n",
            None,
        );
        assert_eq!(c.voice.id, "bf_emma");
        assert!(warnings.is_empty(), "{warnings:?}");
    }

    #[test]
    fn malformed_toml_warns_once_and_uses_every_default() {
        for text in [
            "voice = \"af_heart\"\nspeed = ",
            "voice = af_heart",
            "voice = \"af_heart\"\nvoice = \"af_sky\"",
        ] {
            let (c, warnings) = parse(text);
            assert_eq!((c.voice.id, c.speed), ("bf_emma", 1.0), "{text}");
            assert_eq!(warnings.len(), 1, "{text}: {warnings:?}");
            assert!(warnings[0].starts_with("not valid TOML"), "{warnings:?}");
            assert!(warnings[0].contains("using the defaults"), "{warnings:?}");
        }
        let (_, warnings) = parse("voice = \"af_heart\"\nspeed = ");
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

        let (user, _) = layers("voice = \"bm_george\"");
        assert_eq!((user.voice.id, user.speed), ("bm_george", 1.0));

        let (_, project) = layers("voice = \"bm_george\"\n[projects.\"~/app\"]\nspeed = 1.3");
        assert_eq!(
            (project.voice.id, project.speed),
            ("bm_george", 1.3),
            "the user voice stays"
        );

        let (user, project) = layers(
            "voice = \"bm_george\"\nspeed = 0.8\n[projects.\"~/app\"]\nvoice = \"af_heart\"",
        );
        assert_eq!(
            (project.voice.id, project.speed),
            ("af_heart", 0.8),
            "the user speed stays"
        );

        let (_, project) = layers("voice = \"bm_george\"\nspeed = 0.8\n[projects.\"~/app\"]");
        assert_eq!(project, user, "an empty entry changes nothing");
        assert_eq!(defaults.overlay(Overrides::default()), defaults);
    }

    #[test]
    fn requested_overrides_follow_the_file_rules_but_are_never_clamped() {
        assert_eq!(Overrides::new(None, None, None), Ok(Overrides::default()));
        assert_eq!(
            Overrides::new(Some("af_heart"), Some(1.2), Some(0.5)),
            Ok(Overrides {
                voice: Some(voice("af_heart")),
                speed: Some(1.2),
                volume: Some(0.5),
            })
        );
        assert_eq!(
            Overrides::new(None, Some(0.7), None).unwrap().speed,
            Some(0.7)
        );
        for (voice, speed, volume, want) in [
            (
                Some("BF_EMMA"),
                Some(1.0),
                None,
                "voice: \"BF_EMMA\" is not a Kokoro voice (see `voice config`)",
            ),
            (None, Some(2.0), None, "speed: 2.0 is outside 0.7 to 1.5"),
            (
                None,
                Some(f64::NEG_INFINITY),
                None,
                "speed: -inf is outside 0.7 to 1.5",
            ),
            (None, Some(f64::NAN), None, "speed: nan is not a speed"),
            (None, None, Some(0.0), "volume: 0.0 is outside 0.1 to 1.0"),
        ] {
            assert_eq!(Overrides::new(voice, speed, volume), Err(want.to_string()));
        }
    }

    #[test]
    fn project_entries_set_voice_and_speed_for_a_directory() {
        let (c, warnings) = parse(&format!(
            "voice = \"bf_emma\"\n\n[projects.\"~/code/website\"]\nvoice = \"am_fenrir\"\nspeed = 1.1\n\n[projects.{ABSOLUTE:?}]\nvoice = \"bm_george\"\n\n[projects.\"~\"]\nspeed = 0.9\n",
        ));
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!((c.voice.id, c.speed), ("bf_emma", 1.0), "the user settings");
        assert_eq!(
            c.projects,
            [
                Project {
                    dir: ABSOLUTE.into(),
                    path: ABSOLUTE.into(),
                    overrides: Overrides {
                        voice: Some(voice("bm_george")),
                        speed: None,
                        ..Overrides::default()
                    },
                },
                Project {
                    dir: "~".into(),
                    path: HOME.into(),
                    overrides: Overrides {
                        voice: None,
                        speed: Some(0.9),
                        ..Overrides::default()
                    },
                },
                Project {
                    dir: "~/code/website".into(),
                    path: "/Users/me/code/website".into(),
                    overrides: Overrides {
                        voice: Some(voice("am_fenrir")),
                        speed: Some(1.1),
                        ..Overrides::default()
                    },
                },
            ]
        );
    }

    #[test]
    fn agent_entries_set_voice_and_speed_by_name() {
        let (c, warnings) = parse(
            "voice = \"bf_emma\"\n\n[agents.codex]\nvoice = \"am_fenrir\"\nspeed = 1.1\n\n[agents.pi-psst]\nvoice = \"bm_george\"\n",
        );
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!((c.voice.id, c.speed), ("bf_emma", 1.0), "the user settings");
        assert_eq!(
            c.agents,
            [
                Agent {
                    name: "codex".into(),
                    overrides: Overrides {
                        voice: Some(voice("am_fenrir")),
                        speed: Some(1.1),
                        ..Overrides::default()
                    },
                },
                Agent {
                    name: "pi-psst".into(),
                    overrides: Overrides {
                        voice: Some(voice("bm_george")),
                        speed: None,
                        ..Overrides::default()
                    },
                },
            ],
            "sorted by name, matched exactly, no path expanding"
        );
    }

    #[test]
    fn agents_and_each_entry_must_be_tables() {
        let (c, warnings) = parse("voice = \"af_heart\"\nagents = \"codex\"");
        assert_eq!(c.voice.id, "af_heart", "the user settings still apply");
        assert_eq!(c.agents, []);
        assert_eq!(
            warnings,
            ["agents: expected a table, found string; ignored"]
        );

        let (c, warnings) = parse("[agents]\ncodex = \"am_fenrir\"\nagy = { speed = 1.1 }");
        assert_eq!(c.agents.len(), 1, "an inline table is a table");
        assert_eq!(c.agents[0].name, "agy");
        assert_eq!(
            warnings,
            ["agents.codex: expected a table, found string; ignored"]
        );
    }

    #[test]
    fn an_agent_sets_only_voice_and_speed() {
        let (c, warnings) = parse(
            "volume = 0.5\n[agents.codex]\nvoice = \"am_fenrir\"\nvolume = 0.9\nhold_key = \"fn\"\nagents = 1",
        );
        assert_eq!(
            c.agents[0].overrides,
            Overrides {
                voice: Some(voice("am_fenrir")),
                speed: None,
                ..Overrides::default()
            }
        );
        assert_eq!(
            warnings,
            [
                "agents.codex.agents: only voice and speed can be set per agent; ignored",
                "agents.codex.hold_key: only voice and speed can be set per agent; ignored",
                "agents.codex.volume: only voice and speed can be set per agent; ignored",
            ]
        );
        assert_eq!(c.volume, 0.5, "the user's stays");
    }

    #[test]
    fn bad_agent_values_warn_and_fall_back_to_the_user_settings() {
        let (c, warnings) = parse(
            "voice = \"af_heart\"\nspeed = 1.2\n\n[agents.codex]\nvoice = \"xx\"\nspeed = \"fast\"\n\n[agents.agy]\nspeed = 2.0\n",
        );
        assert_eq!(
            warnings,
            [
                "agents.agy.speed: 2.0 is outside 0.7 to 1.5; using 1.5",
                "agents.codex.speed: expected a number, found string; using 1.2",
                "agents.codex.voice: \"xx\" is not a Kokoro voice (see `voice config`); using af_heart",
            ]
        );
        let user = c.settings();
        let codex = c.agents[1].overrides;
        assert_eq!(codex, Overrides::default(), "agy sorts before codex");
        assert_eq!(user.overlay(codex), user, "the user's values");
        assert_eq!(c.agents[0].overrides.speed, Some(1.5), "clamped as above");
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
                "[projects.\"code/website\"]\nvoice = \"am_fenrir\"",
                "projects.\"code/website\"",
            ),
            ("[projects.\"\"]\nvoice = \"am_fenrir\"", "projects.\"\""),
            (
                "[projects.\"~me/code\"]\nvoice = \"am_fenrir\"",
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

        let text =
            format!("[projects.\"~/code\"]\nspeed = 1.1\n[projects.{ABSOLUTE:?}]\nspeed = 1.2");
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
            ("[projects.\"C:\\Users\\me\\code\"]\nspeed = 1.1", 1),
            ("speed = 1.0\n[projects.\"~\\code\\x\"]", 2),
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
        for text in ["speed = ", "voice = 'a\\b'\nspeed = "] {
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

    /// voice writes such a key in single quotes, or with each `\` doubled.
    #[test]
    fn a_windows_path_voice_writes_reads_back_as_written() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("config.toml");
        let dirs = [r"C:\Users\me\code", r"C:\it's\here", r"~\code\website"];
        for dir in dirs {
            settings::save_project(&file, dir, "speed", settings::Value::Number(1.1)).unwrap();
        }
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains(r"[projects.'C:\Users\me\code']"), "{text}");
        let table: toml::Table = text.parse().unwrap();
        let keys: Vec<_> = table[PROJECTS].as_table().unwrap().keys().collect();
        assert_eq!(keys, dirs);
    }

    #[test]
    fn projects_and_each_entry_must_be_tables() {
        let (c, warnings) = parse("voice = \"af_heart\"\nprojects = \"~/code\"");
        assert_eq!(c.voice.id, "af_heart", "the user settings still apply");
        assert_eq!(c.projects, []);
        assert_eq!(
            warnings,
            ["projects: expected a table, found string; ignored"]
        );

        let (c, warnings) =
            parse("[projects]\n\"~/code\" = \"am_fenrir\"\n\"~/app\" = { speed = 1.1 }");
        assert_eq!(c.projects.len(), 1, "an inline table is a table");
        assert_eq!(c.projects[0].dir, "~/app");
        assert_eq!(
            warnings,
            ["projects.\"~/code\": expected a table, found string; ignored"]
        );
    }

    #[test]
    fn a_project_sets_only_voice_and_speed() {
        let (c, warnings) = parse(
            "volume = 0.5\n[projects.\"~/code/website\"]\nvoice = \"am_fenrir\"\nvolume = 0.9\nhold_key = \"fn\"\nprojects = 1",
        );
        assert_eq!(
            c.projects[0].overrides,
            Overrides {
                voice: Some(voice("am_fenrir")),
                speed: None,
                ..Overrides::default()
            }
        );
        assert_eq!(
            warnings,
            [
                "projects.\"~/code/website\".hold_key: only voice and speed can be set per project; ignored",
                "projects.\"~/code/website\".projects: only voice and speed can be set per project; ignored",
                "projects.\"~/code/website\".volume: only voice and speed can be set per project; ignored",
            ]
        );
        let over = c.settings().overlay(c.projects[0].overrides);
        assert_eq!(over.volume, 0.5, "the user's stays");
    }

    #[test]
    fn bad_project_values_warn_and_fall_back_to_the_user_settings() {
        let (c, warnings) = parse(
            "voice = \"af_heart\"\nspeed = 1.2\n\n[projects.\"~/code/website\"]\nvoice = \"xx\"\nspeed = \"fast\"\n\n[projects.\"~/code/api\"]\nspeed = 2.0\n",
        );
        assert_eq!(
            warnings,
            [
                "projects.\"~/code/api\".speed: 2.0 is outside 0.7 to 1.5; using 1.5",
                "projects.\"~/code/website\".speed: expected a number, found string; using 1.2",
                "projects.\"~/code/website\".voice: \"xx\" is not a Kokoro voice (see `voice config`); using af_heart",
            ]
        );
        let user = c.settings();
        let website = c.projects[1].overrides;
        assert_eq!(website, Overrides::default());
        assert_eq!(user.overlay(website), user, "the user's values");
        assert_eq!(c.projects[0].overrides.speed, Some(1.5), "clamped as above");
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
                tilde(Path::new("/Users/me/.config/voice/config.toml"), home),
                "~/.config/voice/config.toml"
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
