//! `vocabulary.txt`, which say reads too, in `common::vocabulary`'s
//! format: words the recogniser has never heard, each with the ways it
//! mishears them.
//!
//! ```text
//! # comments start with a hash
//! Herdr: herder, hurder
//! VoiceInk: voice ink, voice sync
//! Ghostty, Kokoro
//! Gülsu: goolsu, ~girls
//! ```
//!
//! Each alias, and the term itself, is replaced by the term as written
//! wherever it is heard as a whole word, whatever its case. Agents read a
//! misheard word in context, so only names with no English look-alike are
//! worth listing so. A way marked `~` is a sound: a word of its own the
//! term is misheard as, which is never replaced outright. Where the
//! recogniser hears it, it scores the term on the same audio
//! (`engine::bias`), and the audio decides.
//!
//! A project's own lines, from its entry in the config file (see
//! `project`), go before the user's: its terms and its ways of hearing a
//! word stand where both list one. Terms learned from its docs (`learn`)
//! go between the two, and the built-in ones (`builtin`) after them all.

use common::vocabulary::{Entry, MAX_TERMS, entries};
use std::collections::{HashMap, HashSet};
use std::path::Path;

/// One replacement: the lowercased words heard, and what to type instead.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    pub heard: Vec<String>,
    pub term: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Vocabulary {
    rules: Vec<Rule>,
    /// The ways marked `~`: what a term is misheard as, for the recogniser
    /// to score, never replaced.
    sounds: Vec<Rule>,
    /// Every term, in the order listed.
    terms: Vec<String>,
    /// How many of `terms`, first, are a project's entry's.
    project: usize,
}

impl Vocabulary {
    pub fn parse(text: &str) -> Vocabulary {
        let mut rules: Vec<Rule> = Vec::new();
        let mut sounds: Vec<Rule> = Vec::new();
        let mut terms = Vec::new();
        for entry in entries(text).entries {
            let Entry {
                term,
                said,
                sounds: misheard,
            } = entry;
            let listed = std::iter::once(&term).chain(&said);
            for heard in listed.filter_map(|way| heard(way)) {
                // The first listing of a heard form wins.
                if !rules.iter().any(|r| r.heard == heard) {
                    let term = term.clone();
                    rules.push(Rule { heard, term });
                }
            }
            for heard in misheard.iter().filter_map(|way| heard(way)) {
                if !sounds.iter().any(|r| r.heard == heard) {
                    let term = term.clone();
                    sounds.push(Rule { heard, term });
                }
            }
            terms.push(term);
        }
        // Listed as a replacement too, it is one.
        sounds.retain(|s| !rules.iter().any(|r| r.heard == s.heard));
        // Longest first, so "clawed code" is tried before "clawed".
        rules.sort_by_key(|r| std::cmp::Reverse(r.heard.len()));
        Vocabulary {
            rules,
            sounds,
            terms,
            project: 0,
        }
    }

    /// `project`'s lines, then `user`'s, as one vocabulary: where both
    /// list a term or a way of hearing a word, the project's stands, and
    /// its terms come first where only so many count.
    pub fn over(project: &str, user: &str) -> Vocabulary {
        Vocabulary::layered(project, "", user)
    }

    /// As `over`, with `learned`'s lines, terms learned from the project's
    /// docs, between the two. A term `project` or `user` lists too is
    /// theirs, with the ways it is heard there: a learned one is bare.
    pub fn layered(project: &str, learned: &str, user: &str) -> Vocabulary {
        let listed: HashSet<String> = entries(&format!("{project}\n{user}"))
            .entries
            .into_iter()
            .map(|entry| entry.term.to_lowercase())
            .collect();
        let learned: String = entries(learned)
            .entries
            .into_iter()
            .filter(|entry| !listed.contains(&entry.term.to_lowercase()))
            .map(|entry| entry.term + "\n")
            .collect();
        let mut vocabulary = Vocabulary::parse(&format!("{project}\n{learned}{user}"));
        vocabulary.project = entries(project).entries.len();
        vocabulary
    }

    /// With `said`, terms an agent said lately, right after a project's
    /// entry's and before every other term, so the most the recogniser
    /// rescores never leaves them out; less any listed in any case, and
    /// within `MAX_TERMS`, the last listed going first. They are terms
    /// alone, which the recogniser takes only where the audio says so
    /// (`engine::bias`): no word is replaced by one outright.
    pub fn and_said(mut self, said: &[String]) -> Vocabulary {
        let mut listed: HashSet<String> = self.terms.iter().map(|t| t.to_lowercase()).collect();
        let said: Vec<String> = said
            .iter()
            .filter(|term| listed.insert(term.to_lowercase()))
            .cloned()
            .collect();
        self.terms.splice(self.project..self.project, said);
        self.terms.truncate(MAX_TERMS);
        self
    }

