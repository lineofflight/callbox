//! Words English's pack says wrong, each respelled as Pocket should read
//! it: the ones a run of Hacker News' most posted words through Pocket,
//! heard back by Parakeet and then by ear, found it missed; and words
//! said two ways, such as live, where the words beside them tell which is
//! meant. The user's vocabulary wins over any of them.

use crate::language::Language;
use When::{After, Before, Ending, Marked, Starting};

/// Each word, then what Pocket reads in its place.
pub const ENGLISH: &[(&str, &str)] = &[
    // As written, its end was heard as memd and mend.
    ("AGENTS.md", "agents dot M D"),
    ("arXiv", "archive"),
    ("Bitwarden", "bit warden"),
    ("CLAUDE.md", "Claude dot M D"),
    ("Godot", "go-doh"),
    ("Herdr", "herder"),
    ("Homelab", "home lab"),
    ("htmx", "H T M X"),
    // As in "not valid": agents never mean the other.
    ("invalid", "in-valid"),
    ("kubectl", "kube control"),
    ("LiveView", "lyive view"),
    ("LoRA", "lora"),
    // Said as massaging where it starts a sentence: the pack spells
    // "Messaging" out, Me-s-s-ag-ing.
    ("messaging", "message-ing"),
    ("mRNA", "M R N A"),
    ("OAuth", "oh-auth"),
    ("Ollama", "oh-lah-ma"),
    ("pnpm", "P N P M"),
    ("PoC", "P O C"),
    ("read-only", "reed-only"),
    // Not "read me", which the pack says as "red me" inside a sentence,
    // and "mes" it says as mess.
    ("README", "reed me"),
    ("README.md", "reed me dot M D"),
    ("READMEs", "reed meez"),
    ("rustc", "rust C"),
    ("stdin", "standard in"),
    ("stdout", "standard out"),
    // Heard by ear, as agents say it of themselves.
    ("subagent", "sub agent"),
    ("subagents", "sub agents"),
    ("Thiel", "teal"),
    ("tmux", "tee mux"),
    ("Twilio", "twill-ee-oh"),
    ("WASM", "wazum"),
    ("xkcd", "X K C D"),
    ("zsh", "Z shell"),
];

/// `user`'s respellings, then, in English, each of `ENGLISH` whose word
/// the user does not respell, in any case.
pub fn with_built_in(mut user: Vec<(String, String)>, language: Language) -> Vec<(String, String)> {
    if language != Language::English {
        return user;
    }
    let mine: Vec<String> = user.iter().map(|(term, _)| term.to_lowercase()).collect();
    user.extend(
        ENGLISH
            .iter()
            .filter(|(term, _)| !mine.contains(&term.to_lowercase()))
            .map(|(term, said)| (term.to_string(), said.to_string())),
    );
    user
}

/// Words said two ways that English's pack, heard by ear, reads in the
/// wrong sense in some places, tried in order: each word; what it reads
/// in that sense; and when it is meant so.
const SENSES: &[(&str, &str, When)] = &[
    // The verb, as in "and live life".
    ("live", "live", Before(&["life"])),
    ("live", "lyive", After(BE)),
    (
        "live",
        "lyive",
        After(&["go", "goes", "going", "gone", "went"]),
    ),
    // As in "done and live": the verb seldom follows "and" in what agents
    // say.
    ("live", "lyive", After(&["and"])),
    // As in "yes, completely live", not "where they live".
    ("live", "lyive", Ending),
    // As in "Live on main.", not "Live with it."
    ("live", "lyive", Starting(&["on", "in"])),
    // As in tiny, not "a minute".
    ("minute", "my-newt", After(BE)),
    // As in "have a read", which the pack reads in the past.
    ("read", "reed", After(&["a"])),
    // The noun, as in "it has read access", is left as written.
    (
        "read",
        "read",
        Before(&[
            "access",
            "permission",
            "permissions",
            "rights",
            "only",
            "and write",
            "or write",
        ]),
    ),
    // As in "marked as read" and "marked them read", which the pack reads
    // in the present.
    ("read", "red", After(&["as"])),
    ("read", "red", Marked),
    ("read", "red", After(HAVE)),
    // Not `BE`, whose 's is also the agent's.
    (
        "read",
        "red",
        After(&[
            "is", "isn't", "are", "aren't", "was", "wasn't", "were", "weren't", "be", "been",
            "being",
        ]),
    ),
];

