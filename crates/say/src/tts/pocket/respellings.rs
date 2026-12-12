//! Words English's pack says wrong, each respelled as Pocket should read
//! it: the ones a run of Hacker News' most posted words through Pocket,
//! heard back by Parakeet and then by ear, found it missed; and words
//! said two ways, such as live, that it reads in the wrong sense in some
//! places, found by ear. The user's vocabulary wins over any of them.

use crate::language::Language;
use crate::tts::tagger;
use When::{After, AfterUnless, Amid, Before, BeforeAnd, Ending, Marked, Starting, Tagged};

/// Each word, then what Pocket reads in its place.
pub const ENGLISH: &[(&str, &str)] = &[
    ("arXiv", "archive"),
    ("Bitwarden", "bit warden"),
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
    // As in "live life", which the tagger takes for the adjective.
    ("live", "live", Before(&["life"])),
    // As in "go live", and in a name, as in "Live Share".
    ("live", "lyive", Tagged(&["JJ", "RB", "NN", "NNP"])),
    // As in "it has live access" and "enable live reload", which the
    // tagger takes for the verb: the verb seldom follows another and
    // comes before a noun. A modal counts, as in "should live mode
    // press Enter?".
    (
        "live",
        "lyive",
        Amid(
            &["MD", "VB", "VBD", "VBG", "VBN", "VBP", "VBZ"],
            &["NN", "NNS", "NNP", "NNPS", "VBG"],
        ),
    ),
    // As in "yes, completely live" and "now live", which the tagger takes
    // for the verb: the verb has a subject, "to" or a modal before its
    // adverbs.
    ("live", "lyive", Ending),
    // As in "done and live", which the tagger takes for the verb, and the
    // verb seldom follows "and" in what agents say.
    ("live", "lyive", After(&["and"])),
    // As in "see it live", which the tagger takes for the verb too: the
    // verb follows these only after a word such as does, will or let.
    (
        "live",
        "lyive",
        AfterUnless(&["it", "them", "this"], HELPERS),
    ),
    // As in "live and pushed", which the tagger takes for the verb where
    // nothing comes before it: the verb is joined to another verb in the
    // present, as in "they live and work there".
    ("live", "lyive", BeforeAnd(&["VBN", "VBD", "VBG", "JJ"])),
    // As in "Live on main.", not "Live with it."
    ("live", "lyive", Starting(&["on", "in"])),
    // As in tiny, not "a minute", which the tagger takes it for.
    ("minute", "my-newt", After(BE)),
    ("attribute", "at-tribute", Tagged(&["NN", "NNP"])),
    // As in "marked as read" and "marked them read", which the pack reads
    // in the present, and the tagger takes for a noun or the present verb.
    ("read", "red", After(&["as"])),
    ("read", "red", Marked),
    // As in "have a read", which the pack reads in the past.
    ("read", "reed", Tagged(&["NN"])),
    ("read", "reed", After(&["a"])),
    ("estimate", "esti-mate", Tagged(VERB)),
    ("delegate", "dele-gate", Tagged(VERB)),
    ("present", "prih-zent", Tagged(VERB)),
    ("record", "re-cord", Tagged(VERB)),
    ("separate", "separ-ate", Tagged(VERB)),
    ("tear", "tare", Tagged(VERB)),
    // Whined, which the pack's tokenizer splits alike in either case:
    // wined, inside a sentence, splits as win-ed and reads as the noun.
    ("wind", "whined", Tagged(VERB)),
];

