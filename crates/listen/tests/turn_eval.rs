//! How soon a turn of live mode ends, and how often too soon, on people's
//! own speech: the English clips of Pipecat's Smart Turn v3.2 test set, each
//! labelled a finished turn or one stopped mid-thought, heard 80 ms at a
//! time through Parakeet Ultra and Smart Turn, as live mode hears them.
//! `scripts/turn-eval-data.sh` fetches them, into `target/turn-eval/data`
//! or where `TURN_EVAL_DATA` says. Needs the Core ML models too, so
//! ignored: `cargo test --release -p listen --test turn_eval -- --ignored
//! --nocapture --test-threads=1`.
//!
//! `TURN_EVAL_CLIPS` is how many people's clips are heard, 200 unless it
//! says: about a minute. What the clips say is never printed.
#![cfg(target_os = "macos")]

use common::paths;
use listen::audio::speech::{FRAME, level_db};
use listen::config::Language;
use listen::engine::{self, Recognizer, SAMPLE_RATE, ultra};
use listen::live;
use listen::pauses::Pauses;
use listen::smart_turn::SmartTurn;
use listen::tail::Tail;
use listen::turn::{self, Ending, Turn, Verdict};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

/// 80 ms, as the microphone delivers it.
const PIECE: usize = SAMPLE_RATE as usize * 80 / 1000;
/// Recognisers, or Smart Turns, at once.
const THREADS: usize = 8;

struct Clip {
    file: PathBuf,
    /// Labelled a finished turn.
    finished: bool,
    dataset: String,
    /// A person's voice.
    human: bool,
    /// What Pipecat's own code and model made of it.
    reference: f32,
}

fn clips() -> Vec<Clip> {
    let dir = std::env::var_os("TURN_EVAL_DATA").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/turn-eval/data"),
        PathBuf::from,
    );
    let list = std::fs::read_to_string(dir.join("clips.tsv"))
        .expect("the clips: run scripts/turn-eval-data.sh");
    list.lines()
        .skip(1)
        .map(|line| {
            let row: Vec<&str> = line.split('\t').collect();
            Clip {
                file: dir.join(row[0]),
                finished: row[1] == "1",
                dataset: row[2].to_string(),
                human: row[3] == "0",
                reference: row[6].parse().unwrap(),
            }
        })
        .collect()
}

/// `clips` heard by `THREADS` at once, each with what `load` gives it, in
/// order.
fn each<M, T: Send>(
    clips: &[Clip],
    load: impl Fn() -> M + Sync,
    hear: impl Fn(&mut M, &Clip) -> T + Sync,
) -> Vec<T> {
    let next = AtomicUsize::new(0);
    let mut heard: Vec<(usize, T)> = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..THREADS)
            .map(|_| {
                scope.spawn(|| {
                    let mut models = load();
                    let mut heard = Vec::new();
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        let Some(clip) = clips.get(i) else {
                            return heard;
                        };
                        heard.push((i, hear(&mut models, clip)));
                    }
                })
            })
            .collect();
        threads
            .into_iter()
            .flat_map(|t| t.join().unwrap())
            .collect()
    });
    heard.sort_by_key(|&(i, _)| i);
    heard.into_iter().map(|(_, t)| t).collect()
}

fn smart_turn() -> SmartTurn {
    let models = std::env::var_os("SMART_TURN_MODELS").map_or_else(paths::cache_dir, PathBuf::from);
    SmartTurn::load(&models).expect("Smart Turn: run scripts/smart-turn.sh")
}

fn percent(n: usize, of: usize) -> f64 {
    100.0 * n as f64 / of.max(1) as f64
}

