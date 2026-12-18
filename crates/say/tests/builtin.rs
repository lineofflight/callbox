//! The built-in vocabulary (`listen::builtin`), measured: Pocket says
//! each name in two sentences and three voices, and Parakeet Ultra hears
//! them as a dictation is heard, with the names and without. Ordinary
//! sentences, words near the names among them, stay as heard without
//! them. They need the Pocket packs and Ultra, and fetch nothing:
//! `cargo test --release -p say --test builtin -- --ignored --nocapture`.
#![cfg(target_os = "macos")]

mod common;

use crate::common::pocket;
use listen::builtin::TERMS;
use listen::engine::ultra::{self, Ultra};
use listen::engine::{self, Recognizer, SAMPLE_RATE as HEARS};
use listen::text::TextFilter;
use listen::vocabulary::Vocabulary;
use say::engine::Tts;
use say::language::Language;
use say::tts::pocket::{Pocket, SAMPLE_RATE};
use std::sync::{Mutex, MutexGuard, OnceLock};

/// Each name, in sentences spelled as Pocket says it right.
#[rustfmt::skip]
const SAID: &[(&str, &str)] = &[
    ("DeepSeek", "Is deep seek cheaper than the one we use now?"),
    ("DeepSeek", "Switch the summaries over to deep seek and compare them."),
    ("Polymarket", "Somebody on polymarket already bet on this."),
    ("Polymarket", "Can you pull the prices from polymarket every hour?"),
    ("DeepMind", "He spent three years at deep mind before this."),
    ("DeepMind", "There's a new post from deep mind about weather."),
    ("tmux", "Open a new tee mux window and tail the log."),
    ("tmux", "Does this work inside tee mux as well?"),
    ("NixOS", "My laptop has been on nix O S since the spring."),
    ("NixOS", "Write me a nix O S module for the daemon."),
    ("SwiftUI", "Can we do that in swift U I without a hack?"),
    ("SwiftUI", "The list is slow because swift U I redraws all of it."),
    ("GrapheneOS", "Does the app run on graphene O S yet?"),
    ("GrapheneOS", "I put graphene O S on my old phone."),
    ("ByteDance", "Who at bite dance wrote that paper?"),
    ("ByteDance", "It's a new video model by bite dance."),
    ("Vercel", "Check the ver-sell logs for that error."),
    ("Vercel", "Is it cheaper to leave ver-sell?"),
    ("FFmpeg", "Does F F mpeg read that format?"),
    ("FFmpeg", "Run F F mpeg on every file in the folder."),
    ("Atlassian", "Log in to at-lassian and find the ticket."),
    ("Atlassian", "Is at-lassian down again?"),
    ("OCaml", "Is there an oh camel version of this library?"),
    ("OCaml", "I learned oh camel at university."),
    ("NotebookLM", "Ask notebook L M to summarise the meeting notes."),
    ("NotebookLM", "I made a podcast with notebook L M for the drive."),
    ("Nemotron", "How does nemo-tron compare on long prompts?"),
    ("Nemotron", "Download nemo-tron and run the tests again."),
    ("RocksDB", "Why is rocks D B using so much memory?"),
    ("RocksDB", "Swap rocks D B for something simpler."),
    ("DynamoDB", "Read it from dynamo D B and cache it."),
    ("DynamoDB", "Is dynamo D B really the right choice here?"),
    ("HubSpot", "Send the new leads to hub spot."),
    ("HubSpot", "Does hub spot have a limit on requests?"),
    ("PlanetScale", "We moved from planet scale to our own server."),
    ("PlanetScale", "Is planet scale still free for small projects?"),
    ("MinIO", "Run min I O next to the database."),
    ("MinIO", "Can min I O replace the bucket we pay for?"),
    ("gRPC", "Do we really need G R P C for this?"),
    ("gRPC", "Add a G R P C endpoint next to the old one."),
    ("CachyOS", "Is cashy O S any faster for games?"),
    ("CachyOS", "I replaced Windows with cashy O S on that one."),
    ("Netlify", "Deploy the site to net-liffy when it's merged."),
    ("Netlify", "The form on net-liffy stopped sending mail."),
    ("Dependabot", "Turn off dependa-bot for that repository."),
    ("Dependabot", "There are nine open pull requests from dependa-bot."),
    ("KiCad", "Can you export the board from key-cad?"),
    ("KiCad", "I'm learning key-cad to make a keyboard."),
    ("Valkey", "Is val-key a drop in replacement?"),
    ("Valkey", "Start val-key before you run the tests."),
    ("ngrok", "Open a tunnel with en-grok and send me the link."),
    ("ngrok", "Is en-grok still running?"),
    ("Protobuf", "Add a field to the proto buff schema."),
    ("Protobuf", "Is proto buff smaller than the text version?"),
    ("Heroku", "Remember when everyone used heroku for this?"),
    ("Heroku", "Is heroku still around?"),
];

