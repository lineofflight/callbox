//! How loud what callbox hears or plays is now, for a client to show: the
//! microphone while a dictation records or live mode keeps it open,
//! speech while it plays, and speech alone while it plays under an open
//! microphone. Each audio callback notes its buffer's mean square, one
//! atomic store, and only while a client listens; the client reads it as
//! 0 to 1, in decibels over a floor, and sleeps while there is nothing
//! new. Only the level leaves: never the samples.

use std::sync::Arc;
use std::sync::OnceLock;
use std::sync::atomic::{
    AtomicBool, AtomicU64, AtomicUsize,
    Ordering::{Relaxed, SeqCst},
};
use std::time::Instant;
use tokio::sync::Notify;

/// Quieter than this reads as nothing: a quiet room through a microphone,
/// the gaps between words.
pub const FLOOR_DB: f32 = -60.0;
/// As loud as it reads: the peaks of speech, a microphone's and say's
/// alike, read 10 ms at a time.
pub const TOP_DB: f32 = -15.0;
/// How long after speech last played the microphone is passed over, in
/// milliseconds: longer than any output device's buffer.
const PLAYED: u64 = 200;

/// What was heard last, shared by the audio callbacks that note it and
/// the clients that read it. Cheap to clone; every clone shares it.
/// Nothing is noted by default, as in tests and a part run alone.
#[derive(Clone, Default)]
pub struct Level(Arc<Shared>);

#[derive(Default)]
struct Shared {
    /// The buffers noted, counted in the high half, and the last one's
    /// mean square, as the bits of an f32, in the low.
    last: AtomicU64,
    /// The clients listening.
    listeners: AtomicUsize,
    /// Until when the microphone is passed over, as speech plays: `now`'s
    /// milliseconds.
    playing: AtomicU64,
    /// Whether a client sleeps in `stirred`, and what wakes it.
    asleep: AtomicBool,
    woken: Notify,
}

impl Level {
    /// Whether a client listens: with none, an audio callback measures
    /// nothing.
    pub fn listened(&self) -> bool {
        self.0.listeners.load(Relaxed) > 0
    }

    /// Notes `mean_square`, a buffer's the microphone just heard, unless
    /// speech plays: live mode keeps the microphone open under what
    /// agents say, whose level is then the one read, not the room's, nor
    /// its own echo's. For the audio callback, which it never holds up:
    /// it takes a lock only to wake a sleeping client, once. Two callbacks
    /// at once may count one buffer for both, which only one reading
    /// misses.
    pub fn heard(&self, mean_square: f32) {
        self.heard_at(mean_square, now());
    }

    /// Notes `mean_square`, a buffer's of speech just played, as `heard`
    /// does the microphone's.
    pub fn played(&self, mean_square: f32) {
        self.played_at(mean_square, now());
    }

    fn heard_at(&self, mean_square: f32, now: u64) {
        if now >= self.0.playing.load(Relaxed) {
            self.note(mean_square);
        }
    }

    fn played_at(&self, mean_square: f32, now: u64) {
        self.0.playing.store(now + PLAYED, Relaxed);
        self.note(mean_square);
    }

    fn note(&self, mean_square: f32) {
        let count = (self.0.last.load(Relaxed) >> 32) + 1;
        let bits = u64::from(mean_square.to_bits());
        self.0.last.store(count << 32 | bits, SeqCst);
        self.wake();
    }

    /// Whether speech plays, or did a moment ago: what was noted last is
    /// then its own, not the microphone's.
    pub fn playing(&self) -> bool {
        now() < self.0.playing.load(Relaxed)
    }

    /// The last buffer noted: how many have been, wrapping, and how loud
    /// it was, 0 to 1.
    pub fn last(&self) -> (u32, f32) {
        let last = self.0.last.load(Relaxed);
        ((last >> 32) as u32, loudness(f32::from_bits(last as u32)))
    }

    /// Sleeps until a buffer past the `seen` first has been noted, by the
    /// microphone or by speech playing.
    pub async fn stirred(&self, seen: u32) {
        loop {
            let woken = self.0.woken.notified();
            let mut woken = std::pin::pin!(woken);
            // Waiting before looking, so nothing noted meanwhile is missed.
            woken.as_mut().enable();
            self.0.asleep.store(true, SeqCst);
            let count = (self.0.last.load(SeqCst) >> 32) as u32;
            if count != seen {
                return;
            }
            woken.await;
        }
    }

    fn wake(&self) {
        if self.0.asleep.load(SeqCst) && self.0.asleep.swap(false, SeqCst) {
            self.0.woken.notify_waiters();
        }
    }

    /// A client listening, until it is dropped.
    pub fn listen(&self) -> Listening {
        self.0.listeners.fetch_add(1, Relaxed);
        Listening(self.clone())
    }
}

/// Milliseconds since the first buffer noted: a clock for the audio
/// callbacks, which nothing sets back.
fn now() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// A client listening to a `Level`; dropped, it no longer is.
pub struct Listening(Level);

impl Drop for Listening {
    fn drop(&mut self) {
        (self.0).0.listeners.fetch_sub(1, Relaxed);
    }
}

/// How loud a buffer whose mean square is `mean_square` reads, 0 to 1:
/// its decibels from `FLOOR_DB` to `TOP_DB`, so speech moves over most
/// of it.
pub fn loudness(mean_square: f32) -> f32 {
    // Not over 0, NaN included, is nothing.
    if mean_square.is_nan() || mean_square <= 0.0 {
        return 0.0;
    }
    let db = 10.0 * mean_square.log10();
    ((db - FLOOR_DB) / (TOP_DB - FLOOR_DB)).clamp(0.0, 1.0)
}

