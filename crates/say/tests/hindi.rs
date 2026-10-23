//! Hindi through Charsiu and Kokoro's `hf_alpha`, heard back by Whisper
//! set to Hindi. Whisper writes some English words in Latin letters,
//! counted as misheard.

mod common;

use common::{Held, assert_no_worse, round_trip, wer};
use say::language::Language;
use say::tts::hindi::read_numbers;

const SENTENCES: [&str; 5] = [
    "हो गया, मैंने टेस्ट ठीक कर दिया है और बदलाव मुख्य ब्रांच पर भेज दिया है।",
    "मैंने कोड की जाँच की और टैक्स की गणना करने वाले फ़ंक्शन में एक गलती पाई।",
    "अब टेस्ट पास हो रहे हैं, लेकिन डिप्लॉयमेंट में सामान्य से ज़्यादा समय लग रहा है।",
    "क्या आप चाहते हैं कि मैं पुल रिक्वेस्ट खोलने से पहले डिपेंडेंसी अपडेट कर दूँ?",
    "मैं डेटाबेस से कनेक्ट नहीं कर पाया, इसलिए एक मिनट में फिर से कोशिश करूँगा।",
];

/// Numbers, tech words, and schwas spelling keeps but speech drops:
/// उपयोगकर्ता, अनुमति.
const HARD: [&str; 5] = [
    "पेमेंट मॉड्यूल में 3 टेस्ट फ़ेल हो रहे हैं; मैं उन्हें अभी ठीक करता हूँ।",
    "मैंने कमांड चलाई और डॉकर कंटेनर बिना किसी समस्या के फिर से शुरू हो गया।",
    "जब उपयोगकर्ता के पास अनुमति नहीं होती, तो एपीआई खाली जेसन लौटाता है।",
    "लॉग दिखाते हैं कि कल रात से 42 अनुरोध विफल हुए हैं।",
    "मैंने कॉन्फ़िगरेशन फ़ाइल में बदलाव छोड़ दिए हैं; जब समय मिले तो एक नज़र डाल लीजिए।",
];

/// The rates measured with Hindi's mapping, against espeak's 10.4% and
/// 18.6%. Most words missed are English ones written in Latin letters,
/// Pull request and JSON, or spelt another way, डेटा बेस and उप्योग करता;
/// per sentence, 0, 0, 1 of 16, 3 of 15 and 2 of 15, then 0, 0, 6 of 13,
/// 1 of 12 and 4 of 16. Through Core ML, 3 words more: फ़ंक्शन and गलती of
/// the second sentence's 16, and के of the harder set's second's 15.
const MAIN: Held = Held {
    onnx: (1.0 / 16.0 + 3.0 / 15.0 + 2.0 / 15.0) / 5.0,
    coreml: (2.0 / 16.0 + 1.0 / 16.0 + 3.0 / 15.0 + 2.0 / 15.0) / 5.0,
};
const HARD_NOW: Held = Held {
    onnx: (6.0 / 13.0 + 1.0 / 12.0 + 4.0 / 16.0) / 5.0,
    coreml: (1.0 / 15.0 + 6.0 / 13.0 + 1.0 / 12.0 + 4.0 / 16.0) / 5.0,
};

#[test]
fn nukta_and_chandrabindu_are_spelling_not_speech() {
    let wer = |said, heard| wer(said, heard, read_numbers);
    assert_eq!(wer("ज़्यादा समय", "ज्यादा समय"), 0.0);
    assert_eq!(wer("\u{92B}\u{93C}ाइल", "\u{95E}ाइल"), 0.0);
    assert_eq!(wer("करता हूँ।", "करता हूं"), 0.0);
    assert_eq!(wer("उन्हें अभी", "उन्हे अभी"), 0.5, "a virama joins its letters");
    assert_eq!(wer("42 अनुरोध", "बयालीस अनुरोध"), 0.0);
    assert_eq!(wer("४२ अनुरोध", "42 अनुरोध"), 0.0);
}

#[test]
#[ignore = "needs the Kokoro and Whisper models and the hf_alpha voice"]
fn hindi_round_trips_no_worse_than_measured() {
    let main = round_trip(Language::Hindi, "hi", &SENTENCES, read_numbers);
    let hard = round_trip(Language::Hindi, "hi_hard", &HARD, read_numbers);
    assert_no_worse(main, MAIN);
    assert_no_worse(hard, HARD_NOW);
}
