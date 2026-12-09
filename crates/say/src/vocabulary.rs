//! The user's vocabulary: the names and jargon say should know, each
//! pronounced the user's way in speech where it says how. It lives in
//! `vocabulary.txt` beside `config.toml`, in the format
//! `common::vocabulary` reads, and is read again whenever it changes.
//!
//! Speech takes the first way a term is said after its colon, a respelling
//! or phonemes, which Pocket cannot say. listen reads the same file, for how
//! a term is spelled and the ways it is misheard; a term without a way of
//! saying it changes nothing here, and a way marked `~`, a word of its own
//! the term is misheard as, is listen's alone: passed over, with no
//! warning.
//!
//! A project's entry in the config file can list lines of its own
//! (`config::Project`), which an agent working there is spoken with
//! before the user's.

use crate::project::Stamp;
use common::vocabulary::{Entry, MAX_TERMS};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

pub const FILE: &str = "vocabulary.txt";

/// `vocabulary.txt` in callbox's config directory (see `common::paths`).
pub fn path() -> Option<PathBuf> {
    Some(common::paths::vocabulary_file())
}

/// How the user says a term.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pronunciation {
    /// Spelled as it sounds: the term is said as these words are, run
    /// together into one.
    Respelling(String),
    /// Its phonemes, as written between the slashes. Pocket reads text
    /// alone, so they are kept for the log to name, not spoken.
    Phonemes(String),
}

/// A term and how the user says it.
pub type Said = (String, Pronunciation);

/// What a vocabulary file holds.
#[derive(Debug, Default)]
struct Parsed {
    terms: Vec<String>,
    /// The terms that say how they are pronounced, and how.
    said: Vec<Said>,
    /// The terms whose pronunciation is ignored, and why.
    ignored: Vec<(String, String)>,
    /// Whether terms past the cap were dropped.
    capped: bool,
}

/// The terms in `text`, as `common::vocabulary::entries` reads them,
/// without the ways they are said: a term repeated in any casing keeps
/// its first, and only the first `MAX_TERMS` count.
pub fn parse(text: &str) -> Vec<String> {
    scan(text).terms
}

/// The terms in `text` that say how they are pronounced, and how: the
/// first way after the colon, a respelling in plain letters ("mise: meez")
/// or phonemes between slashes ("nginx: /ˌɛnʤɪnˈɛks/"), as written. Only a
/// single word can say so: any other pronunciation is left out, and its
/// term is still one of `parse`'s.
pub fn pronunciations(text: &str) -> Vec<Said> {
    scan(text).said
}

/// A term and the respelling it is spoken as.
pub type Respelling = (String, String);

/// How the terms of `text`, a project's own lines, are spoken: each one
/// respelled, and what is wrong with the lines, as `read` warns of the
/// file's. Phonemes are passed over, as Pocket cannot say them.
pub fn respellings(text: &str) -> (Vec<Respelling>, Vec<String>) {
    let parsed = scan(text);
    let mut warnings = Vec::new();
    if parsed.capped {
        warnings.push(format!("only the first {MAX_TERMS} terms are used"));
    }
    for (term, why) in &parsed.ignored {
        if why != SEVERAL_WORDS {
            warnings.push(format!("the pronunciation of {term} is ignored: {why}"));
        }
    }
    let said = parsed
        .said
        .into_iter()
        .filter_map(|(term, how)| match how {
            Pronunciation::Respelling(said) => Some((term, said)),
            Pronunciation::Phonemes(_) => None,
        })
        .collect();
    (said, warnings)
}

/// As `parse`, with the pronunciations and what was wrong with the file.
fn scan(text: &str) -> Parsed {
    let entries = common::vocabulary::entries(text);
    let mut parsed = Parsed {
        capped: entries.capped,
        ..Parsed::default()
    };
    for Entry { term, said, .. } in entries.entries {
        // The other ways are listen's, for what it hears, as every way
        // marked `~` is.
        if let Some(how) = said.first() {
            match pronunciation(&term, how) {
                Ok(how) => parsed.said.push((term.clone(), how)),
                Err(why) => parsed.ignored.push((term.clone(), why)),
            }
        }
        parsed.terms.push(term);
    }
    parsed
}