/// The mean square of the loudest channel of `frames`, `channels`
/// samples to a frame, its offset taken out: some microphones carry one
/// louder than the speech on them, and an interface with many inputs
/// has a microphone on one. Allocates nothing.
pub fn loudest(frames: &[f32], channels: usize) -> f32 {
    let channels = channels.max(1);
    let n = frames.len() / channels;
    if n == 0 {
        return 0.0;
    }
    (0..channels)
        .map(|channel| {
            let samples = frames.iter().skip(channel).step_by(channels).take(n);
            let (sum, squares) = samples.fold((0.0f32, 0.0f32), |(sum, squares), &s| {
                (sum + s, squares + s * s)
            });
            let mean = sum / n as f32;
            (squares / n as f32 - mean * mean).max(0.0)
        })
        .fold(0.0, f32::max)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::pin::pin;
    use std::task::{Context, Wake, Waker};

    /// The mean square at `db` decibels.
    fn at(db: f32) -> f32 {
        10f32.powf(db / 10.0)
    }

    #[test]
    fn loudness_reads_decibels_from_the_floor_to_the_top() {
        let near = |got: f32, want: f32| assert!((got - want).abs() < 1e-4, "{got} for {want}");
        near(loudness(at(FLOOR_DB)), 0.0);
        near(loudness(at(TOP_DB)), 1.0);
        near(loudness(at((FLOOR_DB + TOP_DB) / 2.0)), 0.5);
        near(loudness(at(-33.0)), 0.6);
        // Quieter than the floor, louder than the top, a full-scale sine.
        near(loudness(at(-80.0)), 0.0);
        near(loudness(at(-5.0)), 1.0);
        near(loudness(0.5), 1.0);
        for nothing in [0.0, -1.0, f32::NAN] {
            assert_eq!(loudness(nothing), 0.0, "{nothing}");
        }
        assert_eq!(loudness(f32::INFINITY), 1.0);
    }

    #[test]
    fn the_loudest_channel_is_read_without_its_offset() {
        // A tone of amplitude 0.1, its mean square 0.005, on the second
        // of three channels; the first is silent and the third a steady
        // offset alone.
        let frames: Vec<f32> = (0..480)
            .flat_map(|i| {
                let tone = 0.1 * (i as f32 * 0.3).sin();
                [0.0, tone, 0.2]
            })
            .collect();
        let heard = loudest(&frames, 3);
        assert!((heard - 0.005).abs() < 2e-4, "{heard}");
        // The same tone over an offset reads the same.
        let offset: Vec<f32> = frames.chunks(3).map(|f| f[1] + 0.3).collect();
        let heard = loudest(&offset, 1);
        assert!((heard - 0.005).abs() < 2e-4, "{heard}");
        assert_eq!(loudest(&[], 2), 0.0);
        assert_eq!(loudest(&[0.0; 64], 0), 0.0);
    }

    #[test]
    fn a_level_is_noted_only_for_its_clients_and_read_as_it_was_noted() {
        let level = Level::default();
        assert_eq!(level.last(), (0, 0.0));
        assert!(!level.listened());
        let (one, two) = (level.listen(), level.clone().listen());
        assert!(level.listened());
        drop(one);
        assert!(level.listened());
        drop(two);
        assert!(!level.listened(), "let go");

        level.heard(at(TOP_DB));
        assert_eq!(level.last().0, 1);
        assert!((level.last().1 - 1.0).abs() < 1e-4);
        level.heard(0.0);
        assert_eq!(level.last(), (2, 0.0));
    }

    /// Live mode keeps the microphone open under what agents say: while
    /// speech plays, and for a moment after, its level is the one read,
    /// not the room's, nor its own echo's.
    #[test]
    fn the_microphone_is_passed_over_while_speech_plays() {
        let level = Level::default();
        level.heard_at(at(-33.0), 0);
        assert_eq!(level.last().0, 1, "nothing has played");
        level.played_at(at(-24.0), 1000);
        level.heard_at(at(-51.0), 1010);
        level.heard_at(at(-51.0), 999 + PLAYED);
        let (count, loudness) = level.last();
        assert_eq!(count, 2, "the microphone was noted over speech");
        assert!((loudness - 0.8).abs() < 1e-4, "{loudness}");
        level.heard_at(at(-51.0), 1000 + PLAYED);
        let (count, loudness) = level.last();
        assert_eq!(count, 3, "speech is over");
        assert!((loudness - 0.2).abs() < 1e-4, "{loudness}");
    }

    /// Counts the wakes a sleeper is given.
    #[derive(Default)]
    struct Woken(AtomicUsize);

    impl Wake for Woken {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, Relaxed);
        }
    }

    /// A client with nothing to send sleeps until a buffer is noted: no
    /// clock wakes it.
    #[test]
    fn a_sleeper_is_woken_by_a_buffer() {
        let level = Level::default();
        let woken = Arc::new(Woken::default());
        let waker = Waker::from(woken.clone());
        let cx = &mut Context::from_waker(&waker);
        for n in 1..=2 {
            let (seen, _) = level.last();
            let mut one = pin!(level.stirred(seen));
            let mut two = pin!(level.stirred(seen));
            assert!(one.as_mut().poll(cx).is_pending());
            assert!(two.as_mut().poll(cx).is_pending());
            level.heard(0.0);
            assert_eq!(woken.0.load(Relaxed), 2 * n, "both woken");
            assert!(one.as_mut().poll(cx).is_ready());
            assert!(two.as_mut().poll(cx).is_ready());
        }
        // What came before it slept is not slept through.
        level.heard(0.0);
        assert!(pin!(level.stirred(0)).poll(cx).is_ready());
    }
}
