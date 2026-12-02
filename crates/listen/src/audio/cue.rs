//! The sounds a dictation starts and stops with: a soft note, struck and
//! struck again faintly, the stop's a tone lower; and live mode's, two
//! such notes, rising as it begins and falling as it ends, or, begun by a
//! double tap, one rising from the start's note the first tap struck.
//! Made here from plain tones, so every system plays the same ones and
//! nothing ships but code.
//! Each system's player wants a file, so they are written into the cache
//! as WAV files, and played without waiting: by the sound server on a
//! Mac, `pw-play` on Linux and `PlaySoundW` on Windows.

use crate::audio::speech::share;
use crate::engine::SAMPLE_RATE;
use std::f64::consts::PI;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Samples a second.
const RATE: u32 = 48_000;
/// A cue at its loudest, of full scale: quiet.
const PEAK: f64 = 0.13;
/// The notes: C6, the B flat below, the G below that, and the F above.
const F6: f64 = 1397.0;
const C6: f64 = 1047.0;
const B_FLAT5: f64 = 932.0;
const G5: f64 = 784.0;
/// A frame with more than this share of its energy at a note's pitch is a
/// cue.
const NOTE: f32 = 0.5;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Cue {
    Start,
    Stop,
    LiveOn,
    LiveOff,
    LiveOnTap,
}

impl Cue {
    /// Every cue, in order.
    pub const ALL: [Cue; 5] = [
        Cue::Start,
        Cue::Stop,
        Cue::LiveOn,
        Cue::LiveOff,
        Cue::LiveOnTap,
    ];

    /// Its notes, each when it is struck and how long it rings in ms, how
    /// loud, and its pitch: a dictation's one, C6 to start and B flat to
    /// stop, struck again faintly at 115 ms like an echo; live mode's G5
    /// and C6, a fourth and 120 ms apart, rising to begin and falling to
    /// end, the second echoed; and after a tap's C6, the F6 a fourth above.
    fn notes(self) -> Vec<(f64, f64, f64, f64)> {
        let echoed = |at: f64, pitch| [(at, 200.0, 1.0, pitch), (at + 115.0, 180.0, 0.18, pitch)];
        let two = |first, second| {
            let mut notes = vec![(0.0, 200.0, 1.0, first)];
            notes.extend(echoed(120.0, second));
            notes
        };
        match self {
            Cue::Start => echoed(0.0, C6).to_vec(),
            Cue::Stop => echoed(0.0, B_FLAT5).to_vec(),
            Cue::LiveOn => two(G5, C6),
            Cue::LiveOnTap => echoed(0.0, F6).to_vec(),
            Cue::LiveOff => two(C6, G5),
        }
    }

    /// How long it lasts, in ms.
    fn length(self) -> f64 {
        match self {
            Cue::Start | Cue::Stop | Cue::LiveOnTap => 300.0,
            Cue::LiveOn | Cue::LiveOff => 420.0,
        }
    }

    fn file(self) -> &'static str {
        match self {
            Cue::Start => "start.wav",
            Cue::Stop => "stop.wav",
            Cue::LiveOn => "live-on.wav",
            Cue::LiveOff => "live-off.wav",
            Cue::LiveOnTap => "live-on-tap.wav",
        }
    }

    /// Its samples as a dictation records them, at `SAMPLE_RATE`, peaking
    /// at the level it is played at.
    pub fn heard(self) -> Vec<f32> {
        let cue: Vec<f32> = samples(self).iter().map(|&s| s as f32).collect();
        crate::audio::resample(&cue, RATE, crate::engine::SAMPLE_RATE).expect("48 kHz to 16")
    }
}

/// Whether `frame`, at `SAMPLE_RATE`, is mostly a cue's note: what the
/// microphone hears of one is no speech.
pub fn sounding(frame: &[f32]) -> bool {
    [F6, C6, B_FLAT5, G5]
        .into_iter()
        .any(|pitch| share(frame, pitch, SAMPLE_RATE) > NOTE)
}

/// Writes and loads every cue now, so the first isn't late.
pub fn ready() {
    loaded();
}

/// A cue's sound, without waiting for it. Where it cannot be played,
/// nothing is, and a debug line says why.
pub fn sound(cue: Cue) {
    if let Some(sound) = &loaded()[cue as usize]
        && let Err(e) = system::play(sound)
    {
        tracing::debug!("could not play the {cue:?} sound: {e}");
    }
}

/// Every cue, by `Cue` order, written and loaded once; `None` where one
/// could not be.
fn loaded() -> &'static [Option<system::Sound>; 5] {
    static SOUNDS: OnceLock<[Option<system::Sound>; 5]> = OnceLock::new();
    SOUNDS.get_or_init(|| {
        let cache = common::paths::cache_dir();
        Cue::ALL.map(|cue| {
            written(&cache, cue)
                .map_err(|e| e.to_string())
                .and_then(|path| system::load(&path))
                .inspect_err(|e| tracing::debug!("no {cue:?} sound: {e}"))
                .ok()
        })
    })
}

