//! Kokoro v1.0's voices, every one speaking English. As in
//! OpenWhisperer's Kokoro engine, English is phonemised as English
//! whatever the voice, and the voice's style gives it its accent:
//! `ff_siwis` speaks English with a French accent. The other languages
//! say speaks are phonemised as themselves, in whatever voice (see
//! `language`). Hashes and sizes come from the Hugging Face tree API for
//! `onnx-community/Kokoro-82M-v1.0-ONNX` `voices/`; `af`, an older blend
//! of a different size, is left out. Voices Kokoro grades D or F are left
//! out too; Mandarin's were all graded that low, so the accent is gone
//! entirely. The Spanish and Brazilian Portuguese voices are ungraded and
//! stay regardless.

/// The accent a voice speaks English with, set by the first letter of its
/// id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Accent {
    American,
    British,
    French,
    Italian,
    Spanish,
    Brazilian,
    Hindi,
    Japanese,
}

impl Accent {
    /// Every accent, in the order `voice config` lists them.
    pub const ALL: [Accent; 8] = [
        Accent::American,
        Accent::British,
        Accent::French,
        Accent::Italian,
        Accent::Spanish,
        Accent::Brazilian,
        Accent::Hindi,
        Accent::Japanese,
    ];

    /// The accent of the voices whose ids start with `letter`.
    pub const fn from_prefix(letter: u8) -> Option<Self> {
        match letter {
            b'a' => Some(Accent::American),
            b'b' => Some(Accent::British),
            b'f' => Some(Accent::French),
            b'i' => Some(Accent::Italian),
            b'e' => Some(Accent::Spanish),
            b'p' => Some(Accent::Brazilian),
            b'h' => Some(Accent::Hindi),
            b'j' => Some(Accent::Japanese),
            _ => None,
        }
    }

    /// As `voice config` heads its voices: the accent alone.
    pub fn name(self) -> &'static str {
        match self {
            Accent::American => "American",
            Accent::British => "British",
            Accent::French => "French",
            Accent::Italian => "Italian",
            Accent::Spanish => "Spanish",
            Accent::Brazilian => "Brazilian",
            Accent::Hindi => "Hindi",
            Accent::Japanese => "Japanese",
        }
    }
}

/// A voice's gender, set by the second letter of its id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gender {
    Female,
    Male,
}

