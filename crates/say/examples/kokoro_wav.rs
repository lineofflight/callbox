//! Diagnostic: synthesise one sentence with bf_emma and write kokoro.wav.
use say::engine::Tts;
use say::tts::kokoro::{Kokoro, SAMPLE_RATE};

fn main() -> anyhow::Result<()> {
    let text = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "Right then. This is Emma, speaking from a single binary.".into());
    let started = std::time::Instant::now();
    let emma = say::voices::default_voice();
    let kokoro = Kokoro::load(&say::models::path("kokoro")?, say::models::voice_path)?;
    kokoro.prepare(emma)?;
    eprintln!("loaded in {:?}", started.elapsed());
    let started = std::time::Instant::now();
    let pcm = kokoro.synthesize(&text, emma, 1.0)?;
    eprintln!(
        "synthesised {:.2} s of audio in {:?}",
        pcm.duration_secs(),
        started.elapsed()
    );
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: SAMPLE_RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create("kokoro.wav", spec)?;
    for s in &pcm.samples {
        writer.write_sample(*s)?;
    }
    writer.finalize()?;
    println!("wrote kokoro.wav");
    Ok(())
}