/// Why a term of several words has no pronunciation. With one file for
/// both parts, `Claude Code: cloud code` is listen's line, how it hears
/// the term, and no slip to warn about on every reload: `read` logs this
/// one reason at debug.
const SEVERAL_WORDS: &str = "a pronunciation applies to a single word";

/// How `term` is said, from what follows its colon, or why that cannot be
/// used.
fn pronunciation(term: &str, how: &str) -> Result<Pronunciation, String> {
    if term.contains(char::is_whitespace) {
        return Err(SEVERAL_WORDS.into());
    }
    if !is_word(term) {
        return Err("a pronunciation needs a word written in letters".into());
    }
    if let Some(phonemes) = how.strip_prefix('/').and_then(|p| p.strip_suffix('/')) {
        let phonemes = phonemes.trim();
        if phonemes.is_empty() {
            return Err("no phonemes between the slashes".into());
        }
        return Ok(Pronunciation::Phonemes(phonemes.into()));
    }
    if !how.split_whitespace().all(is_word) {
        return Err("a respelling is plain letters, and phonemes go between slashes".into());
    }
    let words: Vec<&str> = how.split_whitespace().collect();
    Ok(Pronunciation::Respelling(words.join(" ")))
}

/// A single word as speech reads one: letters, with single hyphens or
/// apostrophes inside it.
fn is_word(text: &str) -> bool {
    text.split(['-', '\'', '’'])
        .all(|part| !part.is_empty() && part.chars().all(char::is_alphabetic))
}

/// The vocabulary file, read again whenever its modification time or size
/// changes. Clones share what was read.
#[derive(Debug, Clone, Default)]
pub struct Vocabulary {
    file: Option<PathBuf>,
    loaded: Arc<Mutex<Loaded>>,
}

#[derive(Debug, Default)]
struct Loaded {
    stamp: Option<Stamp>,
    terms: Arc<[String]>,
    said: Arc<[Said]>,
}

impl Vocabulary {
    /// The terms in `file`; none when it is `None` or missing.
    pub fn open(file: Option<PathBuf>) -> Self {
        Self {
            file,
            ..Self::default()
        }
    }

    /// The user's vocabulary file.
    pub fn user() -> Self {
        Self::open(path())
    }

    /// The terms as of now, without their pronunciations. Stats the file on
    /// every call and reads it again only when it changed. Blocks on the
    /// file system.
    pub fn terms(&self) -> Arc<[String]> {
        self.now(true).0
    }

    /// How many terms say how they are pronounced as of now, without
    /// logging, for a screen a log line would land on.
    pub fn pronounced(&self) -> usize {
        self.now(false).1.len()
    }

    /// The terms that say how they are pronounced, and how, as of now.
    /// Checks the file as `terms` does.
    pub fn pronunciations(&self) -> Arc<[Said]> {
        self.now(true).1
    }

    /// The terms and the pronunciations, read again if the file changed,
    /// which is logged when `log`.
    fn now(&self, log: bool) -> (Arc<[String]>, Arc<[Said]>) {
        let Some(file) = &self.file else {
            return Default::default();
        };
        let stamp = Stamp::of(file);
        let mut loaded = self.loaded.lock().unwrap_or_else(PoisonError::into_inner);
        if loaded.stamp != stamp {
            let parsed = read(file, log);
            loaded.terms = parsed.terms.into();
            loaded.said = parsed.said.into();
            loaded.stamp = stamp;
        }
        (loaded.terms.clone(), loaded.said.clone())
    }
}