/// When a word of `SENSES` is meant in that sense.
enum When {
    /// Tagged one of these where it stands, as spaCy's tagger tags it.
    Tagged(&'static [&'static str]),
    /// Right after a word tagged one of the first, and right before one
    /// tagged one of the second.
    Amid(&'static [&'static str], &'static [&'static str]),
    /// Right before one of these words.
    Before(&'static [&'static str]),
    /// Right after one of these words, where a word starting with an
    /// apostrophe ends one, as `'s` ends "it's".
    After(&'static [&'static str]),
    /// Right after one of the first words, unless that word follows one
    /// of the second.
    AfterUnless(&'static [&'static str], &'static [&'static str]),
    /// Right before "and" and a word tagged one of these.
    BeforeAnd(&'static [&'static str]),
    /// The first word of a sentence, right before one of these words.
    Starting(&'static [&'static str]),
    /// Ending its clause, with a form of mark among the three words
    /// before it.
    Marked,
    /// Ending its clause, or right before "now" or "yet", after adverbs
    /// that start the clause or follow a form of be.
    Ending,
}

/// The tags of a verb as these words are written: the base form, as in
/// "I'll record it", and the present, as in "we record it".
const VERB: &[&str] = &["VB", "VBP"];

/// The forms of be.
const BE: &[&str] = &[
    "is", "isn't", "are", "aren't", "was", "wasn't", "were", "weren't", "be", "been", "being",
    "'s", "'re",
];

