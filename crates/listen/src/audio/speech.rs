//! Speech told from quiet by level alone, 20 ms at a time, against the
//! dictation's own noise floor, so it costs next to nothing and needs no
//! model. After Hex's pause segmenter (MIT, <https://github.com/anomalyco/hex>).
//!
//! A frame is speech at least 12 dB over the floor, and never under -55
//! dBFS; quiet within 4 dB of it, or under -70 dBFS. The floor starts at
//! the first frame, falls at once to a quieter one and rises slowly, 3 dB
//! a second, so the gaps between words never drag it up to the speech.
//! A note, as the stop sound is, is told from speech by its pitch.

/// Samples in a frame: 20 ms at 16 kHz.
pub const FRAME: usize = 320;

/// How a frame sits against the floor: speech, quiet, or neither, but
/// never both.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Level {
    pub speech: bool,
    pub quiet: bool,
}

/// How far over the floor speech is.
const SPEECH_DB: f32 = 12.0;
/// Speech is never quieter than this.
const SPEECH_LEAST_DB: f32 = -55.0;
/// How far over the floor a frame may be and still be quiet: speech only
/// a little over a steady noise is no pause.
const QUIET_DB: f32 = 4.0;
/// Quiet whatever the floor: a quiet microphone's floor.
const QUIET_ANYWAY_DB: f32 = -70.0;
/// The floor never goes lower: digital silence.
const LOWEST_DB: f32 = -90.0;
/// How fast the floor rises, a frame: 3 dB a second.
const RISE_DB: f32 = 0.06;

/// The noise floor, learned from the frames as they come.
#[derive(Debug, Default)]
pub struct Floor {
    db: Option<f32>,
}

impl Floor {
    /// The floor in dBFS, once a frame has set it.
    pub fn db(&self) -> Option<f32> {
        self.db
    }

    /// How `frame`, the next `FRAME` samples, sits against the floor, which
    /// it moves.
    pub fn level(&mut self, frame: &[f32]) -> Level {
        let db = level_db(frame);
        let floor = match self.db {
            Some(floor) if db >= floor => floor + RISE_DB,
            _ => db.max(LOWEST_DB),
        };
        self.db = Some(floor);
        Level {
            speech: speech(db, floor),
            quiet: db <= (floor + QUIET_DB).max(QUIET_ANYWAY_DB),
        }
    }
}

/// A frame at `db` dBFS is speech over a floor at `floor`.
pub fn speech(db: f32, floor: f32) -> bool {
    db > (floor + SPEECH_DB).max(SPEECH_LEAST_DB)
}

/// `frame`'s level in dBFS, its offset taken out: some microphones carry
/// one louder than the speech on them.
pub fn level_db(frame: &[f32]) -> f32 {
    let n = frame.len().max(1) as f32;
    let mean = frame.iter().sum::<f32>() / n;
    let energy = frame.iter().map(|s| (s - mean) * (s - mean)).sum::<f32>() / n;
    if energy.is_finite() {
        10.0 * energy.max(1e-18).log10()
    } else {
        0.0
    }
}

