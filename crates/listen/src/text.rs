//! What is typed, from what is heard: the vocabulary's replacements, filler
//! words dropped, and words joined by single spaces.
//!
//! Text arrives a few words at a time while you speak. A word is typed once
//! the recogniser has moved past it, and a complete word that may begin a
//! replacement of more words waits to see whether the rest follows
//! ("cloud" waits for "code"). Once the recogniser pauses, what waits is
//! typed; what it says next with no space before it goes on with the last
//! word.

use crate::vocabulary::{Rule, Vocabulary, normalise};

/// No "um": it is a word in Portuguese and German.
const FILLERS: [&str; 5] = ["uh", "uhm", "erm", "hmm", "mm"];

#[derive(Clone)]
pub struct TextFilter {
    rules: Vec<Rule>,
    /// The most complete words held back for a replacement still to come.
    hold: usize,
    /// Heard and not yet typed.
    pending: String,
    /// Whether this dictation has typed anything yet.
    typed: bool,
    /// A dropped filler began a sentence: the next word takes its capital.
    capitalise: bool,
    /// The last character typed, so a mark moved off a dropped filler does
    /// not land after a comma already typed.
    last: Option<char>,
    /// A pause typed the last word, or dropped it, before it was known to
    /// be whole.
    tail: Option<Tail>,
    /// The first word pending goes on with the word a pause typed.
    joins: bool,
}

/// The last word a pause took, should more of it follow.
#[derive(Clone)]
enum Tail {
    /// Typed: the rest is typed on after it, as heard.
    Typed,
    /// Dropped as a filler: heard again with the rest, as "um" and "?".
    Dropped(String),
}

impl TextFilter {
    pub fn new(vocabulary: &Vocabulary) -> TextFilter {
        TextFilter {
            rules: vocabulary.rules().to_vec(),
            hold: vocabulary.longest().saturating_sub(1),
            pending: String::new(),
            typed: false,
            capitalise: false,
            last: None,
            tail: None,
            joins: false,
        }
    }

    /// Add text the recogniser has committed to; return what can be typed now.
    pub fn push(&mut self, heard: &str) -> String {
        // A word a pause took goes on if what follows has no space before
        // it: the rest of it, or its punctuation, as Unified gives a
        // sentence's full stop only once speech goes on.
        if !heard.is_empty()
            && let Some(tail) = self.tail.take()
            && !heard.starts_with(char::is_whitespace)
        {
            match tail {
                Tail::Typed => self.joins = true,
                Tail::Dropped(word) => self.pending.push_str(&word),
            }
        }
        self.pending.push_str(heard);
        self.take(false)
    }

    /// The recogniser has paused: everything held, as `finish` gives it but
    /// with no closing space, and the dictation goes on.
    pub fn flush(&mut self) -> String {
        self.take(true)
    }

    /// What `flush` would give now, without taking it: the words held,
    /// for a client to show before they are typed.
    pub fn held(&self) -> String {
        if self.pending.trim().is_empty() {
            return String::new();
        }
        self.clone().take(true)
    }

    /// The dictation is over: everything left, ending in a space so the next
    /// dictation or your own typing follows on. Then ready for the next.
    pub fn finish(&mut self) -> String {
        let mut out = self.take(true);
        if self.typed {
            out.push(' ');
        }
        self.pending.clear();
        self.typed = false;
        self.capitalise = false;
        self.last = None;
        self.tail = None;
        self.joins = false;
        out
    }