impl Gender {
    /// As `voice config` shows it beside a voice's name.
    pub fn word(self) -> &'static str {
        match self {
            Gender::Female => "female",
            Gender::Male => "male",
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Voice {
    pub id: &'static str,
    pub sha256: &'static str,
    pub bytes: u64,
    accent: Accent,
    gender: Gender,
}

impl Voice {
    pub fn accent(&self) -> Accent {
        self.accent
    }

    pub fn gender(&self) -> Gender {
        self.gender
    }

    /// Its name as the screen shows it: `bf_emma` is Emma. Unique within
    /// its accent only, so the file and `/say` keep to ids.
    pub fn name(&self) -> String {
        let (_, name) = self.id.split_once('_').unwrap_or(("", self.id));
        let mut chars = name.chars();
        chars
            .next()
            .map(|first| first.to_ascii_uppercase().to_string() + chars.as_str())
            .unwrap_or_default()
    }
}

pub const DEFAULT: &str = "bf_emma";

/// A table entry. An id whose first letter names no accent, or whose
/// second is not `f` or `m`, fails the build.
const fn v(id: &'static str, sha256: &'static str, bytes: u64) -> Voice {
    let Some(accent) = Accent::from_prefix(id.as_bytes()[0]) else {
        panic!("a voice id starts with its accent's letter");
    };
    let gender = match id.as_bytes()[1] {
        b'f' => Gender::Female,
        b'm' => Gender::Male,
        _ => panic!("a voice id's second letter is f or m"),
    };
    Voice {
        id,
        sha256,
        bytes,
        accent,
        gender,
    }
}

#[rustfmt::skip]
pub const VOICES: [Voice; 34] = [
    v("af_alloy", "c4a6b876047fd7fb472edf4ebd63cfac7c3b958a7cae7c106e8f038ca6308c45", 522_240),
    v("af_aoede", "4a004c33430762e2461eedb2013fad808ef4ab3121f5300f554476caf58d8361", 522_240),
    v("af_bella", "f69d836209b78eb8c66e75e3cda491e26ea838a3674257e9d4e5703cbaf55c8b", 522_240),
    v("af_heart", "d583ccff3cdca2f7fae535cb998ac07e9fcb90f09737b9a41fa2734ec44a8f0b", 522_240),
    v("af_kore", "9be5221b6a941c04b561959b8ff0b06e809444dcc4ab7e75a7b23606f691819e", 522_240),
    v("af_nicole", "cd2191ab31b914ed7b318416b0e4440fdf392ddad9106a060819aa600a64f59a", 522_240),
    v("af_nova", "18778272caa0d0eebaea251c35fd635f038434f9eee5e691d02a174bd328414f", 522_240),
    v("af_sarah", "4409fbc125afabacc615d94db5398d847006a737b0247d6892b7a9a0007a2f0a", 522_240),
    v("af_sky", "4435255c9744f3f31659e0d714ab7689bf65d9e77ec1cce060f083912614f0b9", 522_240),
    v("am_fenrir", "c27989f741f7ee34d273a39d8a595cc0837d35f5ced9a29b7cc162614616df43", 522_240),
    v("am_michael", "1d1f21dd8da39c30705cd4c75d039d265e9bc4a2a93ed09bc9e1b1225eb95ba1", 522_240),
    v("am_puck", "fcf73c989033e9233e0b98713eca600c8c74dcc1614b37009d5450ff4a2274a0", 522_240),
    v("bf_emma", "669fe0647f9dd04fcab92f1439a40eeb4c8b4ab1f82e4996fe3d918ce4a63b73", 522_240),
    v("bf_isabella", "3754352c4aaa46d17f27654ab7518d65b62ad6163a0f55a5f4330c2da2c4e94f", 522_240),
    v("bm_fable", "f889083196807b4adb15e9204252165f503b8d33d3982e681c52443c49d798f1", 522_240),
    v("bm_george", "c4b235a4c1f2cd3b939fed08b899ce9385638b763f7b73a59616c4fc9bd6c9bc", 522_240),
    v("ef_dora", "f66ec66bd295acb18372e37008533a9a3228483ccd294e7538d5d9294ac9a532", 522_240),
    v("em_alex", "27809e9eafdcbcfff90a3016c697568676531de2a2c39cee29c96c7bd6b83e95", 522_240),
    v("em_santa", "ad43b774e1ca24d05c6161297d8aeb770ac3d29bb95daf516727af5f7d543683", 522_240),
    v("ff_siwis", "a35f5675ad08948e326ae75fd0ea16ba5d0042e4f76b5f3d1df77d0a48c54861", 522_240),
    v("hf_alpha", "040be6a4425411cc01fda5fd06693c76bfa78572632852bc8cda9c99232ffb56", 522_240),
    v("hf_beta", "cd83ae0bb9b2e4e4fb92b4973bd8d1822ca0036d3c498bf4fc89aa8e33917cc7", 522_240),
    v("hm_omega", "b02d9222d9ed00ce26b302173a862c2c93f96cc40b5c422b8d14910b9ff34137", 522_240),
    v("hm_psi", "644daf88ba8aeb7bd08950bbdcd4453bb280864e49dc4df93fabc6be32e03f37", 522_240),
    v("if_sara", "409b69248798fcdc2542330c76953d230710f19b057e59cb82fdc3c4cf71265c", 522_240),
    v("im_nicola", "bc578e510d52a96d6940d46f12e96d7b3df00905dbea075113226d100e6e1ab0", 522_240),
    v("jf_alpha", "56b479360aad9f367aeb8cef908f9201cf48b4555e488c5f4590c9dfcd978bb6", 522_240),
    v("jf_gongitsune", "0f1181f3772d27b7c12aaf4bcd71e31b186c4146e330d074a3dc64ee392af396", 522_240),
    v("jf_nezumi", "13cb71eebb0b48739d444558322aa35a8c9a489b80e1e631f14d2e6aea93026b", 522_240),
    v("jf_tebukuro", "29c6c0561b4288d59639677bebe7533c919743d5ea68d0d2ae992644beea6696", 522_240),
    v("jm_kumo", "09e959d239724c734d65661f06f14cdabcddfd476bfaaad905a937099ae9e64f", 522_240),
    v("pf_dora", "3da7b5b2d91847ebf5646f57631af6ececae3c29a89cd300f06edf9aa6cfe9ee", 522_240),
    v("pm_alex", "0175c753f59c54e7fd5a995bedef0c5ff2fb67e0043dd3dcb2ae74ec2acbeb2a", 522_240),
    v("pm_santa", "8b012db3185778afe2e45a62cbad69db73021774fe68dda634bcc748a982eede", 522_240),
];

pub fn find(id: &str) -> Option<&'static Voice> {
    VOICES.iter().find(|v| v.id == id)
}

pub fn default_voice() -> &'static Voice {
    find(DEFAULT).expect("the default voice is in the table")
}