/// Ordinary words, most of them those whose letters or sounds are near
/// enough a name to be scored as it.
#[rustfmt::skip]
const ORDINARY: &[&str] = &[
    "The suite now runs in 42 seconds, down from 3 minutes.",
    "Run the whole suite again and tell me how long it took.",
    "The test suite is quite slow on that site.",
    "The slate is clean, so split the list into two lists.",
    "The main menu has too many items, so move mine to the end.",
    "How many minutes does the main job mean to take?",
    "A man and a woman walked to the moon, or so many people say.",
    "Check the cache, then check the keys, and close the case.",
    "In that case, guess which cases cause the crash.",
    "The cache is stale, which is why the checks fail.",
    "Which keys do you use, and which goes first?",
    "The cookies are kept in the cache as long as the session.",
    "Get the code, cut the bad part, and keep the good one.",
    "Is that a good guide to git, or should I get another?",
    "Quit the app, quote the path, and check it out again.",
    "The kid could not get the gate to shut.",
    "Make the block public and check the value again.",
    "Place the black block on top of the other block.",
    "I walked through the village and talked to the police.",
    "The policy blocks every value that is blank.",
    "The deployment is documented, but the payment failed.",
    "The demand for that document determined the date.",
    "What depends on the database, and what does not?",
    "Type in the command and then tap into the second field.",
    "Keep the point in mind for the moment.",
    "Notify me when the build is done.",
    "Not life or death, but I need to notify the team.",
    "The hero of the story lives in a hierarchy of heroes.",
    "It also stalls, and it always illustrates the issue.",
    "It's an illusion, but the outline is at least clear.",
    "Read the notebook, you will not become bored.",
    "The notebook has a note about the notebook's own format.",
    "The meeting is about voting, not about putting it off.",
    "Stop biting your nails and start betting on it.",
    "The modern one is in the northern part of town.",
    "It does not matter, no return value is needed.",
    "The request is registered, but the rest of the requests fail.",
    "The register rocks back when the racks stop.",
    "Is the prototype portable, or part of something bigger?",
    "Most of it is proper, but the buffer is a proto type.",
    "The dynamic table took some time to build.",
    "The vessel carries a parcel, and the verses are verbal.",
    "The kernel parcels out the work, very well in fact.",
    "Very cool, that was very close to the edge.",
    "The shift to the left is soft and swift.",
    "Shifted by one, the shaft should be safe.",
    "The graphics in the gardens were drawn by Germans.",
    "The graph has no axis, and the graphs have no legend.",
    "The wings of the plane shook, and Nixon looked out.",
    "No cause was found when the guys next door looked.",
    "The market for that is small, but my market is bigger.",
    "I'm happiest when both halves have the same shape.",
    "The spots on the hub cap have to be scrubbed.",
    "The dependent job is the defendant in this story.",
    "You can depend on it, but don't depend about the dates.",
    "Plan the scale of the plant before you plant it.",
    "The plane's scale is wrong on the plan.",
    "In general, I agree, and in Greek it means the same.",
    "Keep seeing if the app takes such a long time.",
    "Deep down I seek a quiet place by the sea.",
    "He can tell a camel from a llama, O'Connell said.",
    "He is the most dependable person on the team.",
    "We want this to work at planet scale one day.",
    "The Valkyrie is my favourite part of the opera.",
    "I asked the same thing in Grok and got a worse answer.",
    "The vessel left the harbour before noon.",
    "That rule is universal, so versal is not a word you need.",
    "It's a deep sea creature with no eyes.",
    "She has a deep mind and a quick tongue.",
    "The market for poly bags is small.",
    "We rode a camel along the beach, and oh, camel milk is good.",
    "Nick's house is at the end of the road.",
    "They bite, dance and sing at that party.",
    "The dynamo on my bike stopped working.",
    "That spot is the hub of the whole town.",
    "Net life of the battery is about two years.",
    "The key card opens the side door.",
];