/// When a word of `SENSES` is meant in that sense.
enum When {
    /// Right before one of these, each a word or a few.
    Before(&'static [&'static str]),
    /// Right after one of these words, or with one of `BETWEEN` between
    /// them, where a word starting with an apostrophe ends one, as `'s`
    /// ends "it's".
    After(&'static [&'static str]),
    /// The first word of a sentence, right before one of these words.
    Starting(&'static [&'static str]),
    /// Ending its clause, with a form of mark among the three words
    /// before it.
    Marked,
    /// Ending its clause, or right before "now" or "yet", where it and any
    /// adverbs before it start the clause or follow a form of be.
    Ending,
}

/// The forms of be.
const BE: &[&str] = &[
    "is", "isn't", "are", "aren't", "was", "wasn't", "were", "weren't", "be", "been", "being",
    "'s", "'re",
];

/// The forms of have.
const HAVE: &[&str] = &[
    "has", "hasn't", "have", "haven't", "had", "hadn't", "having", "'ve",
];

/// A word that may stand between a word of `SENSES` and the one before it
/// that means its sense.
const BETWEEN: &[&str] = &[
    "now",
    "already",
    "still",
    "not",
    "also",
    "finally",
    "officially",
];

/// A word of a text, and what stands before it.
struct Word<'a> {
    at: usize,
    text: &'a str,
    /// In lowercase, to compare.
    lower: String,
    starts_clause: bool,
    starts_sentence: bool,
}

/// `text`, in English, with each word of `SENSES` respelled where it is
/// meant in a sense the pack reads wrong there. A word is left as it is
/// if `respellings`, the user's among them, respell it themselves.
pub fn senses(text: &str, language: Language, respellings: &[(String, String)]) -> String {
    if language != Language::English {
        return text.to_string();
    }
    let words = words(text);
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for (i, word) in words.iter().enumerate() {
        let Some((term, said, _)) = SENSES
            .iter()
            .find(|(term, _, when)| *term == word.lower && when.holds(&words, i))
        else {
            continue;
        };
        if respellings
            .iter()
            .any(|(mine, _)| mine.eq_ignore_ascii_case(term))
        {
            continue;
        }
        out.push_str(&text[last..word.at]);
        let mut said = said.chars();
        if word.text.starts_with(char::is_uppercase) {
            out.extend(said.next().map(|c| c.to_ascii_uppercase()));
        }
        out.extend(said);
        last = word.at + word.text.len();
    }
    out.push_str(&text[last..]);
    out
}

/// The words of `text`, cut at spaces and dashes, without the marks
/// around them: live-reload and read/write are each one word.
fn words(text: &str) -> Vec<Word<'_>> {
    let mut words: Vec<Word> = Vec::new();
    let mut end = 0;
    for part in text.split([' ', '\u{2013}', '\u{2014}']) {
        let word = part.trim_matches(|c: char| !c.is_alphanumeric());
        if word.is_empty() {
            continue;
        }
        let at = word.as_ptr() as usize - text.as_ptr() as usize;
        let gap = &text[end..at];
        let first = words.is_empty();
        words.push(Word {
            at,
            text: word,
            lower: word.to_ascii_lowercase(),
            starts_clause: first || gap.contains(|c: char| !matches!(c, ' ' | '"' | '\'')),
            starts_sentence: first || gap.contains(['.', '!', '?', '\u{2026}']),
        });
        end = at + word.len();
    }
    words
}