/// `ms` milliseconds in samples.
fn at(ms: f64) -> usize {
    (f64::from(RATE) * ms / 1000.0) as usize
}

/// A pure tone struck softly, over 5 ms, and left to die away, falling
/// by e every `tau` ms, its last 5 ms faded out so it ends in silence.
fn strike(freq: f64, ms: f64, tau: f64) -> Vec<f64> {
    let rate = f64::from(RATE);
    let edge = at(5.0);
    let mut note: Vec<f64> = (0..at(ms))
        .map(|i| {
            let t = i as f64 / rate;
            let mut level = (-t * 1000.0 / tau).exp();
            if i < edge {
                level *= 0.5 - 0.5 * (PI * i as f64 / edge as f64).cos();
            }
            level * (2.0 * PI * freq * t).sin()
        })
        .collect();
    for (i, s) in note.iter_mut().rev().take(edge).enumerate() {
        *s *= i as f64 / edge as f64;
    }
    note
}

/// The cue's samples, mono at `RATE`: its notes, peaking at `PEAK`.
fn samples(cue: Cue) -> Vec<f64> {
    let mut track = vec![0.0; at(cue.length())];
    for (offset, ms, gain, pitch) in cue.notes() {
        for (s, n) in track[at(offset)..].iter_mut().zip(strike(pitch, ms, 28.0)) {
            *s += gain * n;
        }
    }
    let top = track.iter().fold(0.0, |top: f64, s| top.max(s.abs()));
    track.iter().map(|s| s / top * PEAK).collect()
}

/// The cue as a 16-bit WAV file.
fn wav(cue: Cue) -> Vec<u8> {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut bytes = io::Cursor::new(Vec::new());
    // Into memory, with a fixed spec: nothing here can fail.
    let mut writer = hound::WavWriter::new(&mut bytes, spec).expect("a 16-bit WAV");
    for s in samples(cue) {
        writer
            .write_sample((s * 32767.0) as i16)
            .expect("into memory");
    }
    writer.finalize().expect("into memory");
    bytes.into_inner()
}

/// The cue's file in `cache`, written if missing or not what it should be.
fn written(cache: &Path, cue: Cue) -> io::Result<PathBuf> {
    let dir = cache.join("sounds");
    let path = dir.join(cue.file());
    let wav = wav(cue);
    if !std::fs::read(&path).is_ok_and(|there| there == wav) {
        std::fs::create_dir_all(&dir)?;
        std::fs::write(&path, wav)?;
    }
    Ok(path)
}

/// macOS: the system sound server, which loads a sound ahead and plays it
/// at once, where `afplay` took a moment to start.
#[cfg(target_os = "macos")]
mod system {
    use core_foundation::base::TCFType;
    use core_foundation::url::{CFURL, CFURLRef};
    use std::path::Path;

    #[link(name = "AudioToolbox", kind = "framework")]
    unsafe extern "C" {
        fn AudioServicesCreateSystemSoundID(url: CFURLRef, id: *mut u32) -> i32;
        fn AudioServicesPlaySystemSound(id: u32);
    }

    pub struct Sound(u32);

    pub fn load(path: &Path) -> Result<Sound, String> {
        let url = CFURL::from_path(path, false).ok_or("no URL for it")?;
        let mut id = 0;
        // SAFETY: `url` is a live CFURL and `id` a valid place to write.
        let status =
            unsafe { AudioServicesCreateSystemSoundID(url.as_concrete_TypeRef(), &mut id) };
        match status {
            0 => Ok(Sound(id)),
            _ => Err(format!("the sound server would not load it: {status}")),
        }
    }

    pub fn play(sound: &Sound) -> Result<(), String> {
        // SAFETY: the id came from AudioServicesCreateSystemSoundID.
        unsafe { AudioServicesPlaySystemSound(sound.0) }
        Ok(())
    }
}

/// Linux: PipeWire's `pw-play`, run for each cue.
#[cfg(target_os = "linux")]
mod system {
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};

    pub struct Sound(PathBuf);

    pub fn load(path: &Path) -> Result<Sound, String> {
        Ok(Sound(path.to_path_buf()))
    }

    pub fn play(sound: &Sound) -> Result<(), String> {
        let mut child = Command::new("pw-play")
            .arg(&sound.0)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("could not run pw-play: {e}"))?;
        // Reaped on its own thread, so it leaves no zombie behind.
        std::thread::spawn(move || {
            if let Ok(status) = child.wait()
                && !status.success()
            {
                tracing::debug!("pw-play failed: {status}");
            }
        });
        Ok(())
    }
}