    /// With `terms`, the built-in ones (`builtin::TERMS`), each a line of
    /// the format, after every other, so they never take a place of the
    /// user's in the most the recogniser rescores; less any listed in any
    /// case, and within `MAX_TERMS`. As with `and_said`, one alone
    /// replaces no word outright. The ways one is heard go to the term as
    /// listed, if it is, and never over a word listed as a term or as a
    /// way of hearing one.
    pub fn and_built_in(mut self, terms: &[&str]) -> Vocabulary {
        let mut listed: HashMap<String, String> = self
            .terms
            .iter()
            .map(|term| (term.to_lowercase(), term.clone()))
            .collect();
        for entry in entries(&terms.join("\n")).entries {
            let key = entry.term.to_lowercase();
            if !listed.contains_key(&key) {
                if self.terms.len() >= MAX_TERMS {
                    continue;
                }
                self.terms.push(entry.term.clone());
                listed.insert(key.clone(), entry.term);
            }
            let term = &listed[&key];
            for heard in entry.said.iter().filter_map(|way| heard(way)) {
                let word = heard.join(" ");
                if (word == key || !listed.contains_key(&word))
                    && !self.rules.iter().any(|r| r.heard == heard)
                {
                    let term = term.clone();
                    self.rules.push(Rule { heard, term });
                }
            }
            for heard in entry.sounds.iter().filter_map(|way| heard(way)) {
                if !self.sounds.iter().any(|r| r.heard == heard) {
                    let term = term.clone();
                    self.sounds.push(Rule { heard, term });
                }
            }
        }
        self.sounds
            .retain(|s| !self.rules.iter().any(|r| r.heard == s.heard));
        self.rules.sort_by_key(|r| std::cmp::Reverse(r.heard.len()));
        self
    }

    /// Read `path`; a missing file is an empty vocabulary.
    pub fn load(path: &Path) -> Vocabulary {
        Vocabulary::load_layered("", "", path)
    }

    /// `path` read, under `project`'s lines (see `over`).
    pub fn load_under(project: &str, path: &Path) -> Vocabulary {
        Vocabulary::load_layered(project, "", path)
    }

    /// `path` read, under `project`'s lines and `learned`'s (see
    /// `layered`).
    pub fn load_layered(project: &str, learned: &str, path: &Path) -> Vocabulary {
        let user = std::fs::read_to_string(path).unwrap_or_default();
        Vocabulary::layered(project, learned, &user)
    }

    /// What is replaced, the rules of the most words first.
    pub fn rules(&self) -> &[Rule] {
        &self.rules
    }

    /// What a term is misheard as and never replaced outright: the ways
    /// marked `~`, less any that is a rule's too.
    pub fn sounds(&self) -> &[Rule] {
        &self.sounds
    }

    /// Every term, in the order listed.
    pub fn terms(&self) -> &[String] {
        &self.terms
    }

    /// The most words any rule spans.
    pub fn longest(&self) -> usize {
        self.rules.first().map_or(1, |r| r.heard.len())
    }
}

/// `way` as its words are heard, or `None` for one never heard as
/// written. A form with punctuation around its letters, as C++ or .NET
/// has, is such: stripped, it would take over the plain word ("plan C"
/// typed "plan C++"). A pronunciation for say, /ˌɛnʤɪnˈɛks/, is another.
fn heard(way: &str) -> Option<Vec<String>> {
    if way
        .split_whitespace()
        .any(|w| normalise(w) != w.to_lowercase())
    {
        return None;
    }
    let heard: Vec<String> = way.split_whitespace().map(normalise).collect();
    (!heard.is_empty() && !heard.iter().any(String::is_empty)).then_some(heard)
}