/// What `file` holds, logging what was read and any problem with it when
/// `log`.
fn read(file: &Path, log: bool) -> Parsed {
    let parsed = match crate::config::read_text(file) {
        Ok(text) => scan(&text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Parsed::default(),
        Err(e) => {
            if log {
                tracing::warn!("vocabulary {}: cannot read it ({e})", file.display());
            }
            Parsed::default()
        }
    };
    if !log {
        return parsed;
    }
    if parsed.capped {
        tracing::warn!(
            "vocabulary {}: only the first {MAX_TERMS} terms are used",
            file.display()
        );
    }
    // Terms are settings, so the log may name them.
    for (term, why) in &parsed.ignored {
        if why == SEVERAL_WORDS {
            tracing::debug!(
                "vocabulary {}: the pronunciation of {term} is ignored: {why}",
                file.display()
            );
        } else {
            tracing::warn!(
                "vocabulary {}: the pronunciation of {term} is ignored: {why}",
                file.display()
            );
        }
    }
    tracing::info!(
        "vocabulary {}: {} terms, {} with a pronunciation",
        file.display(),
        parsed.terms.len(),
        parsed.said.len()
    );
    parsed
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{Duration, SystemTime};

    #[test]
    fn parsing_splits_trims_and_dedupes_keeping_the_first_casing() {
        assert_eq!(
            parse("Kokoro, Codex\nAnthropic , ,kokoro"),
            ["Kokoro", "Codex", "Anthropic"]
        );
        assert_eq!(
            parse("WhisperKit\nCodex CLI\nKokoro"),
            ["WhisperKit", "Codex CLI", "Kokoro"]
        );
        assert_eq!(
            parse("  WhisperKit  \n\tKokoro\t"),
            ["WhisperKit", "Kokoro"]
        );
        assert_eq!(parse("WhisperKit\n\n\nKokoro"), ["WhisperKit", "Kokoro"]);
        assert_eq!(
            parse("WhisperKit\r\nCodex CLI\r\n"),
            ["WhisperKit", "Codex CLI"]
        );
        assert_eq!(parse("Claude Code"), ["Claude Code"], "inner spaces stay");
        assert!(parse("").is_empty());
    }

    #[test]
    fn parsing_skips_comments() {
        assert_eq!(parse("#Codex\nKokoro"), ["Kokoro"]);
        assert_eq!(
            parse("# comment\nWhisperKit\n  # indented\nKokoro"),
            ["WhisperKit", "Kokoro"]
        );
        assert_eq!(
            parse("# a comment, with a comma\nKokoro"),
            ["Kokoro"],
            "the whole line is the comment"
        );
        assert_eq!(parse("Kokoro, #Codex"), ["Kokoro"]);
        assert!(parse("# only\n# comments\n   \n").is_empty());
    }

    #[test]
    fn parsing_keeps_the_first_200_terms() {
        let text = (1..=201)
            .map(|i| format!("term{i}"))
            .collect::<Vec<_>>()
            .join(",");
        let Parsed { terms, capped, .. } = scan(&text);
        assert_eq!(terms.len(), MAX_TERMS);
        assert_eq!(terms.last().unwrap(), "term200");
        assert!(capped);

        let text = (1..=200)
            .map(|i| format!("term{i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let Parsed { terms, capped, .. } = scan(&format!("{text}\nTERM1"));
        assert_eq!(terms.len(), MAX_TERMS);
        assert!(!capped, "a duplicate past the cap is not a dropped term");
    }

    fn respelling(term: &str, text: &str) -> Said {
        (
            term.to_string(),
            Pronunciation::Respelling(text.to_string()),
        )
    }

    fn phonemes(term: &str, phonemes: &str) -> Said {
        (
            term.to_string(),
            Pronunciation::Phonemes(phonemes.to_string()),
        )
    }

    /// The terms of `text` whose pronunciation was ignored.
    fn ignored(text: &str) -> Vec<String> {
        scan(text)
            .ignored
            .into_iter()
            .map(|(term, _)| term)
            .collect()
    }

    #[test]
    fn a_term_may_say_how_it_is_pronounced_after_a_colon() {
        let text = "Supabase\n\
                    mise: meez\n\
                    Adweek: ad week\n\
                    nginx: /ˌɛnʤɪnˈɛks/\n\
                    Claude Code";
        assert_eq!(
            parse(text),
            ["Supabase", "mise", "Adweek", "nginx", "Claude Code"],
            "each term without its pronunciation"
        );
        assert_eq!(
            pronunciations(text),
            [
                respelling("mise", "meez"),
                respelling("Adweek", "ad week"),
                phonemes("nginx", "ˌɛnʤɪnˈɛks"),
            ]
        );
        assert!(ignored(text).is_empty());
    }

    /// Pocket reads text alone, so phonemes are kept as written, for
    /// `tts::pocket` to pass over.
    #[test]
    fn a_phoneme_form_is_skipped_with_one_debug_line() {
        assert_eq!(
            pronunciations("nginx: /ˌɛnʤɪnˈɛks/\nmise: meez\n"),
            [phonemes("nginx", "ˌɛnʤɪnˈɛks"), respelling("mise", "meez")]
        );
        assert_eq!(
            pronunciations("Supabase: /ˈsuː.pə.beɪs/\nZhivago: / ʑɪˈvɑɡoʊ /"),
            [
                phonemes("Supabase", "ˈsuː.pə.beɪs"),
                phonemes("Zhivago", "ʑɪˈvɑɡoʊ"),
            ],
            "the text between the slashes, whatever its symbols"
        );
    }

    #[test]
    fn plain_terms_say_nothing_of_how_they_are_pronounced() {
        let text = "Kokoro, Codex\nClaude Code\n# a comment\nmise:\nAdweek :  ";
        assert_eq!(
            parse(text),
            ["Kokoro", "Codex", "Claude Code", "mise", "Adweek"]
        );
        assert!(pronunciations(text).is_empty());
        assert!(ignored(text).is_empty(), "nothing after the colon");
    }

    #[test]
    fn spaces_around_a_pronunciation_do_not_count() {
        assert_eq!(
            pronunciations("mise:meez\n  Adweek  :   ad   week  \nnginx:/ˌɛnʤɪnˈɛks/"),
            [
                respelling("mise", "meez"),
                respelling("Adweek", "ad week"),
                phonemes("nginx", "ˌɛnʤɪnˈɛks"),
            ]
        );
        assert_eq!(
            parse("mise:meez\n  Adweek  :   ad   week  "),
            ["mise", "Adweek"]
        );
    }

    #[test]
    fn empty_phonemes_are_ignored_and_the_term_kept() {
        let text = "Zhivago: /ʑɪˈvɑɡoʊ/\nmise: meez\nfamily: /ˈfæm(ə)li/\nempty: //\nblank: /  /";
        let parsed = scan(text);
        assert_eq!(
            parsed.terms,
            ["Zhivago", "mise", "family", "empty", "blank"]
        );
        assert_eq!(
            parsed.said,
            [
                phonemes("Zhivago", "ʑɪˈvɑɡoʊ"),
                respelling("mise", "meez"),
                phonemes("family", "ˈfæm(ə)li"),
            ]
        );
        assert_eq!(ignored(text), ["empty", "blank"]);
        let (_, why) = &parsed.ignored[0];
        assert_eq!(why, "no phonemes between the slashes");
    }

    /// What `read` logs of `text`, written to `file`, at `level` and above.
    fn logged(text: &str, level: tracing::Level) -> String {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(FILE);
        fs::write(&file, text).unwrap();
        let out = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = out.clone();
        crate::keep_every_line();
        let subscriber = tracing_subscriber::fmt()
            .with_writer(move || Sink(sink.clone()))
            .with_max_level(level)
            .with_ansi(false)
            .finish();
        tracing::subscriber::with_default(subscriber, || {
            read(&file, true);
        });
        String::from_utf8(out.lock().unwrap().clone()).unwrap()
    }

    struct Sink(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

    impl std::io::Write for Sink {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// With one file for both parts, a term of several words with a way
    /// it is said is listen's line: no warning on every reload, only a
    /// debug line; a pronunciation say cannot use is still warned about.
    #[test]
    fn a_term_of_several_words_is_ignored_quietly() {
        let text = "Claude Code: cloud code\nk8s: kates\nmise: meez\n";
        let warned = logged(text, tracing::Level::WARN);
        assert!(warned.contains("k8s"), "{warned}");
        assert!(!warned.contains("Claude Code"), "{warned}");
        let debugged = logged(text, tracing::Level::DEBUG);
        assert!(debugged.contains("Claude Code"), "{debugged}");
    }

    #[test]
    fn a_pronunciation_applies_to_a_single_word_in_letters() {
        let text = "Claude Code: clawed code\nk8s: kates\nC++: /sˌiːplˌʌsplˈʌs/\nmise: meez";
        assert_eq!(parse(text), ["Claude Code", "k8s", "C++", "mise"]);
        assert_eq!(pronunciations(text), [respelling("mise", "meez")]);
        assert_eq!(ignored(text), ["Claude Code", "k8s", "C++"]);

        // A hyphen or an apostrophe inside a word is part of it.
        assert_eq!(
            pronunciations("read-write: reed right\nO'Reilly: oh riley"),
            [
                respelling("read-write", "reed right"),
                respelling("O'Reilly", "oh riley"),
            ]
        );
    }

    #[test]
    fn a_respelling_is_plain_letters() {
        let text = "mise: m33z\nnginx: /ˌɛnʤɪnˈɛks\nstd::fmt\nAdweek: ad-week";
        assert_eq!(parse(text), ["mise", "nginx", "std", "Adweek"]);
        assert_eq!(pronunciations(text), [respelling("Adweek", "ad-week")]);
        assert_eq!(ignored(text), ["mise", "nginx", "std"]);
    }

    #[test]
    fn commas_separate_terms_with_pronunciations_too() {
        // After a colon they separate the ways a term is said, and speech
        // takes the first.
        assert_eq!(
            pronunciations("mise: meez, Adweek: ad week,nginx: /ˌɛnʤɪnˈɛks/"),
            [respelling("mise", "meez")]
        );
        // So neither a respelling nor phonemes can hold one.
        let text = "Adweek: ad, week\nnginx: /ˌɛn,ʤɪnˈɛks/";
        assert_eq!(parse(text), ["Adweek", "nginx"]);
        assert_eq!(pronunciations(text), [respelling("Adweek", "ad")]);
        assert_eq!(ignored(text), ["nginx"]);
    }

    #[test]
    fn a_term_is_said_as_the_first_way_its_line_gives() {
        assert_eq!(
            parse("Herdr: herder, hurder\nGhostty, Kokoro\n"),
            ["Herdr", "Ghostty", "Kokoro"]
        );
        assert_eq!(
            pronunciations("Herdr: herder, hurder\n"),
            [(
                "Herdr".to_string(),
                Pronunciation::Respelling("herder".into())
            )]
        );
    }

    /// A way marked `~` is how listen mishears the term, never how it is
    /// said: speech takes the first way without the mark, if any, and
    /// warns of nothing.
    #[test]
    fn a_way_marked_with_a_tilde_is_never_a_pronunciation() {
        let text = "Gülsu: ~girls, goolsu, ~gulsa\nHerdr: ~herder\nVoiceInk: ~voice ink\n";
        assert_eq!(parse(text), ["Gülsu", "Herdr", "VoiceInk"]);
        assert_eq!(pronunciations(text), [respelling("Gülsu", "goolsu")]);
        assert!(ignored(text).is_empty());
        for level in [tracing::Level::WARN, tracing::Level::DEBUG] {
            let logged = logged(text, level);
            assert!(!logged.contains("ignored"), "{logged}");
            assert!(!logged.contains("girls"), "{logged}");
        }
    }

    #[test]
    fn a_comment_holds_no_pronunciation() {
        let text = "# mise: meez\nKokoro, #Adweek: ad week\n  # nginx: /ˌɛnʤɪnˈɛks/\nmise: mize";
        assert_eq!(parse(text), ["Kokoro", "mise"]);
        assert_eq!(pronunciations(text), [respelling("mise", "mize")]);
        assert!(ignored(text).is_empty());
    }

    #[test]
    fn a_repeated_term_keeps_its_first_pronunciation() {
        let text = "mise: meez\nMise: mize\nMISE\nKokoro\nkokoro: ko ko ro";
        assert_eq!(parse(text), ["mise", "Kokoro"]);
        assert_eq!(pronunciations(text), [respelling("mise", "meez")]);
        assert!(ignored(text).is_empty());
    }

    #[test]
    fn a_term_with_a_pronunciation_counts_towards_the_cap() {
        let name = |i: u8| format!("word{}{}", (b'a' + i / 26) as char, (b'a' + i % 26) as char);
        let text = (0..=200)
            .map(|i| format!("{}: meez", name(i)))
            .collect::<Vec<_>>()
            .join("\n");
        let parsed = scan(&text);
        assert_eq!(parsed.terms.len(), MAX_TERMS);
        assert_eq!(parsed.said.len(), MAX_TERMS);
        assert_eq!(parsed.said.last().unwrap(), &respelling(&name(199), "meez"));
        assert!(parsed.capped);

        // 150 plain terms leave room for 50 more, pronounced or not.
        let plain = (1..=150)
            .map(|i| format!("term{i}"))
            .collect::<Vec<_>>()
            .join(",");
        let parsed = scan(&format!("{plain}\n{text}"));
        assert_eq!(parsed.terms.len(), MAX_TERMS);
        assert_eq!(parsed.said.len(), 50);
        assert!(parsed.capped);
    }

    fn set_modified(file: &Path, at: SystemTime) {
        fs::File::options()
            .write(true)
            .open(file)
            .unwrap()
            .set_modified(at)
            .unwrap();
    }

    fn listed(vocabulary: &Vocabulary) -> Vec<String> {
        vocabulary.terms().to_vec()
    }

    #[test]
    fn no_file_means_no_terms() {
        assert!(Vocabulary::default().terms().is_empty());
        let dir = tempfile::tempdir().unwrap();
        let vocabulary = Vocabulary::open(Some(dir.path().join(FILE)));
        assert!(vocabulary.terms().is_empty());
    }

    /// Notepad may start a file with one, and PowerShell 5 does whenever
    /// it is told to write UTF-8.
    #[test]
    fn a_byte_order_mark_is_not_part_of_the_first_term() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(FILE);
        fs::write(&file, "\u{FEFF}Codex\r\nmise: meez\r\n").unwrap();
        let vocabulary = Vocabulary::open(Some(file.clone()));
        assert_eq!(listed(&vocabulary), ["Codex", "mise"]);
        assert_eq!(
            vocabulary.pronunciations().to_vec(),
            [respelling("mise", "meez")]
        );

        // PowerShell 5's `>` writes UTF-16, which is no vocabulary at all.
        let utf16: Vec<u8> = "\u{FEFF}Codex\r\n"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        fs::write(&file, utf16).unwrap();
        assert!(vocabulary.terms().is_empty());
    }

    #[test]
    fn the_file_is_read_again_only_when_it_changes() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(FILE);
        let vocabulary = Vocabulary::open(Some(file.clone()));
        let other = vocabulary.clone();

        fs::write(&file, "Codex\n").unwrap();
        let at = SystemTime::now() - Duration::from_secs(60);
        set_modified(&file, at);
        assert_eq!(listed(&vocabulary), ["Codex"], "created after opening");

        // Same size and mtime: what was read stands.
        fs::write(&file, "Kodex\n").unwrap();
        set_modified(&file, at);
        assert_eq!(listed(&vocabulary), ["Codex"], "not read again");

        set_modified(&file, at + Duration::from_secs(1));
        assert_eq!(listed(&vocabulary), ["Kodex"], "read again");
        assert_eq!(listed(&other), ["Kodex"], "clones share it");

        fs::remove_file(&file).unwrap();
        assert!(vocabulary.terms().is_empty(), "file removed");
    }

    #[test]
    fn the_pronunciations_follow_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(FILE);
        let vocabulary = Vocabulary::open(Some(file.clone()));
        assert!(vocabulary.pronunciations().is_empty(), "no file");
        assert!(Vocabulary::default().pronunciations().is_empty());

        fs::write(&file, "Codex\nmise: meez\n").unwrap();
        assert_eq!(
            vocabulary.pronunciations().to_vec(),
            [respelling("mise", "meez")]
        );
        assert_eq!(listed(&vocabulary), ["Codex", "mise"]);

        fs::write(&file, "Codex\nmise: /mˈiz/\nAdweek: ad week\n").unwrap();
        let other = vocabulary.clone();
        assert_eq!(
            other.pronunciations().to_vec(),
            [phonemes("mise", "mˈiz"), respelling("Adweek", "ad week")],
            "read again, and clones share it"
        );

        fs::remove_file(&file).unwrap();
        assert!(vocabulary.pronunciations().is_empty(), "file removed");
    }
}