/// Windows: `PlaySoundW`, which plays a file without waiting for it.
#[cfg(windows)]
mod system {
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use windows_sys::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_FILENAME, SND_NODEFAULT};

    /// The file's path, wide and ending in a nul.
    pub struct Sound(Vec<u16>);

    pub fn load(path: &Path) -> Result<Sound, String> {
        Ok(Sound(path.as_os_str().encode_wide().chain([0]).collect()))
    }

    pub fn play(sound: &Sound) -> Result<(), String> {
        // With SND_NODEFAULT, a file that cannot be played plays nothing
        // rather than the default alert.
        let flags = SND_FILENAME | SND_ASYNC | SND_NODEFAULT;
        // SAFETY: a nul-terminated wide path, which outlives the call.
        let played = unsafe { PlaySoundW(sound.0.as_ptr(), std::ptr::null_mut(), flags) };
        match played {
            0 => Err("Windows would not play it".into()),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Language;
    use crate::engine::{self, SAMPLE_RATE};
    use common::Os;
    use common::paths::Paths;
    use std::ffi::OsString;

    fn peak(samples: &[f64]) -> f64 {
        samples.iter().fold(0.0, |top, s| s.abs().max(top))
    }

    /// The pitch heard over the first 100 ms, from its zero crossings.
    fn pitch(samples: &[f64]) -> f64 {
        pitch_at(samples, 0.0)
    }

    /// The pitch heard over 100 ms from `ms`.
    fn pitch_at(samples: &[f64], ms: f64) -> f64 {
        let crossings = samples[at(ms)..at(ms + 100.0)]
            .windows(2)
            .filter(|w| (w[0] < 0.0) != (w[1] < 0.0))
            .count();
        crossings as f64 / 2.0 / 0.1
    }

    /// A dictation's cues last 300 ms, live mode's 420; all peak quietly
    /// and end in silence.
    #[test]
    fn a_cue_is_short_and_peaks_quietly() {
        for (cue, ms) in [
            (Cue::Start, 300.0),
            (Cue::Stop, 300.0),
            (Cue::LiveOn, 420.0),
            (Cue::LiveOff, 420.0),
            (Cue::LiveOnTap, 300.0),
        ] {
            let samples = samples(cue);
            assert_eq!(samples.len(), at(ms), "{cue:?}");
            assert!((peak(&samples) - 0.13).abs() < 1e-9);
            assert_eq!(samples.last(), Some(&0.0));
        }
    }

    /// Live mode's are two notes 120 ms apart, a fourth: rising as it
    /// begins, falling as it ends.
    #[test]
    fn live_mode_rises_on_and_falls_off() {
        let on = samples(Cue::LiveOn);
        let (first, second) = (pitch(&on), pitch_at(&on, 130.0));
        assert!((first - 784.0).abs() < 10.0, "{first}");
        assert!((second - 1047.0).abs() < 10.0, "{second}");
        let off = samples(Cue::LiveOff);
        let (first, second) = (pitch(&off), pitch_at(&off, 130.0));
        assert!((first - 1047.0).abs() < 10.0, "{first}");
        assert!((second - 784.0).abs() < 10.0, "{second}");
        let struck = peak(&on[at(120.0)..at(140.0)]) / peak(&on[at(100.0)..at(120.0)]);
        assert!(struck > 10.0, "the second note is struck: {struck}");
    }

    #[test]
    fn the_echo_comes_at_115_ms_faintly() {
        let samples = samples(Cue::Start);
        let before = peak(&samples[at(100.0)..at(115.0)]);
        let echo = peak(&samples[at(115.0)..at(140.0)]);
        assert!(echo > 4.0 * before, "{echo} after {before}");
        let level = echo / 0.13;
        assert!((0.12..0.3).contains(&level), "{level}");
    }

    #[test]
    fn start_is_higher_than_stop() {
        let (start, stop) = (pitch(&samples(Cue::Start)), pitch(&samples(Cue::Stop)));
        assert!((start - 1047.0).abs() < 10.0, "{start}");
        assert!((stop - 932.0).abs() < 10.0, "{stop}");
    }

    /// Live mode turned on by a double tap, whose first tap struck the
    /// start's note, rises from it a fourth, as its own two notes do.
    #[test]
    fn after_a_tap_live_mode_rises_from_its_note() {
        let up = pitch(&samples(Cue::LiveOnTap));
        assert!((up - 1397.0).abs() < 10.0, "{up}");
        assert!((up / pitch(&samples(Cue::Start)) - 4.0 / 3.0).abs() < 0.02);
    }

    #[test]
    fn the_wav_is_16_bit_mono_at_48_khz() {
        let bytes = wav(Cue::Start);
        let mut reader = hound::WavReader::new(io::Cursor::new(bytes)).unwrap();
        let spec = reader.spec();
        assert_eq!(
            (spec.channels, spec.sample_rate, spec.bits_per_sample),
            (1, 48_000, 16)
        );
        let read: Vec<i16> = reader.samples::<i16>().map(Result::unwrap).collect();
        assert_eq!(read.len(), at(300.0));
        assert_eq!(
            read.iter().map(|s| s.abs()).max(),
            Some((0.13 * 32767.0) as i16)
        );
    }

    /// The cache directory callbox would use with `HOME` at `home`.
    fn cache(home: &Path) -> PathBuf {
        let home = OsString::from(home);
        Paths::resolve(Os::HERE, |name| (name == "HOME").then(|| home.clone())).cache
    }

    #[test]
    fn each_cue_is_written_into_the_cache_and_rewritten_when_changed() {
        let home = tempfile::tempdir().unwrap();
        let cache = cache(home.path());
        for (cue, name) in [
            (Cue::Start, "start.wav"),
            (Cue::Stop, "stop.wav"),
            (Cue::LiveOn, "live-on.wav"),
            (Cue::LiveOff, "live-off.wav"),
            (Cue::LiveOnTap, "live-on-tap.wav"),
        ] {
            let path = written(&cache, cue).unwrap();
            assert_eq!(path, cache.join("sounds").join(name));
            assert_eq!(std::fs::read(&path).unwrap(), wav(cue));
            std::fs::write(&path, b"not a sound").unwrap();
            assert_eq!(written(&cache, cue).unwrap(), path);
            assert_eq!(std::fs::read(&path).unwrap(), wav(cue));
        }
    }

    /// Speech ends with its last 10 ms louder than 2% of its loudest.
    fn speech_end(audio: &[f32]) -> usize {
        let frame = (SAMPLE_RATE / 100) as usize;
        let loudness: Vec<f32> = audio
            .chunks(frame)
            .map(|f| (f.iter().map(|s| s * s).sum::<f32>() / f.len() as f32).sqrt())
            .collect();
        let top = loudness.iter().fold(0.0, |top: f32, l| top.max(*l));
        let last = loudness.iter().rposition(|&l| l > 0.02 * top).unwrap();
        (last + 1) * frame
    }

    /// The words of `text`, without case or punctuation.
    fn words(text: &str) -> Vec<String> {
        text.split_whitespace()
            .map(|w| {
                w.chars()
                    .filter(|c| c.is_alphanumeric())
                    .collect::<String>()
            })
            .filter(|w| !w.is_empty())
            .map(|w| w.to_lowercase())
            .collect()
    }

    /// The stop sound plays as the key comes up, and the microphone hears
    /// it in the tail a dictation records past the key, over the end of
    /// the last word. Neither model hears a word more or less for it, at
    /// its own level or 3 times that, played with the key or 100 ms after,
    /// once the speakers are back up. Needs both models: `cargo test
    /// --release -p listen --lib audio::cue -- --ignored`.
    #[test]
    #[ignore = "needs both models"]
    fn the_stop_sound_heard_in_the_tail_adds_no_words() {
        let ms = |ms: u64| (SAMPLE_RATE as u64 * ms / 1000) as usize;
        let tail = ms(crate::tail::BASE.as_millis() as u64);
        let stop = Cue::Stop.heard();
        let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        for language in [Language::English, Language::Any] {
            let mut engine = engine::load(language, &common::paths::cache_dir(), false).unwrap();
            let mut hear =
                |audio: &[f32]| words(&engine::transcribe(engine.as_mut(), audio, ms(80)).unwrap());
            for name in ["short", "refactor", "pause", "question", "review", "long"] {
                let audio = engine::read_wav(&fixtures.join(format!("{name}.wav"))).unwrap();
                // The key comes up as speech ends, or up to 200 ms before.
                for early in [0, 100, 200] {
                    let key = speech_end(&audio) - ms(early);
                    let mut recorded = audio[..(key + tail).min(audio.len())].to_vec();
                    recorded.resize(key + tail, 0.0);
                    let clean = hear(&recorded);
                    for (after, gain) in [(0, 1.0), (0, 3.0), (100, 1.0), (100, 3.0)] {
                        let mut heard = recorded.clone();
                        for (s, c) in heard[key + ms(after)..].iter_mut().zip(&stop) {
                            *s += gain * c;
                        }
                        assert_eq!(
                            hear(&heard),
                            clean,
                            "{language:?}, {name}: the key {early} ms early, the sound {after} ms after it at {gain}x"
                        );
                    }
                }
            }
        }
    }

    /// On a Mac the sound server loads each, as it would before playing.
    #[test]
    fn the_written_cues_load() {
        let home = tempfile::tempdir().unwrap();
        for cue in Cue::ALL {
            let path = written(&cache(home.path()), cue).unwrap();
            assert!(system::load(&path).is_ok(), "{cue:?}");
        }
    }
}