/// The share of `frame`'s energy at `hz`, 0 to 1, at `rate`: near 1 for a
/// note at that pitch, near 0 for speech, which spreads over many.
pub fn share(frame: &[f32], hz: f64, rate: u32) -> f32 {
    let step = 2.0 * std::f64::consts::PI * hz / f64::from(rate);
    let (mut re, mut im, mut energy) = (0.0f64, 0.0f64, 0.0f64);
    for (i, &s) in frame.iter().enumerate() {
        let (sin, cos) = (step * i as f64).sin_cos();
        let s = f64::from(s);
        re += s * cos;
        im -= s * sin;
        energy += s * s;
    }
    if energy <= 0.0 {
        return 0.0;
    }
    let at = 2.0 * (re * re + im * im) / (frame.len() as f64 * energy);
    at.min(1.0) as f32
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    const RATE: u32 = 16_000;

    /// Noise at `db` dBFS, `ms` long, the same for the same `seed`.
    pub(crate) fn noise(ms: usize, db: f32, seed: &mut u32) -> Vec<f32> {
        let amplitude = 10f32.powf(db / 20.0) * 3f32.sqrt();
        (0..ms * RATE as usize / 1000)
            .map(|_| {
                *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                amplitude * ((*seed >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0)
            })
            .collect()
    }

    /// A note at `hz`, `ms` long, its RMS at `db` dBFS.
    pub(crate) fn note(hz: f64, ms: usize, db: f32) -> Vec<f32> {
        let amplitude = 10f64.powf(f64::from(db) / 20.0) * 2f64.sqrt();
        (0..ms * RATE as usize / 1000)
            .map(|i| {
                let t = i as f64 / f64::from(RATE);
                (amplitude * (2.0 * std::f64::consts::PI * hz * t).sin()) as f32
            })
            .collect()
    }

    fn levels(audio: &[f32]) -> Vec<Level> {
        let mut floor = Floor::default();
        audio
            .as_chunks::<FRAME>()
            .0
            .iter()
            .map(|f| floor.level(f))
            .collect()
    }

    #[test]
    fn speech_over_the_floor_is_speech_and_the_floor_is_quiet() {
        let mut seed = 1;
        let mut audio = noise(1000, -60.0, &mut seed);
        audio.extend(noise(400, -25.0, &mut seed));
        audio.extend(noise(400, -60.0, &mut seed));
        let levels = levels(&audio);
        assert!(levels[..50].iter().all(|l| l.quiet && !l.speech));
        assert!(levels[50..70].iter().all(|l| l.speech && !l.quiet));
        assert!(levels[70..].iter().all(|l| l.quiet && !l.speech));
    }

    /// A fan at -40 dBFS is a floor like any other: speech over it is
    /// speech, and the fan alone never is.
    #[test]
    fn the_floor_follows_the_room() {
        let mut seed = 2;
        let fan = levels(&noise(20_000, -40.0, &mut seed));
        assert!(fan.iter().all(|l| !l.speech));
        let mut audio = noise(1000, -40.0, &mut seed);
        audio.extend(noise(300, -20.0, &mut seed));
        assert!(levels(&audio)[50..].iter().all(|l| l.speech));
    }

    /// Speech at once, as when a dictation starts mid-word: the floor falls
    /// to the room at the first gap, so the speech after it is still heard.
    #[test]
    fn speech_from_the_first_frame_does_not_set_the_floor() {
        let mut seed = 3;
        let mut audio = noise(500, -25.0, &mut seed);
        audio.extend(noise(200, -60.0, &mut seed));
        audio.extend(noise(300, -25.0, &mut seed));
        let levels = levels(&audio);
        assert!(levels[25..35].iter().all(|l| l.quiet));
        assert!(levels[35..].iter().all(|l| l.speech));
    }

    /// Digital silence is quiet, and speech after it is still speech.
    #[test]
    fn digital_silence_is_quiet() {
        let mut seed = 4;
        let mut audio = vec![0.0; 16_000];
        audio.extend(noise(300, -30.0, &mut seed));
        let levels = levels(&audio);
        assert!(levels[..50].iter().all(|l| l.quiet && !l.speech));
        assert!(levels[50..].iter().all(|l| l.speech));
    }

    /// A quiet microphone's speech under -55 dBFS is not speech, but nor is
    /// it quiet: nothing takes it for a pause.
    #[test]
    fn faint_speech_is_neither() {
        let mut seed = 5;
        let mut audio = noise(1000, -75.0, &mut seed);
        audio.extend(noise(300, -60.0, &mut seed));
        let levels = levels(&audio);
        assert!(levels[50..].iter().all(|l| !l.speech && !l.quiet));
    }

    /// A microphone with a DC offset louder than the speech on it.
    #[test]
    fn an_offset_is_not_level() {
        let mut seed = 6;
        let mut audio: Vec<f32> = noise(1000, -60.0, &mut seed);
        audio.extend(noise(300, -30.0, &mut seed));
        let offset: Vec<f32> = audio.iter().map(|s| s + 0.2).collect();
        assert_eq!(levels(&offset), levels(&audio));
    }

    #[test]
    fn a_held_note_is_all_at_its_pitch_and_noise_hardly_any() {
        let frame = &note(932.0, 20, -30.0)[..FRAME];
        assert!(
            share(frame, 932.0, RATE) > 0.97,
            "{}",
            share(frame, 932.0, RATE)
        );
        assert!(share(frame, 1047.0, RATE) < 0.1);
        let mut seed = 7;
        let noise = noise(20, -30.0, &mut seed);
        assert!(share(&noise[..FRAME], 932.0, RATE) < 0.1);
        assert_eq!(share(&[0.0; FRAME], 932.0, RATE), 0.0);
    }
}