/// A word as matched: lowercased, without the punctuation around it.
pub fn normalise(word: &str) -> String {
    word.trim_matches(|c: char| !c.is_alphanumeric())
        .to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terms_and_aliases() {
        let v = Vocabulary::parse("# names\nHerdr: herder, hurder\nGhostty\n\n");
        let mut got: Vec<(String, String)> = v
            .rules()
            .iter()
            .map(|r| (r.heard.join(" "), r.term.clone()))
            .collect();
        got.sort();
        assert_eq!(
            got,
            [
                ("ghostty".into(), "Ghostty".into()),
                ("herder".into(), "Herdr".into()),
                ("herdr".into(), "Herdr".into()),
                ("hurder".into(), "Herdr".into()),
            ]
        );
    }

    #[test]
    fn longest_rules_come_first() {
        let v = Vocabulary::parse("Claude: clawed\nClaude Code: cloud code, clawed code\n");
        assert_eq!(v.longest(), 2);
        assert_eq!(v.rules()[0].heard.len(), 2);
    }

    #[test]
    fn empty_and_missing() {
        assert_eq!(Vocabulary::parse("").longest(), 1);
        assert!(
            Vocabulary::load(Path::new("/nonexistent/vocabulary.txt"))
                .rules()
                .is_empty()
        );
    }

    #[test]
    fn a_heard_form_listed_twice_keeps_the_first() {
        let v = Vocabulary::parse("Herdr: herder\nHerder\n");
        let herder: Vec<_> = v.rules().iter().filter(|r| r.heard == ["herder"]).collect();
        assert_eq!(herder.len(), 1);
        assert_eq!(herder[0].term, "Herdr");
    }

    #[test]
    fn a_term_with_symbols_is_matched_only_by_its_aliases() {
        let v = Vocabulary::parse("C++: see plus plus\n.NET: dot net\n");
        let heard: Vec<String> = v.rules().iter().map(|r| r.heard.join(" ")).collect();
        assert!(heard.contains(&"see plus plus".to_string()), "{heard:?}");
        assert!(heard.contains(&"dot net".to_string()), "{heard:?}");
        assert!(!heard.iter().any(|h| h == "c" || h == "net"), "{heard:?}");
    }

    #[test]
    fn normalise_strips_punctuation_and_case() {
        assert_eq!(normalise("Herder,"), "herder");
        assert_eq!(normalise("\"Anti-Gravity!\""), "anti-gravity");
    }

    /// What each rule or sound is heard as, and its term.
    fn pairs(rules: &[Rule]) -> Vec<(String, &str)> {
        rules
            .iter()
            .map(|r| (r.heard.join(" "), r.term.as_str()))
            .collect()
    }

    #[test]
    fn a_way_marked_with_a_tilde_is_a_sound_and_no_replacement() {
        let v = Vocabulary::parse("Gülsu: goolsu, ~girls, ~Gilisuo\nVoiceInk: ~voice ink\n");
        assert_eq!(
            pairs(v.rules()),
            [
                ("gülsu".to_string(), "Gülsu"),
                ("goolsu".to_string(), "Gülsu"),
                ("voiceink".to_string(), "VoiceInk"),
            ]
        );
        assert_eq!(
            pairs(v.sounds()),
            [
                ("girls".to_string(), "Gülsu"),
                ("gilisuo".to_string(), "Gülsu"),
                ("voice ink".to_string(), "VoiceInk"),
            ]
        );
        assert_eq!(v.longest(), 1, "a sound holds no word back");
    }

    #[test]
    fn a_sound_listed_as_a_replacement_too_is_the_replacement() {
        let v = Vocabulary::parse("Herdr: ~herder, ~C++\nHerder\nGülsu: ~girls, ~girls\n");
        assert_eq!(pairs(v.sounds()), [("girls".to_string(), "Gülsu")]);
    }

    #[test]
    fn the_terms_keep_the_order_they_are_listed_in() {
        let v = Vocabulary::parse("Ghostty\nClaude Code: cloud code\nC++: see plus plus\nKokoro\n");
        assert_eq!(v.terms(), ["Ghostty", "Claude Code", "C++", "Kokoro"]);
        assert_eq!(v.rules()[0].term, "C++", "the rules, longest first");
    }

    #[test]
    fn a_project_s_lines_go_before_the_user_s() {
        let user = "Herdr: herder\nGülsu: goolsu\nKokoro\n";
        let v = Vocabulary::over("Gülsu: ~girls\nHerta: herder\n", user);
        assert_eq!(v.terms(), ["Gülsu", "Herta", "Herdr", "Kokoro"]);
        // The project's listing of a term stands for it, and its way of
        // hearing a word wins over the user's.
        assert!(!pairs(v.rules()).contains(&("goolsu".to_string(), "Gülsu")));
        assert!(pairs(v.rules()).contains(&("herder".to_string(), "Herta")));
        assert_eq!(pairs(v.sounds()), [("girls".to_string(), "Gülsu")]);
        assert_eq!(Vocabulary::over("", user), Vocabulary::parse(user));
    }

    /// Terms learned from a project's docs go after its entry's and
    /// before the user's, and where either lists one too, theirs stands
    /// with the ways it is heard there.
    #[test]
    fn learned_terms_go_between_a_project_s_and_the_user_s() {
        let v = Vocabulary::layered(
            "Herta: herder\n",
            "Zanzibar\nkokoro\nherta\nHerder\n",
            "Herdr: herder\nKokoro: cocoa\n",
        );
        assert_eq!(
            v.terms(),
            ["Herta", "Zanzibar", "Herder", "Herdr", "Kokoro"]
        );
        assert!(pairs(v.rules()).contains(&("cocoa".to_string(), "Kokoro")));
        assert!(pairs(v.rules()).contains(&("herder".to_string(), "Herta")));
        assert!(pairs(v.rules()).contains(&("kokoro".to_string(), "Kokoro")));
        assert_eq!(
            Vocabulary::layered("Herta\n", "", "Kokoro\n"),
            Vocabulary::over("Herta\n", "Kokoro\n")
        );
    }

    /// Terms an agent said go right after a project's entry's, before
    /// those learned and the user's, so the bias's limit never crowds them
    /// out; each once whatever its case, none listed already, within
    /// `MAX_TERMS`, as terms the audio may pick and never a replacement.
    #[test]
    fn terms_an_agent_said_go_after_a_project_s_and_replace_nothing() {
        let listed = Vocabulary::layered("Herta: herder\n", "Zanzibar\n", "Herdr: herder\n");
        let said = ["Hetzner", "HERDR", "zanzibar", "API", "Hetzner"].map(String::from);
        let v = listed.clone().and_said(&said);
        assert_eq!(v.terms(), ["Herta", "Hetzner", "API", "Zanzibar", "Herdr"]);
        assert_eq!(v.rules(), listed.rules());
        assert_eq!(v.sounds(), listed.sounds());
        // With no project, first; past `MAX_TERMS`, the user's last go.
        let full: String = (0..MAX_TERMS - 1).map(|i| format!("Term{i}\n")).collect();
        let v = Vocabulary::parse(&full).and_said(&said[3..]);
        assert_eq!(v.terms().len(), MAX_TERMS);
        assert_eq!(v.terms()[..3], ["API", "Hetzner", "Term0"]);
        assert_eq!(v.terms().last().unwrap(), &format!("Term{}", MAX_TERMS - 3));
    }

    /// The built-in terms go after every other, so no term of the user's
    /// gives up its place in the bias's limit or `MAX_TERMS` to one, each
    /// once whatever its case, and a bare one replaces nothing.
    #[test]
    fn the_built_in_terms_go_last_and_replace_nothing() {
        let listed = Vocabulary::parse("Herdr: herder\nvercel: versal\n");
        let v = listed.clone().and_built_in(&["Vercel", "Netlify"]);
        assert_eq!(v.terms(), ["Herdr", "vercel", "Netlify"]);
        assert_eq!(v.rules(), listed.rules());
        let full: String = (0..MAX_TERMS).map(|i| format!("Term{i}\n")).collect();
        let full = Vocabulary::parse(&full);
        assert_eq!(full.clone().and_built_in(&["Vercel: versal"]), full);
    }

    /// A built-in term's ways of being heard count too, for a term listed
    /// already as well, as it's written there; never one that is listed as
    /// another term or as a way of hearing one.
    #[test]
    fn the_built_in_terms_bring_the_ways_they_are_heard() {
        let listed =
            Vocabulary::parse("Herdr: herder\nollama\nQuen\n").and_said(&["Ghosty".to_string()]);
        let v = listed.clone().and_built_in(&[
            "Ollama: ola ma, herder",
            "Qwen: quen, ~kwen, ~herder, ~quin",
            "Ghostty: ghosty",
            "Kuen: ~quin",
            "AGENTS.md: agents.md, agents md",
        ]);
        assert_eq!(
            v.terms(),
            [
                "Ghosty",
                "Herdr",
                "ollama",
                "Quen",
                "Qwen",
                "Ghostty",
                "Kuen",
                "AGENTS.md"
            ]
        );
        let mut want = pairs(listed.rules());
        want.push(("ola ma".to_string(), "ollama"));
        want.push(("agents.md".to_string(), "AGENTS.md"));
        want.push(("agents md".to_string(), "AGENTS.md"));
        want.sort();
        let mut got = pairs(v.rules());
        got.sort();
        assert_eq!(got, want);
        assert_eq!(v.longest(), 2, "the longest first");
        assert_eq!(
            pairs(v.sounds()),
            [("kwen".to_string(), "Qwen"), ("quin".to_string(), "Qwen")]
        );
    }

    #[test]
    fn a_line_of_terms_is_each_of_them() {
        let v = Vocabulary::parse("Ghostty, Kokoro\nnginx: /ˌɛnʤɪnˈɛks/\n");
        let terms: Vec<&str> = v.rules().iter().map(|r| r.term.as_str()).collect();
        assert_eq!(terms, ["Ghostty", "Kokoro", "nginx"]);
    }
}
