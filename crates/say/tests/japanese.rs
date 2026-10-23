//! Japanese read with jpreprocess and spoken by Kokoro's `jf_alpha`, heard
//! back by Whisper set to Japanese. The sentences are the spike's; each
//! clip is written to `$TMPDIR/say-japanese/` to listen to. The first run
//! downloads the dictionary.

mod common;

use common::Ear;
use say::audio::resample::resample;
use say::config::Settings;
use say::engine::{NullOutput, Pcm, ToneTts, Tts};
use say::language::Language;
use say::speech::Speech;
use say::tts::g2p::{self, Phonemizer};
use say::tts::japanese::Japanese;
use say::tts::kokoro::SAMPLE_RATE;
use say::voices::{Accent, Voice};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

const SENTENCES: [&str; 5] = [
    "テストを実行したところ、3件のエラーが見つかりました。",
    "データベースへの接続を確認してから、もう一度ビルドします。",
    "この関数は引数が空のときに例外を投げます。",
    "設定ファイルを更新して、変更をコミットしました。",
    "サーバーの応答時間は約200ミリ秒です。",
];

/// The spike's harder set: Latin-script words, dates, counters.
const HARD: [&str; 10] = [
    "GitHubのPull Requestを作成しました。",
    "2026年9月24日に3つのバグを修正しました。",
    "APIのレスポンスが500エラーを返しています。",
    "npm installを実行してから、もう一度お試しください。",
    "メモリ使用量が1.5GBを超えました。",
    "今日中にリファクタリングを終わらせます。",
    "型エラーが12か所あるので、順番に直していきます。",
    "このブランチはmainより5コミット進んでいます。",
    "既存のテストは全部通りましたが、新しいテストが1本失敗しています。",
    "行き詰まったら、別の方法を試してみます。",
];

/// The rate measured on `SENTENCES`, the spike's: とき heard as 時, 2 of
/// the third's 20 characters.
const MEASURED: f64 = 2.0 / 20.0 / 5.0;
/// The rate measured on `HARD` on 2026-10-23, the same through Core ML
/// and ONNX Runtime. The spike's English-routed variant had scored 6.56%,
/// and PSST's own speech-only checkout (ece3c88), where that was held,
/// now measures these 9.76% too, so the code did not regress: Whisper
/// changed its mind. Most misses are its spelling choices, 12か所 heard
/// as 12箇所, npm install as NPMインストール, 型 as the homophone 片, main
/// as メイン, 1本 as 一本; then Pull Request heard as ポールクエスト.
const HARD_MEASURED: f64 = (11.0 / 25.0 + 7.0 / 28.0 + 2.0 / 23.0 + 4.0 / 24.0 + 1.0 / 31.0) / 10.0;

/// The characters of `text` that count, as the spike scored them:
/// punctuation and spaces gone, full-width letters and digits as ASCII,
/// lowercase.
fn chars(text: &str) -> Vec<char> {
    text.chars()
        .map(|c| match c {
            '！'..='～' => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
            c => c,
        })
        .flat_map(char::to_lowercase)
        .filter(|c| c.is_alphanumeric())
        .collect()
}

/// Character error rate: edits to turn `heard` into `said`, per character
/// said.
fn cer(said: &str, heard: &str) -> f64 {
    let (said, heard) = (chars(said), chars(heard));
    let mut row: Vec<usize> = (0..=heard.len()).collect();
    for (i, s) in said.iter().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, h) in heard.iter().enumerate() {
            let substitute = diagonal + usize::from(s != h);
            diagonal = row[j + 1];
            row[j + 1] = substitute.min(row[j] + 1).min(diagonal + 1);
        }
    }
    row[heard.len()] as f64 / said.len() as f64
}

fn write_wav(path: &std::path::Path, samples: &[f32]) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: SAMPLE_RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    for &s in samples {
        writer.write_sample(s).unwrap();
    }
    writer.finalize().unwrap();
}

fn ms(d: Duration, n: usize) -> f64 {
    d.as_secs_f64() * 1000.0 / n as f64
}