/// The words a verb's subject or object follows before the verb itself,
/// as in "does it live there" and "let them live".
const HELPERS: &[&str] = &[
    "does",
    "doesn't",
    "did",
    "didn't",
    "will",
    "won't",
    "would",
    "wouldn't",
    "can",
    "can't",
    "cannot",
    "could",
    "couldn't",
    "should",
    "shouldn't",
    "shall",
    "may",
    "might",
    "must",
    "let",
    "lets",
    "letting",
    "help",
    "helps",
    "helping",
    "that",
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

/// `text`, in English, with each word of `SENSES` respelled where it is
/// meant in a sense the pack reads wrong there. A word is left as it is
/// if `respellings`, the user's among them, respell it themselves. Text
/// with none of them in it is not tagged.
pub fn senses(text: &str, language: Language, respellings: &[(String, String)]) -> String {
    if language != Language::English {
        return text.to_string();
    }
    let ours = |word: &str| {
        let word = word.to_string();
        SENSES.iter().filter(move |(term, ..)| {
            term.eq_ignore_ascii_case(&word)
                && !respellings
                    .iter()
                    .any(|(mine, _)| mine.eq_ignore_ascii_case(term))
        })
    };
    let words = tagger::split(text);
    if !words.iter().any(|(_, word)| ours(word).next().is_some()) {
        return text.to_string();
    }
    let tags = tagger::shared().tag(&words.iter().map(|(_, word)| *word).collect::<Vec<_>>());
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    let next = |i: usize| words.get(i).map_or("", |(_, word)| *word);
    for (i, (&(at, word), &tag)) in words.iter().zip(&tags).enumerate() {
        let Some((_, said, _)) = ours(word).find(|(.., when)| match when {
            Tagged(among) => among.contains(&tag),
            Amid(before, after) => {
                i.checked_sub(1)
                    .and_then(|i| tags.get(i))
                    .is_some_and(|tag| before.contains(tag))
                    && tags.get(i + 1).is_some_and(|tag| after.contains(tag))
            }
            Before(words) => words.contains(&next(i + 1).to_ascii_lowercase().as_str()),
            BeforeAnd(among) => {
                next(i + 1).eq_ignore_ascii_case("and")
                    && tags.get(i + 2).is_some_and(|tag| among.contains(tag))
            }
            Starting(words) => {
                word_before(&text[..at]).0.is_empty()
                    && words.contains(&next(i + 1).to_ascii_lowercase().as_str())
            }
            Ending => ends(&words, &tags, i),
            Marked => marked(&words, i),
            After(words) => follows(&text[..at], words),
            AfterUnless(words, unless) => {
                let (last, rest) = word_before(&text[..at]);
                let is = |word: &str, among: &[&str]| {
                    let word = word.to_ascii_lowercase().replace('\u{2019}', "'");
                    among.contains(&word.as_str())
                };
                is(last, words) && !is(word_before(rest).0, unless)
            }
        }) else {
            continue;
        };
        out.push_str(&text[last..at]);
        let mut said = said.chars();
        if word.starts_with(char::is_uppercase) {
            out.extend(said.next().map(|c| c.to_ascii_uppercase()));
        }
        out.extend(said);
        last = at + word.len();
    }
    out.push_str(&text[last..]);
    out
}

/// Whether `words[i]` is `Marked`.
fn marked(words: &[(usize, &str)], i: usize) -> bool {
    let punctuation = |word: &str| !word.contains(char::is_alphanumeric);
    words.get(i + 1).is_none_or(|(_, word)| punctuation(word))
        && words[..i]
            .iter()
            .rev()
            .take(3)
            .take_while(|(_, word)| !punctuation(word))
            .any(|(_, word)| {
                matches!(
                    word.to_ascii_lowercase().as_str(),
                    "mark" | "marks" | "marked" | "marking"
                )
            })
}

/// Whether `words[i]` is `Ending` as tagged.
fn ends(words: &[(usize, &str)], tags: &[&str], i: usize) -> bool {
    let word = |i: usize| words[i].1.to_ascii_lowercase().replace('\u{2019}', "'");
    let punctuation = |i: usize| !words[i].1.contains(char::is_alphanumeric);
    let closed =
        i + 1 == words.len() || punctuation(i + 1) || matches!(word(i + 1).as_str(), "now" | "yet");
    let start = tags[..i]
        .iter()
        .rposition(|&tag| tag != "RB")
        .map_or(0, |i| i + 1);
    let be = |i: usize| BE.contains(&word(i).as_str());
    // As in "is it really live?"
    let opens = |i: usize| {
        punctuation(i)
            || be(i)
            || i > 0 && be(i - 1) && matches!(word(i).as_str(), "it" | "this" | "that")
    };
    closed && start < i && (start == 0 || opens(start - 1))
}

/// Whether `before`, the text before a word, ends in one of `words`.
fn follows(before: &str, words: &[&str]) -> bool {
    let (last, rest) = word_before(before);
    let mut last = last.to_ascii_lowercase();
    if BETWEEN.contains(&last.as_str()) {
        last = word_before(rest).0.to_ascii_lowercase();
    }
    words
        .iter()
        .any(|word| *word == last || word.starts_with('\'') && last.ends_with(word))
}

/// The last word of `before`, `""` if a sentence starts after it, and
/// what comes before that word.
fn word_before(before: &str) -> (&str, &str) {
    let before = before.trim_end();
    if before.is_empty() || before.ends_with(['.', '!', '?']) {
        return ("", "");
    }
    let start = before.rfind(' ').map_or(0, |i| i + 1);
    (&before[start..], &before[..start])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tts::pocket::text::prepare;
    use crate::tts::sentences::pieces;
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

    #[test]
    fn read_as_in_have_a_read_is_said_so() {
        let respellings = with_built_in(Vec::new(), English);
        for (text, said) in [
            (
                "Have a read and tell me what you think.",
                "Have a reed and tell me what you think.",
            ),
            ("It's worth a read.", "It's worth a reed."),
            ("Give it a quick read.", "Give it a quick reed."),
            ("That was a good read.", "That was a good reed."),
        ] {
            assert_eq!(prepare(text, English, &respellings), said);
        }
    }

    #[test]
    fn read_as_in_marked_read_is_said_in_the_past() {
        let respellings = with_built_in(Vec::new(), English);
        for (text, said) in [
            (
                "Archived all twelve completed membership threads and marked them read.",
                "Archived all twelve completed membership threads and marked them red.",
            ),
            ("Marked them read.", "Marked them red."),
            ("Marked it read.", "Marked it red."),
            ("Marked as read.", "Marked as red."),
            ("Mark them as read.", "Mark them as red."),
            ("Mark all emails read.", "Mark all emails red."),
        ] {
            assert_eq!(prepare(text, English, &respellings), said);
        }
    }

    #[test]
    fn read_as_a_verb_is_left_alone() {
        let respellings = with_built_in(Vec::new(), English);
        for text in [
            "I read the logs yesterday.",
            "Read the docs first.",
            "The file was read twice.",
            "Have you read it?",
            "I'll read it now.",
            "Let them read.",
            "Read it again.",
            "I want to read it.",
            "I read it and marked the rest.",
        ] {
            assert_eq!(prepare(text, English, &respellings), text);
        }
    }

    #[test]
    fn live_as_in_go_live_is_said_so() {
        let respellings = with_built_in(Vec::new(), English);
        for (text, said) in [
            (
                "The fix is live in production.",
                "The fix is lyive in production.",
            ),
            (
                "The site went live an hour ago.",
                "The site went lyive an hour ago.",
            ),
            ("The new build is now live.", "The new build is now lyive."),
            (
                "Once it\u{2019}s live, it goes away.",
                "Once it's lyive, it goes away.",
            ),
            ("It isn't live yet.", "It isn't lyive yet."),
            ("Live reload picks it up.", "Lyive reload picks it up."),
            ("Done. Live reload is on.", "Done. Lyive reload is on."),
            ("Done and live.", "Done and lyive."),
            ("Merged, built and live.", "Merged, built and lyive."),
            ("Everything's live now.", "Everything's lyive now."),
            ("The site\u{2019}s live.", "The site's lyive."),
            ("We're live.", "We're lyive."),
            (
                "Yeah. Yes, once live chasing is in place.",
                "Yeah. Yes, once lyive chasing is in place.",
            ),
            ("Turn on live typing.", "Turn on lyive typing."),
            ("Watch the live demo first.", "Watch the lyive demo first."),
            (
                "Once live, the flag can go.",
                "Once lyive, the flag can go.",
            ),
            ("It is, live or not.", "It is, lyive or not."),
            ("Live and pushed.", "Lyive and pushed."),
            ("Fixed, live and pushed.", "Fixed, lyive and pushed."),
            (
                "Everything is merged, live and pushed.",
                "Everything is merged, lyive and pushed.",
            ),
            ("Done: live and installed.", "Done: lyive and installed."),
            ("Live and working.", "Lyive and working."),
            ("Now live and pushed.", "Now lyive and pushed."),
            ("Live on main.", "Lyive on main."),
            ("Live in production.", "Lyive in production."),
            ("Let's see it live.", "Let's see it lyive."),
            (
                "Let\u{2019}s see it live in the browser.",
                "Let's see it lyive in the browser.",
            ),
            ("You can watch it live.", "You can watch it lyive."),
            ("Try it live.", "Try it lyive."),
            ("Just do it live.", "Just do it lyive."),
            ("Want to see them live?", "Want to see them lyive?"),
            ("Let's see this live.", "Let's see this lyive."),
            ("Shall I show it live?", "Shall I show it lyive?"),
        ] {
            assert_eq!(prepare(text, English, &respellings), said);
        }
    }

    #[test]
    fn live_before_what_it_describes_is_said_as_in_go_live() {
        let respellings = with_built_in(Vec::new(), English);
        for (text, said) in [
            ("live bookkeeping access", "Lyive bookkeeping access."),
            ("Live bookkeeping access.", "Lyive bookkeeping access."),
            (
                "Give it live bookkeeping access.",
                "Give it lyive bookkeeping access.",
            ),
            (
                "I need live bookkeeping access.",
                "I need lyive bookkeeping access.",
            ),
            (
                "The agent now has live bookkeeping access.",
                "The agent now has lyive bookkeeping access.",
            ),
            (
                "Does it have live bookkeeping access?",
                "Does it have lyive bookkeeping access?",
            ),
            (
                "With that, the agent has live bookkeeping access through FreeAgent.",
                "With that, the agent has lyive bookkeeping access through FreeAgent.",
            ),
            (
                "Live Bookkeeping Access is on.",
                "Lyive Bookkeeping Access is on.",
            ),
            ("Enable live reload.", "Enable lyive reload."),
            (
                "Should live mode press Enter?",
                "Should lyive mode press Enter?",
            ),
            ("Can live dictation work?", "Can lyive dictation work?"),
            ("Will live reload run?", "Will lyive reload run?"),
            ("Does live mode work?", "Does lyive mode work?"),
            ("It supports live reload.", "It supports lyive reload."),
            ("It does live reload.", "It does lyive reload."),
            ("Check live status.", "Check lyive status."),
            ("Turn on live dictation.", "Turn on lyive dictation."),
            (
                "Watch the live streaming preview.",
                "Watch the lyive streaming preview.",
            ),
        ] {
            assert_eq!(prepare(text, English, &respellings), said);
        }
    }

    #[test]
    fn live_as_in_where_they_live_is_left_alone() {
        let respellings = with_built_in(Vec::new(), English);
        for text in [
            "Where do the config files live now?",
            "I can live with that.",
            "Let's live with it.",
            "It's alive, and it lives on.",
            "The tokens live in memory.",
            "Where they live is up to you.",
            "Both files live side by side.",
            "They live and work there.",
            "Live and let live.",
            "Live with it for a few days.",
            "The files live in memory.",
            "Where does it live?",
            "Does it live in memory?",
            "Why didn't it live there?",
            "Where should it live?",
            "Let it live.",
            "We should live here.",
            "We should live in peace.",
            "Should live in peace.",
            "Let them live there.",
            "The files that live there stay.",
            "They live here.",
            "They do live here.",
            "Live a good life.",
            "Live life.",
            "Live life to the full.",
            "Live and work there.",
            "We'd rather live side by side.",
            "Cats live nine lives.",
            "Long live the king.",
        ] {
            assert_eq!(prepare(text, English, &respellings), text);
        }
        assert_eq!(prepare("C'est live.", French, &[]), "C'est live.");
    }

    #[test]
    fn live_after_an_adverb_that_ends_a_clause_is_said_as_in_go_live() {
        let respellings = with_built_in(Vec::new(), English);
        for (text, said) in [
            ("Yes, completely live.", "Yes, completely lyive."),
            ("Completely live.", "Completely lyive."),
            ("It is completely live.", "It is completely lyive."),
            ("Now live.", "Now lyive."),
            ("Fully live.", "Fully lyive."),
            ("Done, now fully live.", "Done, now fully lyive."),
            ("Not live.", "Not lyive."),
            ("Not yet live.", "Not yet lyive."),
            ("Yes, completely live now.", "Yes, completely lyive now."),
            ("Fully live (and tested).", "Fully lyive (and tested)."),
            ("Is it really live?", "Is it really lyive?"),
            ("It\u{2019}s completely live", "It's completely lyive."),
        ] {
            assert_eq!(prepare(text, English, &respellings), said);
        }
    }

    #[test]
    fn live_after_an_adverb_with_a_subject_is_left_alone() {
        let respellings = with_built_in(Vec::new(), English);
        for text in [
            "They still live.",
            "We barely live there.",
            "People actually live in that building.",
            "They still live here.",
            "Where people actually live.",
            "We only live once.",
            "Let it simply live.",
            "They happily live, then die.",
            "He may well live.",
            "Where do they actually live?",
            "Does it really live?",
            "That's where I currently live.",
            "The city where they now live.",
            "They can finally live.",
            "I could never live.",
            "To truly live.",
            "The tests now live.",
        ] {
            assert_eq!(prepare(text, English, &respellings), text);
        }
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
    fn a_verb_is_said_as_the_verb_wherever_it_stands() {
        let respellings = with_built_in(Vec::new(), English);
        for (text, said) in [
            (
                "Wind down the old workers first.",
                "Whined down the old workers first.",
            ),
            (
                "Tear it out and start again.",
                "Tare it out and start again.",
            ),
            (
                "Separate the parsing from the rest.",
                "Separ-ate the parsing from the rest.",
            ),
            ("Estimate the size first.", "Esti-mate the size first."),
            ("Delegate the tests.", "Dele-gate the tests."),
            ("Done. Record a short clip.", "Done. Re-cord a short clip."),
            ("Present both choices.", "Prih-zent both choices."),
            (
                "We should separate the two.",
                "We should separ-ate the two.",
            ),
            ("I'll record the timings.", "I'll re-cord the timings."),
            ("Let the jobs wind down.", "Let the jobs whined down."),
            ("Time to wind down.", "Time to whined down."),
            (
                "It's past ten, time to wind down.",
                "It's past ten, time to whined down.",
            ),
            (
                "Wind down the workers first.",
                "Whined down the workers first.",
            ),
            ("We'll wind it up tomorrow.", "We'll whined it up tomorrow."),
        ] {
            assert_eq!(prepare(text, English, &respellings), said);
        }
    }

    /// As an agent said it, cut into the pieces it is spoken in.
    #[test]
    fn wind_inside_a_sentence_is_said_as_the_verb() {
        let respellings = with_built_in(Vec::new(), English);
        let reply = "Thanks. My guess is you heard it before yesterday's fix landed, \
            since the old rule only caught it at the start of a sentence. Here's the test: \
            it's late enough, so time to wind down. Did that sound right?";
        let said: Vec<String> = pieces(reply)
            .iter()
            .map(|piece| prepare(piece.text, English, &respellings))
            .collect();
        assert_eq!(
            said[2],
            "Here's the test: it's late enough, so time to whined down."
        );
        assert!(said.iter().all(|piece| !piece.contains("wined")));
    }

    #[test]
    fn a_word_in_a_sense_pocket_reads_wrong_is_respelled() {
        let respellings = with_built_in(Vec::new(), English);
        for (text, said) in [
            ("I'd estimate an hour.", "I'd esti-mate an hour."),
            (
                "That attribute is deprecated.",
                "That at-tribute is deprecated.",
            ),
            ("This attribute is new.", "This at-tribute is new."),
            (
                "The class attribute is missing.",
                "The class at-tribute is missing.",
            ),
            ("The difference is minute.", "The difference is my-newt."),
            (
                "There are minute differences.",
                "There are my-newt differences.",
            ),
            ("It's minute.", "It's my-newt."),
        ] {
            assert_eq!(prepare(text, English, &respellings), said);
        }
    }

    #[test]
    fn those_words_are_left_alone_in_the_sense_pocket_reads_right() {
        let respellings = with_built_in(Vec::new(), English);
        for text in [
            "Separate files would help.",
            "Separate, then merge.",
            "Record count is wrong.",
            "Present in every build.",
            "All three are present.",
            "Keep them in separate files.",
            "Keep a record of it.",
            "My estimate is an hour.",
            "Send a delegate.",
            "The wind is strong.",
            "The wind picked up.",
            "Exposed to wind and rain.",
            "I'd attribute it to the cache.",
            "Give it a minute.",
            "It is a minute past.",
        ] {
            assert_eq!(prepare(text, English, &respellings), text);
        }
    }

    #[test]
    fn the_user_s_word_wins_over_its_sense() {
        let respellings = with_built_in(vec![pair("separate", "sep-rit")], English);
        assert_eq!(
            prepare("Separate the parsing.", English, &respellings),
            "Sep-rit the parsing."
        );
    }

    #[test]
    fn the_user_s_live_wins() {
        let respellings = with_built_in(vec![pair("Live", "liv")], English);
        assert_eq!(
            prepare("The fix is live.", English, &respellings),
            "The fix is liv."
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
    /// hyphens inside, each once.
    #[test]
    fn each_word_is_one_word_in_letters_once() {
        let mut seen = std::collections::HashSet::new();
        for (term, said) in ENGLISH {
            assert!(
                term.split('-')
                    .all(|part| !part.is_empty() && part.chars().all(char::is_alphabetic)),
                "{term}"
            );
            assert!(!said.is_empty(), "{term}");
            assert!(seen.insert(term.to_lowercase()), "{term} twice");
        }
    }
}
