//! say's port of spaCy's tagger against spaCy itself: each sentence in
//! `tagger/sentences.txt`, split as misaki splits it, must get the tags
//! spaCy gave it in `tagger/spacy.txt`, which
//! `scripts/export-spacy-tagger.py` writes. Unoptimised, the tagger is a
//! hundred times slower, so a debug build checks every hundredth
//! sentence; `cargo test --release --test tagger` checks them all.

use misaki_rs::{G2P, Language};
use say::tts::tagger;

#[test]
fn tags_each_sentence_as_spacy_does() {
    let every = if cfg!(debug_assertions) { 100 } else { 1 };
    let g2p = G2P::new(Language::EnglishUS);
    let sentences = include_str!("tagger/sentences.txt").lines();
    let golden = include_str!("tagger/spacy.txt").lines();
    let (mut words, mut differ) = (0, Vec::new());
    for (sentence, want) in sentences.zip(golden).step_by(every) {
        let split: Vec<String> = g2p.tokenize(sentence).into_iter().map(|t| t.text).collect();
        let split: Vec<&str> = split.iter().map(String::as_str).collect();
        let want: Vec<&str> = want.split(' ').collect();
        assert_eq!(
            split.len(),
            want.len(),
            "split as spaCy was not: {sentence}"
        );
        let got = tagger::shared().tag(&split);
        words += split.len();
        if got != want {
            let wrong: Vec<String> = split
                .iter()
                .zip(want.iter().zip(&got))
                .filter(|(_, (w, g))| w != g)
                .map(|(word, (w, g))| format!("{word} {w}, not {g}"))
                .collect();
            differ.push(format!("{sentence}: {}", wrong.join("; ")));
        }
    }
    assert!(words * every > 50_000, "{words} words");
    assert!(
        differ.is_empty(),
        "{} sentences tagged unlike spaCy:\n{}",
        differ.len(),
        differ.join("\n")
    );
}

/// Right and all, over every word and over first words.
#[derive(Default)]
struct Score {
    words: (usize, usize),
    first: (usize, usize),
}

impl Score {
    fn percent((right, all): (usize, usize)) -> String {
        format!("{right}/{all} ({:.0}%)", 100.0 * right as f64 / all as f64)
    }
}

/// Each tagger against `tagger/agent.txt`: short sentences such as agents
/// speak, tagged by hand, `word/TAG` with `|` between the tags a word may
/// fairly take.
#[test]
fn spacy_tags_agents_sentences_better_than_misakis_own_tagger() {
    let perceptron = G2P::new(Language::EnglishUS);
    let spacy = G2P::with_tagger(Language::EnglishUS, Box::new(tagger::shared()));
    let (mut old, mut new) = (Score::default(), Score::default());
    let mut misses = Vec::new();
    for line in include_str!("tagger/agent.txt").lines() {
        let gold: Vec<(&str, Vec<&str>)> = line
            .split(' ')
            .map(|token| {
                let (word, tags) = token.rsplit_once('/').unwrap();
                (word, tags.split('|').collect())
            })
            .collect();
        let text: Vec<&str> = gold.iter().map(|(word, _)| *word).collect();
        let text = text.join(" ");
        for (g2p, score, name) in [(&perceptron, &mut old, "old"), (&spacy, &mut new, "new")] {
            let (_, tokens) = g2p.g2p(&text).unwrap();
            let words: Vec<&str> = tokens.iter().map(|t| t.text.as_str()).collect();
            let want: Vec<&str> = gold.iter().map(|(word, _)| *word).collect();
            assert_eq!(words, want, "{line}");
            for (i, (token, (word, tags))) in tokens.iter().zip(&gold).enumerate() {
                let right = tags.contains(&token.tag.as_str());
                score.words.0 += usize::from(right);
                score.words.1 += 1;
                if i == 0 {
                    score.first.0 += usize::from(right);
                    score.first.1 += 1;
                }
                if !right {
                    misses.push(format!(
                        "{name} {word} {}, not {}: {text}",
                        token.tag,
                        tags.join("|")
                    ));
                }
            }
        }
    }
    eprintln!("{}", misses.join("\n"));
    eprintln!(
        "\n            misaki's own   spaCy\nevery word  {}  {}\nfirst word  {}  {}",
        Score::percent(old.words),
        Score::percent(new.words),
        Score::percent(old.first),
        Score::percent(new.first),
    );
    assert!(new.words.0 > old.words.0 && new.first.0 > old.first.0);
}

/// The largest the process has been, in bytes.
#[cfg(unix)]
fn peak() -> usize {
    let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
    unsafe { libc::getrusage(libc::RUSAGE_SELF, &raw mut usage) };
    // Bytes on macOS, kilobytes on Linux.
    let scale = if cfg!(target_os = "macos") { 1 } else { 1024 };
    usage.ru_maxrss as usize * scale
}

/// What spaCy's tagger costs: loading it, the memory it takes, and the
/// time it adds to each sentence. A report, not a check: `cargo test
/// --release --test tagger what_the_tagger_costs -- --ignored --nocapture`.
/// Unix only: `peak` asks `getrusage`.
#[cfg(unix)]
#[test]
#[ignore = "a report"]
fn what_the_tagger_costs() {
    use say::tts::g2p::{Phonemizer, Tags};
    use say::tts::normalize::normalize;
    use std::time::Instant;

    let before = peak();
    let started = Instant::now();
    let spacy = tagger::Spacy::embedded();
    let load = started.elapsed();
    let memory = peak() - before;

    let sentences: Vec<String> = include_str!("tagger/sentences.txt")
        .lines()
        .map(normalize)
        .collect();
    let g2p = G2P::new(Language::EnglishUS);
    let split: Vec<Vec<String>> = sentences
        .iter()
        .map(|s| g2p.tokenize(s).into_iter().map(|t| t.text).collect())
        .collect();
    let words: usize = split.iter().map(Vec::len).sum();
    let started = Instant::now();
    for words in &split {
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        std::hint::black_box(spacy.tag(&words));
    }
    let tagging = started.elapsed();

    let mut phonemising = Vec::new();
    for tags in [Tags::Perceptron, Tags::Spacy] {
        let started = Instant::now();
        let phonemizer = Phonemizer::tagged(Language::EnglishUS, tags);
        let built = started.elapsed();
        let started = Instant::now();
        for s in &sentences {
            std::hint::black_box(phonemizer.phonemize(s).unwrap());
        }
        phonemising.push((tags, built, started.elapsed()));
    }
    let n = sentences.len() as f64;
    eprintln!(
        "load {load:.1?}, peak memory +{:.1} MB",
        memory as f64 / 1e6
    );
    eprintln!(
        "{} sentences, {words} words: spaCy tags {:.0} µs a sentence, {:.1} µs a word",
        sentences.len(),
        tagging.as_secs_f64() * 1e6 / n,
        tagging.as_secs_f64() * 1e6 / words as f64,
    );
    for (tags, built, all) in phonemising {
        eprintln!(
            "{tags:?}: phonemiser built in {built:.0?}, {:.0} µs a sentence",
            all.as_secs_f64() * 1e6 / n
        );
    }
}