impl When {
    /// Whether `words[i]` is where this says.
    fn holds(&self, words: &[Word], i: usize) -> bool {
        match self {
            Before(phrases) => phrases.iter().any(|phrase| {
                phrase.split(' ').enumerate().all(|(n, word)| {
                    words
                        .get(i + 1 + n)
                        .is_some_and(|next| !next.starts_clause && next.lower == word)
                })
            }),
            After(among) => {
                let is = |i| before(words, i).is_some_and(|word| one_of(word, among));
                is(i) || before(words, i).is_some_and(|word| BETWEEN.contains(&word)) && is(i - 1)
            }
            Starting(among) => {
                words[i].starts_sentence
                    && words.get(i + 1).is_some_and(|next| {
                        !next.starts_clause && among.contains(&next.lower.as_str())
                    })
            }
            Marked => {
                ends_clause(words, i)
                    && (i.saturating_sub(2)..=i)
                        .rev()
                        .map_while(|i| before(words, i))
                        .any(|word| matches!(word, "mark" | "marks" | "marked" | "marking"))
            }
            Ending => {
                let closed =
                    ends_clause(words, i) || matches!(words[i + 1].lower.as_str(), "now" | "yet");
                let mut start = i;
                while before(words, start).is_some_and(is_adverb) {
                    start -= 1;
                }
                let be = |i| before(words, i).is_some_and(|word| one_of(word, BE));
                closed
                    && match before(words, start) {
                        None => true,
                        // As in "is it really live?"
                        Some("it" | "this" | "that") => be(start) || be(start - 1),
                        Some(_) => be(start),
                    }
            }
        }
    }
}

/// The word right before `words[i]` in its clause, in lowercase.
fn before<'a>(words: &'a [Word], i: usize) -> Option<&'a str> {
    (!words[i].starts_clause).then(|| words[i - 1].lower.as_str())
}

/// Whether a clause ends after `words[i]`.
fn ends_clause(words: &[Word], i: usize) -> bool {
    words.get(i + 1).is_none_or(|next| next.starts_clause)
}

/// Whether `word` is one of `among`, or ends in one that starts with an
/// apostrophe; but "let's" is no form of be.
fn one_of(word: &str, among: &[&str]) -> bool {
    word != "let's"
        && among
            .iter()
            .any(|a| *a == word || a.starts_with('\'') && word.ends_with(a))
}