/// Voices none of the names were picked by.
const VOICES: [&str; 3] = ["mary", "george", "alba"];

/// How many of the 168 clips of `SAID` come out right with the names, as
/// last measured; 42 do without. Never loosened.
const RIGHT: usize = 151;

/// 80 ms, as the microphone delivers it.
const PIECE: usize = HEARS as usize * 80 / 1000;

fn loaded() -> &'static Pocket {
    static POCKET: OnceLock<Pocket> = OnceLock::new();
    POCKET.get_or_init(pocket)
}

fn ear() -> MutexGuard<'static, Ultra> {
    static EAR: OnceLock<Mutex<Ultra>> = OnceLock::new();
    EAR.get_or_init(|| Mutex::new(ultra::load(&::common::paths::cache_dir(), true).unwrap()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

/// `text` said by each of `VOICES`, heard without the names and with.
fn heard(ear: &mut Ultra, text: &str) -> Vec<(String, String)> {
    let with = Vocabulary::default().and_built_in(TERMS);
    let mut heard = Vec::new();
    for (seed, voice) in (1..).zip(VOICES) {
        let pocket = loaded();
        pocket.reseed(seed);
        let voice = say::voices::find(voice).unwrap();
        let pcm = pocket
            .synthesize_in(text, Language::English, voice)
            .unwrap()
            .samples;
        let samples = ::common::resample::resample(&pcm, SAMPLE_RATE, HEARS).unwrap();
        let plain = typed(ear, &samples, &Vocabulary::default());
        heard.push((plain, typed(ear, &samples, &with)));
    }
    heard
}

/// `samples` heard as a dictation with `vocabulary`: heard again whole,
/// then through the text filter, as the session types it.
fn typed(ear: &mut Ultra, samples: &[f32], vocabulary: &Vocabulary) -> String {
    ear.bias(vocabulary);
    engine::transcribe(ear, samples, PIECE).unwrap();
    let again = ear.reread().unwrap().expect("heard again");
    let mut filter = TextFilter::new(vocabulary);
    let typed = filter.push(&again) + &filter.finish();
    typed.trim().to_string()
}

/// Whether `text` has `name`, as written, as a word of its own.
fn has(text: &str, name: &str) -> bool {
    text.split(|c: char| !c.is_alphanumeric())
        .any(|word| word == name)
}

#[test]
#[ignore = "needs the Pocket packs and Parakeet Ultra"]
fn the_names_are_typed_as_they_are_written() {
    for name in TERMS {
        assert!(SAID.iter().any(|(n, _)| n == name), "{name} is never said");
    }
    let mut ear = ear();
    let (mut before, mut after, mut clips) = (0, 0, 0);
    for (name, sentence) in SAID {
        for (plain, typed) in heard(&mut ear, sentence) {
            clips += 1;
            before += usize::from(has(&plain, name));
            after += usize::from(has(&typed, name));
            if !has(&typed, name) {
                println!("{name}: {typed}");
            }
        }
    }
    println!("{before} of {clips} right without the names, {after} with");
    assert!(after >= RIGHT, "{after} of {clips} right, {RIGHT} before");
}

#[test]
#[ignore = "needs the Pocket packs and Parakeet Ultra"]
fn ordinary_words_stay_as_heard_without_the_names() {
    let mut ear = ear();
    let mut changed = Vec::new();
    for sentence in ORDINARY {
        for (plain, typed) in heard(&mut ear, sentence) {
            if typed != plain {
                changed.push(format!("{plain:?} as {typed:?}"));
            }
        }
    }
    println!("{} clips", ORDINARY.len() * VOICES.len());
    assert!(changed.is_empty(), "{changed:#?}");
}