/// Noise at `db` dBFS, the same for the same `seed`.
fn room(n: usize, db: f32, seed: &mut u32) -> Vec<f32> {
    let amplitude = 10f32.powf(db / 20.0) * 3f32.sqrt();
    (0..n)
        .map(|_| {
            *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            amplitude * ((*seed >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0)
        })
        .collect()
}

/// The level of `audio`'s own room: its quietest twentieth, and no less
/// than a quiet microphone's.
fn floor(audio: &[f32]) -> f32 {
    let mut levels: Vec<f32> = audio
        .as_chunks::<FRAME>()
        .0
        .iter()
        .map(|f| level_db(f))
        .collect();
    levels.sort_by(f32::total_cmp);
    levels
        .get(levels.len() / 20)
        .map_or(-70.0, |db| db.max(-70.0))
}

fn samples(span: Duration) -> usize {
    (span.as_secs_f64() * f64::from(SAMPLE_RATE)) as usize
}

/// Core ML on our features is Pipecat's ONNX model on Hugging Face's: the
/// same verdict on next to every clip, and as often right.
#[test]
#[ignore = "needs the clips and Smart Turn"]
fn the_voice_is_judged_as_pipecat_judges_it() {
    let clips = clips();
    let scores = each(&clips, smart_turn, |model, clip| {
        model
            .finished(&engine::read_wav(&clip.file).unwrap())
            .unwrap()
    });
    let mut sets: Vec<&str> = clips.iter().map(|c| c.dataset.as_str()).collect();
    sets.sort_unstable();
    sets.dedup();
    let right = |of: &dyn Fn(&Clip) -> bool| {
        let (mut n, mut ours, mut theirs, mut low, mut finished) = (0, 0, 0, 0, 0);
        for (clip, &score) in clips.iter().zip(&scores).filter(|(clip, _)| of(clip)) {
            n += 1;
            ours += usize::from((score > turn::SURE) == clip.finished);
            theirs += usize::from((clip.reference > turn::SURE) == clip.finished);
            finished += usize::from(clip.finished);
            low += usize::from(clip.finished && score < turn::SURE);
        }
        println!(
            "{n} clips: ours right on {:.2}%, Pipecat's on {:.2}%; {:.1}% of {finished} finished doubted",
            percent(ours, n),
            percent(theirs, n),
            percent(low, finished),
        );
        (ours, theirs)
    };
    print!("English, ");
    let (ours, theirs) = right(&|_| true);
    print!("people, ");
    right(&|c| c.human);
    for set in sets {
        print!("{set}, ");
        right(&|c| c.dataset == set);
    }
    let apart = clips
        .iter()
        .zip(&scores)
        .map(|(clip, score)| (clip.reference - score).abs())
        .fold(0.0, f32::max);
    println!("at most {apart:.5} apart");
    assert!(
        ours.abs_diff(theirs) * 1000 <= clips.len(),
        "{ours}, {theirs}"
    );
}

/// As many of people's clips as `TURN_EVAL_CLIPS` says, evenly over all.
fn people() -> Vec<Clip> {
    let mut clips = clips();
    clips.retain(|c| c.human);
    let want = std::env::var("TURN_EVAL_CLIPS").map_or(200, |n| n.parse().unwrap());
    let (all, mut i) = (clips.len(), 0);
    clips.retain(|_| {
        i += 1;
        i * want / all != (i - 1) * want / all
    });
    clips
}

/// What might sway the voice's score, each alone on the same clips, cut
/// where a live turn looks, `LOOK` into the pause after the speech.
#[test]
#[ignore = "needs the clips and Smart Turn"]
fn what_sways_the_voice() {
    let clips = people();
    type Change = fn(&[f32], usize, f32, &mut u32) -> Vec<f32>;
    /// `audio` to `ms` after `end`, its room going on past it.
    fn to(audio: &[f32], end: usize, ms: u64, db: f32, seed: &mut u32) -> Vec<f32> {
        let to = end + samples(Duration::from_millis(ms));
        let mut cut = audio[..to.min(audio.len())].to_vec();
        cut.extend(room(to - cut.len(), db, seed));
        cut
    }
    const CHANGES: [(&str, Change); 13] = [
        ("whole, as labelled", |a, _, _, _| a.to_vec()),
        ("100 ms after", |a, e, db, s| to(a, e, 100, db, s)),
        ("200 ms after", |a, e, db, s| to(a, e, 200, db, s)),
        ("300 ms after (LOOK)", |a, e, db, s| to(a, e, 300, db, s)),
        ("500 ms after", |a, e, db, s| to(a, e, 500, db, s)),
        ("1 s after", |a, e, db, s| to(a, e, 1000, db, s)),
        ("2 s after", |a, e, db, s| to(a, e, 2000, db, s)),
        ("LOOK, 300 ms of digital silence", |a, e, _, _| {
            let mut cut = a[..e].to_vec();
            cut.resize(e + samples(turn::LOOK), 0.0);
            cut
        }),
        ("LOOK, 20 dB quieter", |a, e, db, s| {
            to(a, e, 300, db, s).iter().map(|x| x * 0.1).collect()
        }),
        ("LOOK, 1 s of room before it", |a, e, db, s| {
            let mut all = room(samples(live::PREROLL), db, s);
            all.extend(to(a, e, 300, db, s));
            all
        }),
        (
            "LOOK, a room 20 dB under the speech over it",
            |a, e, db, s| {
                let cut = to(a, e, 300, db, s);
                let noise = room(cut.len(), level_db(&cut) - 20.0, s);
                cut.iter().zip(noise).map(|(a, b)| a + b).collect()
            },
        ),
        ("LOOK, its last 4 s alone", |a, e, db, s| {
            let cut = to(a, e, 300, db, s);
            cut[cut.len().saturating_sub(samples(Duration::from_secs(4)))..].to_vec()
        }),
        ("LOOK, its last 2 s alone", |a, e, db, s| {
            let cut = to(a, e, 300, db, s);
            cut[cut.len().saturating_sub(samples(Duration::from_secs(2)))..].to_vec()
        }),
    ];
    let scores = each(&clips, smart_turn, |model, clip| {
        let audio = engine::read_wav(&clip.file).unwrap();
        let mut tail = Tail::default();
        tail.push(&audio);
        let end = tail.quiet().map_or(audio.len(), |(at, _)| (at + 1) * FRAME);
        let (db, mut seed) = (floor(&audio), 1);
        CHANGES.map(|(_, change)| model.finished(&change(&audio, end, db, &mut seed)).unwrap())
    });
    let finished = clips.iter().filter(|c| c.finished).count();
    println!(
        "{} clips, {finished} finished: right, finished doubted, unfinished believed, unfinished certain",
        clips.len()
    );
    for (i, (name, _)) in CHANGES.iter().enumerate() {
        let count = |is: &dyn Fn(bool, f32) -> bool| {
            let each = clips.iter().zip(&scores);
            each.filter(|(c, s)| is(c.finished, s[i])).count()
        };
        println!(
            "{name}: {:.1}%, {:.1}%, {:.1}%, {:.1}%",
            percent(count(&|f, p| f == (p >= turn::SURE)), clips.len()),
            percent(count(&|f, p| f && p < turn::SURE), finished),
            percent(count(&|f, p| !f && p >= turn::SURE), clips.len() - finished),
            percent(
                count(&|f, p| !f && p >= turn::CERTAIN),
                clips.len() - finished
            ),
        );
    }
}

/// A pause of a clip.
struct Look {
    /// The clip's label.
    finished: bool,
    /// What `LOOK` into it was judged, and the last verdict on it, its
    /// voice heard again if it was doubted.
    first: Verdict,
    last: Verdict,
    /// How its voice sounded 1 s and 2 s in, if it lasted.
    later: [Option<f32>; 2],
    /// How long it lasted before speech went on, unless it is the clip's
    /// last.
    lasted: Option<Duration>,
}

struct Ears {
    engine: Pauses,
    voice: SmartTurn,
}

/// Each pause of `clip`, heard as a turn of live mode is, its own room's
/// level of noise before and after it.
fn looks(ears: &mut Ears, clip: &Clip) -> Vec<Look> {
    let said = engine::read_wav(&clip.file).unwrap();
    let (db, mut seed) = (floor(&said), 1);
    let mut audio = room(samples(live::PREROLL), db, &mut seed);
    audio.extend(&said);
    let end = audio.len();
    audio.extend(room(samples(Duration::from_secs(4)), db, &mut seed));

    let step = engine::step(Language::English);
    let Ears { engine, voice } = ears;
    engine.reset();
    engine.preview(true);
    let (mut tail, mut turn, mut worded) = (Tail::default(), Turn::default(), None);
    let mut heard = 0;
    let mut looks: Vec<(usize, Look)> = Vec::new();
    for piece in audio.chunks(PIECE) {
        heard += piece.len();
        tail.push(piece);
        turn.hear(piece);
        let text = engine.push(piece).unwrap();
        turn.push(&text);
        if !text.trim().is_empty() {
            worded = Some(tail.frames());
        }
        let words = worded.map(|at| (at, tail.since(at)));
        let Some(pause) = turn::pause(tail.quiet(), words, step) else {
            continue;
        };
        let peek = || engine.peek().unwrap();
        let judge = |audio: &[f32]| Some(voice.finished(audio).unwrap());
        let Some(verdict) = turn.verdict(pause, step, peek, judge) else {
            continue;
        };
        match looks.last_mut() {
            Some((at, look)) if *at == pause.at => {
                look.last = verdict;
                look.lasted = Some(pause.quiet);
            }
            _ => looks.push((
                pause.at,
                Look {
                    finished: clip.finished,
                    first: Verdict {
                        again: None,
                        wait: turn::wait(verdict.ending, verdict.finished),
                        ..verdict
                    },
                    last: verdict,
                    later: [None; 2],
                    lasted: Some(pause.quiet),
                },
            )),
        }
        if heard >= end && pause.quiet >= turn::AGAIN {
            break;
        }
    }
    if let Some((_, last)) = looks.last_mut() {
        last.lasted = None;
    }
    for (at, look) in &mut looks {
        for (later, secs) in look.later.iter_mut().zip([1, 2]) {
            let quiet = Duration::from_secs(secs);
            if look.lasted.is_none_or(|lasted| lasted >= quiet) {
                let to = (*at + 1) * FRAME + samples(quiet);
                *later = Some(voice.finished(&audio[..to.min(audio.len())]).unwrap());
            }
        }
    }
    looks.into_iter().map(|(_, look)| look).collect()
}

/// The wait were its words finished and its voice doubted `doubted`, and
/// otherwise as one look has it.
fn doubted(look: &Look, doubted: impl Fn(f32) -> Duration) -> Duration {
    match look.first.finished {
        Some(p) if look.first.ending == Ending::Finished && p < turn::SURE => doubted(p),
        _ => live::wait(&look.first, true),
    }
}

/// The wait by the last score of the voice heard by then, hearing it
/// `LOOK`, 1 s and, if `twice`, 2 s in.
fn latest(look: &Look, twice: bool) -> Duration {
    let by = |finished: Option<f32>| {
        let v = look.first;
        let wait = turn::wait(v.ending, finished);
        live::wait(
            &Verdict {
                finished,
                wait,
                ..v
            },
            true,
        )
    };
    let wait = by(look.later[0].or(look.first.finished));
    let second = Duration::from_secs(2);
    if twice && wait > second {
        by(look.later[1].or(look.later[0])).max(second)
    } else {
        wait
    }
}

type Policy = (&'static str, fn(&Look) -> Duration);

const SECOND: Duration = Duration::from_secs(1);
/// One look, and callbox's own; the others were measured against them.
const ONE_LOOK: Policy = ("one look at 0.3 s", |l| live::wait(&l.first, true));
const OURS: Policy = ("a doubt heard again at 1 s, let go from 0.8", |l| {
    live::wait(&l.last, true)
});
const POLICIES: [Policy; 9] = [
    ONE_LOOK,
    ("a doubt waits 4 s", |l| doubted(l, |_| SECOND * 4)),
    ("a doubt waits 3 s", |l| doubted(l, |_| SECOND * 3)),
    ("a doubt waits 3, 4 or 6 s by its score", |l| {
        doubted(l, |p| {
            SECOND
                * if p >= 0.3 {
                    3
                } else if p >= 0.1 {
                    4
                } else {
                    6
                }
        })
    }),
    ("a doubt waits 3 s past 15 words", |l| {
        doubted(l, |_| SECOND * if l.first.words >= 15 { 3 } else { 6 })
    }),
    ("the score at 1 s counts", |l| latest(l, false)),
    ("the score at 1 s, then 2 s counts", |l| latest(l, true)),
    ("a doubt heard again at 1 s, let go from 0.5", |l| {
        let sure = l.last.again.is_some_and(|p| p >= turn::SURE);
        doubted(l, |_| SECOND * if sure { 2 } else { 6 })
    }),
    OURS,
];

/// Each policy's wait on the last pause of the finished clips, and how
/// often it sends what it should not: an unfinished clip, were its last
/// pause so long, as none says how long it was; and a pause in any clip
/// that speech went on after, of a second or more, so of a known length,
/// though a pause between two sentences is among them.
#[test]
#[ignore = "needs the clips and the Core ML models"]
fn a_doubt_heard_again_ends_a_turn_sooner() {
    let clips = people();
    let load = || Ears {
        engine: Pauses::new(Box::new(ultra::load(&paths::cache_dir(), true).unwrap())),
        voice: smart_turn(),
    };
    let heard = each(&clips, load, looks);
    let looks: Vec<&Look> = heard.iter().flatten().collect();
    let all = |of: &dyn Fn(&Look) -> bool| -> Vec<&Look> {
        looks.iter().copied().filter(|l| of(l)).collect()
    };
    let finished = all(&|l| l.lasted.is_none() && l.finished);
    let unfinished = all(&|l| l.lasted.is_none() && !l.finished);
    let resumed = all(&|l| l.lasted.is_some_and(|lasted| lasted >= SECOND));
    let long = all(&|l| l.lasted.is_some_and(|lasted| lasted >= SECOND * 2));
    println!(
        "{} clips: {} finished, {} unfinished; {} pauses of 1 s or more spoken on after, {} of 2 s",
        clips.len(),
        finished.len(),
        unfinished.len(),
        resumed.len(),
        long.len()
    );
    let doubts = |of: &[&Look]| {
        let doubted: Vec<f32> = of.iter().filter_map(|l| l.last.again).collect();
        let sure = doubted.iter().filter(|&&p| p >= turn::CERTAIN).count();
        format!("{}, sure of {sure} when heard again", doubted.len())
    };
    println!(
        "doubted where the words end a thought: finished {}; unfinished {}",
        doubts(&finished),
        doubts(&unfinished)
    );
    println!(
        "policy: finished turns' median wait, p90, over 3 s; unfinished sent in a pause of 1.5, 2.5, 3.5, 4.5, 6.5 s; pauses spoken on after cut, of 1 s or more, of 2 s"
    );
    let slow =
        |wait: fn(&Look) -> Duration| finished.iter().filter(|l| wait(l) > SECOND * 3).count();
    let sent = |wait: fn(&Look) -> Duration, ms: u64| {
        let within = Duration::from_millis(ms);
        unfinished.iter().filter(|l| wait(l) <= within).count()
    };
    for (name, wait) in POLICIES {
        let mut waits: Vec<f32> = finished.iter().map(|l| wait(l).as_secs_f32()).collect();
        waits.sort_by(f32::total_cmp);
        let cut = |of: &[&Look]| of.iter().filter(|l| Some(wait(l)) < l.lasted).count();
        let sent = [1500, 2500, 3500, 4500, 6500]
            .map(|ms| format!("{:.1}%", percent(sent(wait, ms), unfinished.len())));
        println!(
            "{name}: {:.0} s, {:.0} s, {:.1}%; {}; {}, {}",
            waits[waits.len() / 2],
            waits[waits.len() * 9 / 10],
            percent(slow(wait), waits.len()),
            sent.join(" "),
            cut(&resumed),
            cut(&long),
        );
    }
    assert!(
        slow(OURS.1) * 3 <= slow(ONE_LOOK.1) * 2,
        "still waits as often"
    );
    let more = sent(OURS.1, 4500) - sent(ONE_LOOK.1, 4500);
    assert!(more * 12 <= unfinished.len(), "{more} more sent too soon");
}