/// Waits for `japanese`'s dictionary, downloading it if need be.
fn wait_for_dictionary(japanese: &Japanese) {
    let started = Instant::now();
    while !japanese.ready() {
        assert!(
            started.elapsed() < Duration::from_secs(330),
            "no dictionary"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    eprintln!("dictionary ready in {:?}", started.elapsed());
}

/// The mean character error rate over `sentences` spoken as `name`.
fn round_trip(name: &str, sentences: &[&str]) -> f64 {
    let alpha = say::voices::find("jf_alpha").unwrap();
    let kokoro = common::kokoro();
    eprintln!("speaking through {}", kokoro.engine());
    let ear = Ear::load();
    let japanese = kokoro.japanese();
    let english = Phonemizer::new(g2p::language(alpha.accent()));
    wait_for_dictionary(japanese);
    // Kokoro's own, and its first run on this voice, off the clock.
    kokoro
        .synthesize_in("準備", Language::Japanese, alpha, 1.0)
        .unwrap();

    let dir = std::env::temp_dir().join("say-japanese");
    std::fs::create_dir_all(&dir).unwrap();
    let (mut total, mut phonemising, mut speaking) = (0.0, Duration::ZERO, Duration::ZERO);
    for (i, said) in sentences.iter().enumerate() {
        let started = Instant::now();
        let phonemes = japanese.phonemize(said, &english).unwrap();
        phonemising += started.elapsed();
        let started = Instant::now();
        let pcm = kokoro
            .synthesize_in(said, Language::Japanese, alpha, 1.0)
            .unwrap();
        speaking += started.elapsed();
        let wav = dir.join(format!("{name}_{}.wav", i + 1));
        write_wav(&wav, &pcm.samples);
        let pcm16k = resample(&pcm.samples, pcm.rate, 16_000).unwrap();
        let heard = ear.hear_speech(Language::Japanese, &pcm16k);
        let rate = cer(said, &heard);
        total += rate;
        eprintln!(
            "{name} {}: {:.1}%, {:.1} s spoken\n  said  {said}\n  ps    {phonemes}\n  heard {heard}",
            i + 1,
            rate * 100.0,
            pcm.duration_secs()
        );
    }
    let n = sentences.len();
    let mean = total / n as f64;
    eprintln!(
        "{name}: {:.2}% of characters misheard; per utterance {:.2} ms phonemised, {:.0} ms synthesised in all; clips in {}",
        mean * 100.0,
        ms(phonemising, n),
        ms(speaking, n),
        dir.display()
    );
    mean
}

/// Speaks as Kokoro would, reading Japanese through `japanese`, but as
/// `ToneTts` tones, and keeps what each utterance was read as.
struct Reading {
    japanese: Japanese,
    english: Phonemizer,
    read: Mutex<Vec<(Language, String)>>,
}

impl Tts for Reading {
    fn synthesize(&self, text: &str, voice: &Voice, speed: f64) -> anyhow::Result<Pcm> {
        self.synthesize_in(text, Language::English, voice, speed)
    }

    fn synthesize_in(
        &self,
        text: &str,
        language: Language,
        voice: &Voice,
        speed: f64,
    ) -> anyhow::Result<Pcm> {
        let read = match language {
            Language::Japanese => self.japanese.phonemize(text, &self.english)?,
            _ => text.to_string(),
        };
        self.read.lock().unwrap().push((language, read.clone()));
        ToneTts.synthesize(&read, voice, speed)
    }
}

#[test]
fn a_dictionary_still_downloading_holds_up_no_speech() {
    let (open, gate) = mpsc::channel::<()>();
    let gate = Mutex::new(gate);
    // A download that never ends while the test runs.
    let japanese = Japanese::new(move || {
        let _ = gate.lock().unwrap().recv();
        anyhow::bail!("offline")
    });
    let tts = Arc::new(Reading {
        japanese,
        english: Phonemizer::new(g2p::language(Accent::British)),
        read: Mutex::default(),
    });
    let output = Arc::new(NullOutput::new());
    let speech = Speech::new(
        tts.clone(),
        output.clone(),
        600,
        say::voices::default_voice(),
    );

    let started = Instant::now();
    let settings = Settings::default;
    let text = "テストを実行しました。";
    speech.speak(text, Language::Japanese, settings()).unwrap();
    speech
        .speak("Right then.", Language::English, settings())
        .unwrap();
    while output.plays() < 2 {
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "speech waited for the download"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        *tts.read.lock().unwrap(),
        [
            (Language::Japanese, "tesɨto o ɕimaɕita.".to_string()),
            (Language::English, "Right then.".to_string()),
        ],
        "kana read as written, the kanji left out"
    );
    drop(open);
}

#[test]
fn character_error_rate_counts_edits_per_character_said() {
    assert_eq!(cer("3件のエラー。", "3件のエラー"), 0.0);
    assert_eq!(cer("約２００ミリ秒", "約200ミリ秒"), 0.0, "full width");
    assert_eq!(cer("GitHubの", "githubの"), 0.0, "case");
    assert_eq!(cer("空のとき", "空の時"), 0.5);
    assert_eq!(cer("あいう", "あいうえ"), 1.0 / 3.0);
    assert_eq!(cer("あい", ""), 1.0);
}

#[test]
#[ignore = "needs the Kokoro and Whisper models and the jf_alpha voice; downloads the Japanese dictionary"]
fn japanese_round_trips_no_worse_than_measured() {
    let main = round_trip("ja", &SENTENCES);
    let hard = round_trip("ja_hard", &HARD);
    assert!(
        main <= MEASURED + 1e-9,
        "{:.2}% against {:.2}%",
        main * 100.0,
        MEASURED * 100.0
    );
    assert!(
        hard <= HARD_MEASURED + 1e-9,
        "{:.2}% against {:.2}%",
        hard * 100.0,
        HARD_MEASURED * 100.0
    );
}