    fn take(&mut self, all: bool) -> String {
        let ends_open = !self.pending.ends_with(char::is_whitespace);
        let words: Vec<String> = self.pending.split_whitespace().map(String::from).collect();
        let complete = if all || !ends_open {
            words.len()
        } else {
            words.len().saturating_sub(1)
        };
        let upto = if all {
            complete
        } else {
            complete - self.waiting(&words[..complete])
        };

        // A word ending in a comma waits for the word after it, which may be
        // a filler whose full stop or question mark should replace it.
        let mut upto = upto;
        while !all && upto > 0 && words[upto - 1].ends_with([',', ';', ':']) {
            upto -= 1;
        }

        let mut out: Vec<String> = Vec::new();
        // A sentence's end moved off a dropped filler onto text already
        // typed: it goes on with no space.
        let mut mark = String::new();
        let mut i = 0;
        // The rest of the word a pause typed, or its punctuation.
        let joined = self.joins && upto > 0;
        if joined {
            out.push(words[0].clone());
            self.joins = false;
            i = 1;
        }
        // Whether the last word heard was dropped as a filler.
        let mut dropped = false;
        while i < upto {
            if let Some((len, term, end)) = self.matching(&words[i..complete]) {
                out.push(format!("{}{}{}", leading(&words[i]), term, end));
                self.capitalise = false;
                i += len;
                continue;
            }
            let word = &words[i];
            if FILLERS.contains(&normalise(word).as_str()) {
                // "ready, um? Yes" keeps its question: the filler's own
                // end of sentence moves onto the word before it.
                if let Some(end) = trailing(word)
                    .chars()
                    .find(|c| matches!(c, '.' | '?' | '!'))
                {
                    if let Some(before) = out.last_mut() {
                        let base = before.trim_end_matches([',', ';', ':']);
                        if !base.ends_with(['.', '?', '!']) {
                            *before = format!("{base}{end}");
                        }
                    } else if self.typed
                        && mark.is_empty()
                        && !self
                            .last
                            .is_some_and(|c| matches!(c, ',' | ';' | ':' | '.' | '?' | '!'))
                    {
                        mark.push(end);
                    }
                    self.capitalise = true;
                } else if word.starts_with(char::is_uppercase) {
                    self.capitalise = true;
                }
                dropped = i + 1 == words.len();
                i += 1;
                continue;
            }
            if self.capitalise {
                out.push(capitalised(word));
                self.capitalise = false;
            } else {
                out.push(word.clone());
            }
            i += 1;
        }

        let rest = &words[i.min(words.len())..];
        self.pending = rest.join(" ");
        if !ends_open && !rest.is_empty() {
            self.pending.push(' ');
        }
        if all
            && ends_open
            && let Some(word) = words.last()
        {
            self.tail = Some(if dropped {
                Tail::Dropped(word.clone())
            } else {
                Tail::Typed
            });
        }

        let mut text = mark;
        if !out.is_empty() {
            if self.typed && !joined {
                text.push(' ');
            }
            text.push_str(&out.join(" "));
        }
        if let Some(c) = text.chars().last() {
            self.last = Some(c);
            self.typed = true;
        }
        text
    }

    /// How many of the last `words` wait for a replacement they may begin:
    /// the most, up to `hold`, that begin a rule of more words.
    fn waiting(&self, words: &[String]) -> usize {
        (1..=self.hold.min(words.len()))
            .rev()
            .find(|&n| {
                let last = &words[words.len() - n..];
                self.rules.iter().any(|rule| {
                    rule.heard.len() > n
                        && rule.heard.iter().zip(last).all(|(h, w)| *h == normalise(w))
                })
            })
            .unwrap_or(0)
    }

    /// The longest rule whose words begin `words`: how many it takes, its
    /// term, and what follows the last of them, punctuation, a possessive
    /// or, after the term's own words, a plural's s. At one length, words
    /// as listed beat either.
    fn matching<'a>(&self, words: &'a [String]) -> Option<(usize, String, &'a str)> {
        let find = |form: Form| {
            self.rules.iter().find_map(|rule| {
                let n = rule.heard.len();
                let (last, before) = words.get(..n)?.split_last()?;
                let (word, end) = match form {
                    Form::Listed => (last.as_str(), trailing(last)),
                    Form::Possessive => owner(last)?,
                    Form::Plural if own(rule) => plural(last)?,
                    Form::Plural => return None,
                };
                (rule
                    .heard
                    .iter()
                    .zip(before.iter().map(String::as_str).chain([word]))
                    .all(|(h, w)| *h == normalise(w)))
                .then(|| (n, rule.term.clone(), end))
            })
        };
        let inflected = find(Form::Possessive).or_else(|| find(Form::Plural));
        match (find(Form::Listed), inflected) {
            (Some(listed), Some(inflected)) if inflected.0 > listed.0 => Some(inflected),
            (listed, inflected) => listed.or(inflected),
        }
    }
}

/// How a rule's last word is found in what is heard.
#[derive(Clone, Copy)]
enum Form {
    /// As listed, punctuation after it.
    Listed,
    /// With a possessive's ending.
    Possessive,
    /// With a plural's s, after the term's own words alone: the plural of
    /// a way it is heard, as "herders" of "herder", is a word of its own.
    Plural,
}

/// Whether `rule` is its term's own words, not a way it is heard.
fn own(rule: &Rule) -> bool {
    rule.heard.iter().eq(&rule
        .term
        .split_whitespace()
        .map(normalise)
        .collect::<Vec<_>>())
}

/// A possessive split into its word and its ending, with the punctuation
/// after it.
fn owner(word: &str) -> Option<(&str, &str)> {
    let core = &word[..word.len() - trailing(word).len()];
    let stem = core.strip_suffix(['s', 'S'])?.strip_suffix(['\'', '’'])?;
    Some((stem, &word[stem.len()..]))
}

