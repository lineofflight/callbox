#![cfg_attr(not(target_os = "linux"), allow(dead_code))]
//! The keymap callbox's virtual keyboard uploads for a burst: a keycode for
//! each distinct character of the text, named by its code point, so that
//! no keymap changes while the keys are sent. Hyprland tells an input
//! method such as fcitx5 a keyboard's keymap once, as the keyboard
//! changes, and never a change to it: a character mapped as the burst goes
//! on reaches the input method as a keycode it does not know, and the app
//! never sees it. Apart from Linux so that it is tested anywhere.

use std::fmt::Write;

/// The characters of one burst, each at the keycode of its place.
pub struct Keymap {
    chars: Vec<char>,
}

impl Keymap {
    /// The distinct characters of `text` that xkb has a name for, in the
    /// order first met.
    pub fn of(text: &str) -> Keymap {
        let mut chars: Vec<char> = Vec::new();
        for c in text.chars() {
            if keysym(c).is_some() && !chars.contains(&c) {
                chars.push(c);
            }
        }
        Keymap { chars }
    }

    pub fn is_empty(&self) -> bool {
        self.chars.is_empty()
    }

    /// The keycode of `c` as the virtual keyboard sends it, from 1; xkb
    /// counts them from 8 above that.
    pub fn code(&self, c: char) -> Option<u32> {
        self.chars
            .iter()
            .position(|&k| k == c)
            .map(|i| i as u32 + 1)
    }

    /// The keys of `text`, in order; a character with no name is left out.
    pub fn keys<'a>(&'a self, text: &'a str) -> impl Iterator<Item = u32> + 'a {
        text.chars().filter_map(|c| self.code(c))
    }

    /// The keymap as `zwp_virtual_keyboard_v1.keymap` takes it: xkb's text
    /// form, as wtype writes it.
    pub fn xkb(&self) -> String {
        let mut out = String::from("xkb_keymap {\nxkb_keycodes \"(unnamed)\" {\nminimum = 8;\n");
        let _ = writeln!(out, "maximum = {};", self.chars.len() + 9);
        for i in 1..=self.chars.len() {
            let _ = writeln!(out, "<K{i}> = {};", i + 8);
        }
        out.push_str("};\n");
        out.push_str("xkb_types \"(unnamed)\" { include \"complete\" };\n");
        out.push_str("xkb_compatibility \"(unnamed)\" { include \"complete\" };\n");
        out.push_str("xkb_symbols \"(unnamed)\" {\n");
        for (i, &c) in self.chars.iter().enumerate() {
            let name = keysym(c).unwrap_or_default();
            let _ = writeln!(out, "key <K{}> {{[{name}]}};", i + 1);
        }
        out.push_str("};\n};\n");
        out
    }
}

/// What xkb calls `c`: its code point, but for Return and Tab, which have
/// names of their own; `None` for another control character.
fn keysym(c: char) -> Option<String> {
    match c {
        '\n' => Some("Return".into()),
        '\t' => Some("Tab".into()),
        c if c.is_control() => None,
        c => Some(format!("U{:04X}", c as u32)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_distinct_character_has_a_keycode_in_the_order_met() {
        let keymap = Keymap::of("hello");
        assert_eq!(keymap.code('h'), Some(1));
        assert_eq!(keymap.code('e'), Some(2));
        assert_eq!(keymap.code('l'), Some(3));
        assert_eq!(keymap.code('o'), Some(4));
        assert_eq!(keymap.code('x'), None);
        assert_eq!(keymap.keys("hello").collect::<Vec<_>>(), [1, 2, 3, 3, 4]);
    }

    #[test]
    fn the_keymap_names_each_character_by_its_code_point() {
        let xkb = Keymap::of("I'm é😀").xkb();
        assert!(xkb.starts_with("xkb_keymap {\n"), "{xkb}");
        for line in [
            "minimum = 8;",
            "maximum = 15;",
            "<K1> = 9;",
            "<K6> = 14;",
            "key <K1> {[U0049]};",
            "key <K2> {[U0027]};",
            "key <K3> {[U006D]};",
            "key <K4> {[U0020]};",
            "key <K5> {[U00E9]};",
            "key <K6> {[U1F600]};",
            "xkb_types \"(unnamed)\" { include \"complete\" };",
            "xkb_compatibility \"(unnamed)\" { include \"complete\" };",
        ] {
            assert!(xkb.contains(line), "{line} in\n{xkb}");
        }
    }

    #[test]
    fn return_and_tab_keep_their_names_and_other_control_characters_are_left_out() {
        let keymap = Keymap::of("a\n\tb\u{7}");
        assert_eq!(keymap.keys("a\n\tb\u{7}").collect::<Vec<_>>(), [1, 2, 3, 4]);
        let xkb = keymap.xkb();
        assert!(xkb.contains("key <K2> {[Return]};"), "{xkb}");
        assert!(xkb.contains("key <K3> {[Tab]};"), "{xkb}");
        assert!(!xkb.contains("U0007"), "{xkb}");
    }

    #[test]
    fn a_burst_with_nothing_to_name_has_no_keymap() {
        assert!(Keymap::of("").is_empty());
        assert!(Keymap::of("\u{7}").is_empty());
        assert!(!Keymap::of(" ").is_empty());
    }
}