/// Every voice, grouped by accent in `Accent::ALL` order and, within an
/// accent, alphabetically by `Voice::name()`, ignoring gender.
pub fn in_order() -> impl Iterator<Item = &'static Voice> {
    Accent::ALL.into_iter().flat_map(|accent| {
        let mut voices: Vec<_> = VOICES.iter().filter(|v| v.accent == accent).collect();
        voices.sort_by_key(|v| v.name());
        voices
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_voice_has_an_accent_a_pinned_hash_and_a_loadable_size() {
        for v in &VOICES {
            assert_eq!(
                Accent::from_prefix(v.id.as_bytes()[0]),
                Some(v.accent()),
                "{}",
                v.id
            );
            assert!(
                ["f_", "m_"].contains(&&v.id[1..3]),
                "{} is not a Kokoro voice id",
                v.id
            );
            assert_eq!(v.sha256.len(), 64, "{}", v.id);
            assert!(
                v.sha256
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
                "{} hash is not lowercase hex",
                v.id
            );
            // 510 rows of 256 f32, the only shape `Kokoro::load` accepts.
            assert_eq!(v.bytes, 510 * 256 * 4, "{}", v.id);
        }
    }

    #[test]
    fn every_accent_has_voices_and_its_own_letter() {
        for accent in Accent::ALL {
            assert!(
                VOICES.iter().any(|v| v.accent() == accent),
                "no {accent:?} voice"
            );
        }
        let lettered: Vec<_> = (b'a'..=b'z').filter_map(Accent::from_prefix).collect();
        assert_eq!(lettered.len(), Accent::ALL.len());
        for accent in Accent::ALL {
            assert!(lettered.contains(&accent), "{accent:?} has no letter");
        }
    }

    #[test]
    fn ids_and_hashes_are_unique() {
        let mut ids: Vec<_> = VOICES.iter().map(|v| v.id).collect();
        let mut hashes: Vec<_> = VOICES.iter().map(|v| v.sha256).collect();
        ids.sort_unstable();
        ids.dedup();
        hashes.sort_unstable();
        hashes.dedup();
        assert_eq!(ids.len(), VOICES.len());
        assert_eq!(hashes.len(), VOICES.len());
    }

    #[test]
    fn default_is_bf_emma_with_the_hash_psst_always_pinned() {
        let emma = default_voice();
        assert_eq!(emma.id, "bf_emma");
        assert_eq!(
            emma.sha256,
            "669fe0647f9dd04fcab92f1439a40eeb4c8b4ab1f82e4996fe3d918ce4a63b73"
        );
        assert_eq!(emma.bytes, 522_240);
        assert_eq!(emma.accent(), Accent::British);
    }

    #[test]
    fn accent_follows_the_first_letter() {
        for (id, accent) in [
            ("af_heart", Accent::American),
            ("am_fenrir", Accent::American),
            ("bf_emma", Accent::British),
            ("bm_george", Accent::British),
            ("ff_siwis", Accent::French),
            ("im_nicola", Accent::Italian),
            ("ef_dora", Accent::Spanish),
            ("pf_dora", Accent::Brazilian),
            ("hm_psi", Accent::Hindi),
            ("jf_alpha", Accent::Japanese),
        ] {
            assert_eq!(find(id).unwrap().accent(), accent, "{id}");
        }
        assert_eq!(Accent::from_prefix(b'x'), None);
        assert_eq!(Accent::from_prefix(b'A'), None);
    }

    #[test]
    fn unknown_ids_are_absent() {
        for id in [
            "af",
            "",
            "BF_EMMA",
            "xx_nobody",
            "ff_siwis.bin",
            "kf_nobody",
            "bf_alice",
            "zf_xiaobei",
        ] {
            assert!(find(id).is_none(), "{id:?}");
        }
    }

    #[test]
    fn a_name_is_the_id_after_the_underscore_capitalised() {
        for (id, name) in [
            ("bf_emma", "Emma"),
            ("am_fenrir", "Fenrir"),
            ("jf_gongitsune", "Gongitsune"),
            ("im_nicola", "Nicola"),
        ] {
            assert_eq!(find(id).unwrap().name(), name, "{id}");
        }
    }

    #[test]
    fn names_are_unique_within_each_accent() {
        for accent in Accent::ALL {
            let mut names: Vec<_> = VOICES
                .iter()
                .filter(|v| v.accent() == accent)
                .map(Voice::name)
                .collect();
            let all = names.len();
            names.sort_unstable();
            names.dedup();
            assert_eq!(names.len(), all, "{accent:?}");
        }
    }

    #[test]
    fn accents_are_named_as_the_screen_heads_them() {
        let names: Vec<_> = Accent::ALL.into_iter().map(Accent::name).collect();
        assert_eq!(
            names,
            [
                "American",
                "British",
                "French",
                "Italian",
                "Spanish",
                "Brazilian",
                "Hindi",
                "Japanese",
            ]
        );
    }

    #[test]
    fn in_order_groups_every_voice_by_accent() {
        let ordered: Vec<_> = in_order().collect();
        assert_eq!(ordered.len(), VOICES.len());
        let rank = |v: &Voice| Accent::ALL.iter().position(|a| *a == v.accent()).unwrap();
        assert!(ordered.windows(2).all(|w| rank(w[0]) <= rank(w[1])));
        assert_eq!(
            ordered[0].id, "af_alloy",
            "Alloy sorts first alphabetically"
        );
    }

    #[test]
    fn in_order_sorts_alphabetically_within_each_accent_ignoring_gender() {
        let ordered: Vec<_> = in_order().collect();
        for accent in Accent::ALL {
            let names: Vec<_> = ordered
                .iter()
                .filter(|v| v.accent() == accent)
                .map(|v| v.name())
                .collect();
            let mut sorted = names.clone();
            sorted.sort();
            assert_eq!(names, sorted, "{accent:?}");
        }
        // British mixes genders: Emma(f), Fable(m), George(m), ... alphabetically.
        let british: Vec<_> = ordered
            .iter()
            .filter(|v| v.accent() == Accent::British)
            .map(|v| v.name())
            .collect();
        assert_eq!(british, ["Emma", "Fable", "George", "Isabella"]);
    }

    #[test]
    fn gender_follows_the_second_letter() {
        for v in &VOICES {
            let want = match v.id.as_bytes()[1] {
                b'f' => Gender::Female,
                b'm' => Gender::Male,
                _ => panic!("{} is not a Kokoro voice id", v.id),
            };
            assert_eq!(v.gender(), want, "{}", v.id);
        }
    }

    #[test]
    fn gender_has_a_word_for_display() {
        assert_eq!(Gender::Female.word(), "female");
        assert_eq!(Gender::Male.word(), "male");
    }
}