/// A plural split into its word and its s, with the punctuation after it.
fn plural(word: &str) -> Option<(&str, &str)> {
    let core = &word[..word.len() - trailing(word).len()];
    let stem = core.strip_suffix(['s', 'S'])?;
    stem.ends_with(char::is_alphanumeric)
        .then(|| (stem, &word[stem.len()..]))
}

fn leading(word: &str) -> &str {
    let end = word.find(char::is_alphanumeric).unwrap_or(word.len());
    &word[..end]
}

fn trailing(word: &str) -> &str {
    let start = word.rfind(char::is_alphanumeric).map_or(word.len(), |i| {
        i + word[i..].chars().next().map_or(1, char::len_utf8)
    });
    &word[start..]
}

fn capitalised(word: &str) -> String {
    let mut chars = word.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn filter(vocabulary: &str) -> TextFilter {
        TextFilter::new(&Vocabulary::parse(vocabulary))
    }

    fn run(f: &mut TextFilter, pieces: &[&str]) -> Vec<String> {
        let mut out: Vec<String> = pieces.iter().map(|p| f.push(p)).collect();
        out.push(f.finish());
        out
    }

    #[test]
    fn a_word_waits_until_the_next_begins() {
        let mut f = filter("");
        assert_eq!(
            run(&mut f, &["Hello wor", "ld and"]),
            ["Hello", " world", " and "]
        );
    }

    #[test]
    fn what_is_held_shows_as_a_pause_would_type_it_and_stays_held() {
        let mut f = filter("Claude Code: cloud code\n");
        assert_eq!(f.held(), "");
        assert_eq!(f.push("Ask uh cloud "), "Ask");
        assert_eq!(f.held(), " cloud", "a pause would type it so");
        assert_eq!(f.push("code to"), " Claude Code");
        assert_eq!(f.held(), " to");
        assert_eq!(f.finish(), " to ", "still held");
    }

    #[test]
    fn a_replacement_can_span_two_pieces() {
        let mut f = filter("Claude Code: cloud code\n");
        assert_eq!(
            run(&mut f, &["open cloud ", "code now "]),
            ["open", " Claude Code now", " "]
        );
    }

    #[test]
    fn punctuation_and_case_survive_a_replacement() {
        let mut f = filter("Herdr: herder\n");
        assert_eq!(
            run(&mut f, &["Ask Herder, then"]).concat(),
            "Ask Herdr, then "
        );
    }

    #[test]
    fn a_possessive_is_replaced_and_keeps_its_ending() {
        let mut f = filter("Vercel: versal\nClaude Code: cloud code\n");
        assert_eq!(
            run(&mut f, &["Versal's build, versal’s, and cloud code's."]).concat(),
            "Vercel's build, Vercel’s, and Claude Code's. "
        );
    }

    /// A term's plural is the term and its s, as a possessive is the term
    /// and its ending.
    #[test]
    fn a_plural_is_replaced_and_keeps_its_ending() {
        let mut f = filter("ISBN\nVoiceInk: voice ink\nClaude Code: cloud code\n");
        assert_eq!(
            run(
                &mut f,
                &["two isbns, ISBNs and voiceinks for claude codes."]
            )
            .concat(),
            "two ISBNs, ISBNs and VoiceInks for Claude Codes. "
        );
    }

    /// Only the term's own: the plural of a way it is heard is a word of
    /// its own, as "herders" is, which the audio may still make the term.
    #[test]
    fn the_plural_of_a_way_a_term_is_heard_stays() {
        let mut f = filter("Herdr: herder\nVoiceInk: voice ink\n");
        assert_eq!(
            run(&mut f, &["herders, herdrs and voice inks"]).concat(),
            "herders, Herdrs and voice inks "
        );
    }

    /// A form listed with the ending is its own, over the word without.
    #[test]
    fn a_listed_possessive_beats_the_word_without_it() {
        let mut f = filter("Lowe: low\nLowe's: lows, low's\n");
        assert_eq!(run(&mut f, &["at low's now"]).concat(), "at Lowe's now ");
    }

    #[test]
    fn the_longest_rule_wins() {
        let mut f = filter("Claude: clawed\nClaude Code: clawed code\n");
        assert_eq!(f.push("the clawed code works "), "the Claude Code works");
        assert_eq!(f.finish(), " ");
    }

    #[test]
    fn a_term_fixes_its_own_case() {
        let mut f = filter("VoiceInk: voice ink\n");
        assert_eq!(
            run(&mut f, &["try voiceink or Voice Ink"]).concat(),
            "try VoiceInk or VoiceInk "
        );
    }

    #[test]
    fn fillers_are_dropped_and_a_capital_moves_on() {
        let mut f = filter("");
        assert_eq!(
            run(&mut f, &["Uh, so we start, uh, now."]).concat(),
            "So we start, now. "
        );
    }

    /// "um" is a word in Portuguese and German, so it is no filler.
    #[test]
    fn um_is_typed() {
        let mut f = filter("");
        assert_eq!(
            run(&mut f, &["Um dia, wir treffen uns um acht. "]).concat(),
            "Um dia, wir treffen uns um acht. "
        );
    }

    #[test]
    fn a_dropped_filler_keeps_the_sentence_end() {
        let mut f = filter("");
        assert_eq!(
            run(&mut f, &["Is it ready, uh? Yes, that's it, hmm."]).concat(),
            "Is it ready? Yes, that's it. "
        );
    }

    #[test]
    fn a_sentence_end_on_a_filler_after_a_break_goes_on_unspaced() {
        let mut f = filter("");
        assert_eq!(
            run(&mut f, &["Is it ready ", "uh? yes "]).concat(),
            "Is it ready? Yes "
        );
    }

    #[test]
    fn nothing_heard_types_nothing() {
        let mut f = filter("");
        assert_eq!(f.finish(), "");
        assert_eq!(f.push("Uh"), "");
        assert_eq!(f.finish(), "");
    }

    #[test]
    fn each_dictation_starts_fresh() {
        let mut f = filter("");
        assert_eq!(run(&mut f, &["one "]).concat(), "one ");
        assert_eq!(run(&mut f, &["two "]).concat(), "two ");
    }

    #[test]
    fn a_pause_types_the_last_word_without_the_closing_space() {
        let mut f = filter("");
        assert_eq!(f.push("Hello world"), "Hello");
        assert_eq!(f.flush(), " world");
        assert_eq!(f.flush(), "");
        assert_eq!(f.push(" and more"), " and");
        assert_eq!(f.finish(), " more ");
    }

    #[test]
    fn a_word_typed_at_a_pause_goes_on_unspaced() {
        let mut f = filter("");
        assert_eq!(f.push("Hello wor"), "Hello");
        assert_eq!(f.flush(), " wor");
        assert_eq!(f.push("ld and"), "ld");
        assert_eq!(f.finish(), " and ");
    }

    #[test]
    fn a_full_stop_heard_after_the_pause_goes_on_the_word_typed() {
        let mut f = filter("");
        assert_eq!(f.push("Is it ready"), "Is it");
        assert_eq!(f.flush(), " ready");
        assert_eq!(f.push(". Yes "), ". Yes");
        assert_eq!(f.finish(), " ");
    }

    #[test]
    fn a_filler_dropped_at_a_pause_still_gives_its_question_mark() {
        let mut f = filter("");
        assert_eq!(f.push("Is it ready uh"), "Is it ready");
        assert_eq!(f.flush(), "");
        assert_eq!(f.push("? yes "), "? Yes");
        assert_eq!(f.finish(), " ");
    }

    #[test]
    fn a_dropped_filler_capitalises_the_word_a_pause_types() {
        let mut f = filter("");
        assert_eq!(f.push("Uh, so"), "");
        assert_eq!(f.flush(), "So");
        assert_eq!(f.finish(), " ");
    }

    #[test]
    fn a_pause_types_a_word_a_replacement_waited_on() {
        let mut f = filter("Claude Code: cloud code\n");
        assert_eq!(f.push("open cloud "), "open");
        assert_eq!(f.flush(), " cloud");
        assert_eq!(f.push(" code "), " code");
    }

    #[test]
    fn only_words_that_may_begin_a_replacement_wait() {
        let mut f = filter("Omarchy: oma chi\n");
        assert_eq!(f.push("so hello world "), "so hello world");
        assert_eq!(f.push("on oma "), " on");
        assert_eq!(f.push("chi now "), " Omarchy now");
        assert_eq!(f.finish(), " ");
    }

    /// A way marked `~` is the recogniser's to hear, on the audio: said
    /// for real, the words stand.
    #[test]
    fn a_sound_is_never_replaced() {
        let mut f = filter("Gülsu: goolsu, ~girls\nVoiceInk: ~voice ink\n");
        assert_eq!(
            run(&mut f, &["the girls and Goolsu ", "use voice ink now "]).concat(),
            "the girls and Gülsu use voice ink now "
        );
        // Nor does one hold a word back for the rest of it.
        let mut f = filter("VoiceInk: ~voice ink\n");
        assert_eq!(f.push("open voice "), "open voice");
    }

    #[test]
    fn a_word_is_not_replaced_inside_another() {
        let mut f = filter("Herdr: herder\n");
        assert_eq!(run(&mut f, &["herders herd"]).concat(), "herders herd ");
    }
}