/// Whether `word` is an adverb, as far as its letters tell.
fn is_adverb(word: &str) -> bool {
    BETWEEN.contains(&word) || word == "yet" || word.ends_with("ly")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tts::pocket::text::prepare;
    use Language::{English, French};

    fn pair(term: &str, said: &str) -> (String, String) {
        (term.to_string(), said.to_string())
    }

    #[test]
    fn english_reads_the_words_it_says_wrong_respelled() {
        let respellings = with_built_in(Vec::new(), English);
        assert_eq!(
            prepare(
                "Pipe stdin through tmux, then check OAuth.",
                English,
                &respellings
            ),
            "Pipe standard in through tee mux, then check oh-auth."
        );
        assert_eq!(
            prepare("Phoenix LiveView runs on Godot.", English, &respellings),
            "Phoenix lyive view runs on go-doh."
        );
        assert_eq!(
            prepare("The volume is mounted read-only.", English, &respellings),
            "The volume is mounted reed-only."
        );
    }

    #[test]
    fn readme_is_said_as_two_words_in_any_case() {
        let respellings = with_built_in(Vec::new(), English);
        for (text, said) in [
            (
                "Those README bullets are trimmed.",
                "Those reed me bullets are trimmed.",
            ),
            ("The Readme and the readme.", "The reed me and the reed me."),
            ("Both READMEs agree.", "Both reed meez agree."),
        ] {
            assert_eq!(prepare(text, English, &respellings), said);
        }
    }

    /// Each of `said` read as its pair, English's own respellings on.
    fn assert_said(said: &[(&str, &str)]) {
        let respellings = with_built_in(Vec::new(), English);
        for (text, said) in said {
            assert_eq!(prepare(text, English, &respellings), *said);
        }
    }

    /// Each of `texts` read as written, English's own respellings on.
    fn assert_left_alone(texts: &[&str]) {
        let respellings = with_built_in(Vec::new(), English);
        for text in texts {
            assert_eq!(prepare(text, English, &respellings), *text);
        }
    }

    #[test]
    fn live_as_in_go_live_is_said_so() {
        assert_said(&[
            (
                "The fix is live in production.",
                "The fix is lyive in production.",
            ),
            (
                "The site went live an hour ago.",
                "The site went lyive an hour ago.",
            ),
            ("Ready to go live?", "Ready to go lyive?"),
            ("It goes live tonight.", "It goes lyive tonight."),
            ("We're going live.", "We're going lyive."),
            ("The new build is now live.", "The new build is now lyive."),
            ("It's officially live.", "It's officially lyive."),
            (
                "Once it\u{2019}s live, it goes away.",
                "Once it's lyive, it goes away.",
            ),
            ("It's live now.", "It's lyive now."),
            ("It's live\u{2014}finally.", "It's lyive\u{2014}finally."),
            ("It is \"live\" now.", "It is \"lyive\" now."),
            ("It isn't live yet.", "It isn't lyive yet."),
            ("Everything's live now.", "Everything's lyive now."),
            ("We're live.", "We're lyive."),
            ("Done and live.", "Done and lyive."),
            ("Merged, built and live.", "Merged, built and lyive."),
            ("Merged and now live.", "Merged and now lyive."),
            ("Live on main.", "Lyive on main."),
            ("Done. Live in production.", "Done. Lyive in production."),
        ]);
    }

    #[test]
    fn live_that_ends_a_clause_on_its_own_or_after_adverbs_is_said_as_in_go_live() {
        assert_said(&[
            ("Merged, pushed, live.", "Merged, pushed, lyive."),
            ("Yes, completely live.", "Yes, completely lyive."),
            ("It is completely live.", "It is completely lyive."),
            ("Now live.", "Now lyive."),
            ("Done, now fully live.", "Done, now fully lyive."),
            ("Not yet live.", "Not yet lyive."),
            ("Yes, completely live now.", "Yes, completely lyive now."),
            ("Fully live (and tested).", "Fully lyive (and tested)."),
            ("Is it live?", "Is it lyive?"),
            ("Is it really live?", "Is it really lyive?"),
            ("It\u{2019}s completely live", "It's completely lyive."),
        ]);
    }

    #[test]
    fn live_as_in_where_they_live_is_left_alone() {
        assert_left_alone(&[
            "Where do the config files live now?",
            "Where do they live?",
            "I can live with that.",
            "Let's live with it.",
            "Let's not live there.",
            "It's alive, and it lives on.",
            "The tokens live in memory.",
            "Where they live is up to you.",
            "They live and work there.",
            "Live and let live.",
            "Live with it for a few days.",
            "Where does it live?",
            "Let it live.",
            "We should live in peace.",
            "Live life to the full.",
            "Go out and live life.",
            "Long live the king.",
            "They still live.",
            "Where people actually live.",
            "Let it simply live.",
            "They happily live, then die.",
            "Does it really live?",
            "That's where I currently live.",
            "They can finally live.",
            "The branch is live-rules.",
        ]);
        assert_eq!(prepare("C'est live.", French, &[]), "C'est live.");
        assert_eq!(prepare("It is live.", French, &[]), "It is live.");
    }

    #[test]
    fn read_in_the_past_is_said_so() {
        assert_said(&[
            ("Marked them read.", "Marked them red."),
            ("Marked as read.", "Marked as red."),
            ("Mark them as read.", "Mark them as red."),
            ("Mark all emails read.", "Mark all emails red."),
            ("The file was read twice.", "The file was red twice."),
            ("The agent has read it.", "The agent has red it."),
            ("It had already read it.", "It had already red it."),
            ("I've read the docs.", "I've red the docs."),
            ("I have not read it.", "I have not red it."),
            ("The logs were read.", "The logs were red."),
            ("It can be read later.", "It can be red later."),
        ]);
    }

    #[test]
    fn a_read_is_said_as_the_present() {
        assert_said(&[
            (
                "Have a read and tell me what you think.",
                "Have a reed and tell me what you think.",
            ),
            ("It's worth a read.", "It's worth a reed."),
            ("Add a read replica.", "Add a reed replica."),
        ]);
    }

    #[test]
    fn read_in_the_present_is_left_alone() {
        assert_left_alone(&[
            "I read the logs yesterday.",
            "Read the docs first.",
            "I'll read it now.",
            "Let them read.",
            "Let's read it again.",
            "I want to read it.",
            "I read it and marked the rest.",
            "The token has read access.",
            "It has read and write access.",
            "The key had read permissions.",
            "The disk is read only.",
            "The app has read/write access.",
        ]);
    }

    #[test]
    fn minute_as_in_tiny_is_said_so() {
        assert_said(&[
            ("The difference is minute.", "The difference is my-newt."),
            (
                "There are minute differences.",
                "There are my-newt differences.",
            ),
            ("It's minute.", "It's my-newt."),
        ]);
        assert_left_alone(&[
            "Give it a minute.",
            "It is a minute past.",
            "Let's minute the meeting.",
            "Every minute counts.",
        ]);
    }

    #[test]
    fn a_markdown_file_is_said_by_its_letters() {
        assert_said(&[
            (
                "AGENTS.md says so. It's in CLAUDE.md.",
                "Agents dot M D says so. It's in Claude dot M D.",
            ),
            ("I updated README.md too.", "I updated reed me dot M D too."),
        ]);
        assert_left_alone(&["Two agents finished."]);
    }

    /// Telling these apart takes the part of speech.
    #[test]
    fn other_words_said_two_ways_are_left_as_written() {
        assert_left_alone(&["Separate the parsing.", "Record a clip.", "Wind it down."]);
    }

    #[test]
    fn the_user_s_word_wins_over_its_sense() {
        let respellings = with_built_in(vec![pair("Live", "liv"), pair("read", "reade")], English);
        assert_eq!(
            prepare("The fix is live and was read.", English, &respellings),
            "The fix is liv and was reade."
        );
    }

    #[test]
    fn invalid_is_said_as_agents_mean_it() {
        let respellings = with_built_in(Vec::new(), English);
        assert_eq!(
            prepare("That's an invalid path.", English, &respellings),
            "That's an in-valid path."
        );
    }

    #[test]
    fn messaging_is_not_said_as_massaging() {
        let respellings = with_built_in(Vec::new(), English);
        assert_eq!(
            prepare("Messaging the orchestrator.", English, &respellings),
            "Message-ing the orchestrator."
        );
    }

    #[test]
    fn subagents_are_said_as_two_words() {
        let respellings = with_built_in(Vec::new(), English);
        assert_eq!(
            prepare(
                "Two subagents finished and one subagent failed.",
                English,
                &respellings
            ),
            "Two sub agents finished and one sub agent failed."
        );
    }

    #[test]
    fn the_user_s_respelling_wins_in_any_case() {
        let respellings = with_built_in(vec![pair("TMUX", "tea mux")], English);
        assert!(respellings.contains(&pair("TMUX", "tea mux")));
        assert!(!respellings.iter().any(|(term, _)| term == "tmux"));
        assert!(respellings.contains(&pair("stdin", "standard in")));
    }

    #[test]
    fn other_languages_read_only_the_user_s() {
        let user = vec![pair("mise", "meez")];
        assert_eq!(with_built_in(user.clone(), French), user);
    }

    /// As the vocabulary takes them: one word, in letters with single
    /// hyphens inside, or a file's dot, each once.
    #[test]
    fn each_word_is_one_word_in_letters_once() {
        let mut seen = std::collections::HashSet::new();
        for (term, said) in ENGLISH {
            assert!(
                term.split(['-', '.'])
                    .all(|part| !part.is_empty() && part.chars().all(char::is_alphabetic)),
                "{term}"
            );
            assert!(!said.is_empty(), "{term}");
            assert!(seen.insert(term.to_lowercase()), "{term} twice");
        }
    }
}
