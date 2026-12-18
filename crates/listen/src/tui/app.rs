//! listen's settings' state and what each key does to it. No terminal and
//! no I/O: `update` returns effects for `callbox config` to carry out.

use crate::config::{Config, Key as Hotkey, Language};
use common::Os;

/// The background volumes offered, as a percentage of yours.
pub const VOLUMES: [u32; 6] = [0, 10, 20, 30, 50, 100];

/// A key, as the screen understands it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    Enter,
    Esc,
    Char(char),
    /// Ctrl-C.
    Quit,
}

/// The editable rows, top to bottom.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    Key,
    Language,
    Sounds,
    BackgroundVolume,
    History,
    BuiltinVocabulary,
    Vocabulary,
}

/// Every row there is; `rows` gives those this system offers.
pub const ALL: [Row; 7] = [
    Row::Key,
    Row::Language,
    Row::Sounds,
    Row::BackgroundVolume,
    Row::History,
    Row::BuiltinVocabulary,
    Row::Vocabulary,
];

/// The rows this system offers, top to bottom.
pub fn rows() -> Vec<Row> {
    rows_on(Os::HERE)
}

/// The rows offered on `os`: Language only where it picks the model, and
/// the vocabularies only on a Mac, whose recogniser scores a term against
/// the audio and whose model learns a project's.
pub fn rows_on(os: Os) -> Vec<Row> {
    ALL.into_iter()
        .filter(|&row| match row {
            Row::Language => Language::offered(os),
            Row::BuiltinVocabulary | Row::Vocabulary => os == Os::Mac,
            Row::Key | Row::Sounds | Row::BackgroundVolume | Row::History => true,
        })
        .collect()
}

impl Row {
    pub fn label(self) -> &'static str {
        match self {
            Row::Key => "Key",
            Row::Language => "Language",
            Row::Sounds => "Sounds",
            Row::BackgroundVolume => "Background",
            Row::History => "History",
            Row::BuiltinVocabulary => "Tech names",
            Row::Vocabulary => "Vocabulary",
        }
    }

    /// One line on what it does, whatever its value, for `callbox config
    /// get --json`; the screen words some by their value instead.
    pub fn help(self) -> &'static str {
        match self {
            Row::Key => "tap or hold to dictate",
            Row::Language => "English, or any of 25 languages",
            Row::Sounds => "a sound as dictation starts and stops",
            Row::BackgroundVolume => {
                "how loud the Mac's other sound plays while you dictate, as a percentage of your volume"
            }
            Row::History => "keeps the last 10 for callbox history; off forgets them",
            Row::BuiltinVocabulary => "knows names such as Vercel and Netlify",
            Row::Vocabulary => "reads AGENTS.md and README.md locally (macOS 26 or higher)",
        }
    }
}

/// One setting and its new value, to write to the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Setting {
    Key(Hotkey),
    Language(Language),
    Sounds(bool),
    BackgroundVolume(u32),
    History(bool),
    BuiltinVocabulary(bool),
    Vocabulary(bool),
    /// No row of the screen's: only `callbox config set` changes it.
    Apps(Vec<String>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    Save(Setting),
    Quit,
    /// Up from the first row: the keys are the screen's again.
    Leave,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mode {
    List,
    /// Choosing a key; the index is into `Hotkey::ALL`.
    Picker(usize),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct App {
    /// Whether callbox watches the key itself; where the compositor binds
    /// it, the Key row only says so.
    pub own_key: bool,
    pub key: Hotkey,
    pub language: Language,
    pub sounds: bool,
    pub background_volume: u32,
    pub history: bool,
    pub builtin_vocabulary: bool,
    pub learn_vocabulary: bool,
    pub cursor: usize,
    pub mode: Mode,
    /// Whether anything was saved.
    pub changed: bool,
}

fn cycle<T: Copy + PartialEq>(all: &[T], current: T, forward: bool) -> T {
    let at = all.iter().position(|v| *v == current).unwrap_or(0);
    let next = if forward {
        (at + 1) % all.len()
    } else {
        (at + all.len() - 1) % all.len()
    };
    all[next]
}

impl App {
    pub fn new(config: &Config) -> App {
        App::keyed(config, crate::keys::OWN)
    }

    /// As `new`, with whether the key is callbox's own given.
    pub fn keyed(config: &Config, own_key: bool) -> App {
        App {
            own_key,
            key: config.key,
            language: config.language,
            sounds: config.sounds,
            background_volume: config.background.volume,
            history: config.history,
            builtin_vocabulary: config.builtin_vocabulary,
            learn_vocabulary: config.learn_vocabulary,
            cursor: 0,
            mode: Mode::List,
            changed: false,
        }
    }

    pub fn row(&self) -> Row {
        rows()[self.cursor]
    }

    pub fn update(&mut self, key: Key) -> Vec<Effect> {
        if key == Key::Quit {
            return vec![Effect::Quit];
        }
        match self.mode.clone() {
            Mode::List => self.list(key),
            Mode::Picker(at) => self.picker(at, key),
        }
    }

    fn save(&mut self, setting: Setting) -> Vec<Effect> {
        self.changed = true;
        vec![Effect::Save(setting)]
    }

    fn list(&mut self, key: Key) -> Vec<Effect> {
        match key {
            Key::Up if self.cursor == 0 => return vec![Effect::Leave],
            Key::Up => self.cursor -= 1,
            Key::Down => self.cursor = (self.cursor + 1).min(rows().len() - 1),
            Key::Esc | Key::Char('q') => return vec![Effect::Quit],
            Key::Enter => match self.row() {
                Row::Key if self.own_key => {
                    let at = Hotkey::ALL.iter().position(|k| *k == self.key).unwrap_or(0);
                    self.mode = Mode::Picker(at);
                }
                Row::Key => {}
                Row::Language
                | Row::Sounds
                | Row::BackgroundVolume
                | Row::History
                | Row::BuiltinVocabulary
                | Row::Vocabulary => {
                    return self.cycle(true);
                }
            },
            Key::Right => return self.cycle(true),
            Key::Left => return self.cycle(false),
            _ => {}
        }
        vec![]
    }

    /// Step the current row's choice in place.
    fn cycle(&mut self, forward: bool) -> Vec<Effect> {
        match self.row() {
            Row::Key if !self.own_key => vec![],
            Row::Key => {
                self.key = cycle(&Hotkey::ALL, self.key, forward);
                self.save(Setting::Key(self.key))
            }
            Row::Language => {
                self.language = cycle(&Language::ALL, self.language, forward);
                self.save(Setting::Language(self.language))
            }
            Row::Sounds => {
                self.sounds = !self.sounds;
                self.save(Setting::Sounds(self.sounds))
            }
            Row::BackgroundVolume => {
                self.background_volume = cycle(&VOLUMES, self.background_volume, forward);
                self.save(Setting::BackgroundVolume(self.background_volume))
            }
            Row::History => {
                self.history = !self.history;
                self.save(Setting::History(self.history))
            }
            Row::BuiltinVocabulary => {
                self.builtin_vocabulary = !self.builtin_vocabulary;
                self.save(Setting::BuiltinVocabulary(self.builtin_vocabulary))
            }
            Row::Vocabulary => {
                self.learn_vocabulary = !self.learn_vocabulary;
                self.save(Setting::Vocabulary(self.learn_vocabulary))
            }
        }
    }

    fn picker(&mut self, at: usize, key: Key) -> Vec<Effect> {
        match key {
            Key::Up => self.mode = Mode::Picker(at.saturating_sub(1)),
            Key::Down => self.mode = Mode::Picker((at + 1).min(Hotkey::ALL.len() - 1)),
            Key::Esc | Key::Char('q') => self.mode = Mode::List,
            Key::Enter => {
                self.mode = Mode::List;
                self.key = Hotkey::ALL[at];
                return self.save(Setting::Key(self.key));
            }
            _ => {}
        }
        vec![]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// With a key of callbox's own, as on a Mac, whatever system runs the
    /// tests.
    fn app() -> App {
        App::keyed(&Config::default(), true)
    }

    #[test]
    fn arrows_move_and_stop_at_the_ends() {
        let mut a = app();
        a.update(Key::Up);
        assert_eq!(a.cursor, 0);
        for _ in 0..9 {
            a.update(Key::Down);
        }
        assert_eq!(a.row(), *rows().last().unwrap());
    }

    #[test]
    fn right_cycles_the_key_and_saves() {
        let mut a = app();
        let effects = a.update(Key::Right);
        assert_eq!(a.key, Hotkey::RightOption);
        assert_eq!(
            effects,
            vec![Effect::Save(Setting::Key(Hotkey::RightOption))]
        );
        assert!(a.changed);
    }

    #[test]
    fn left_wraps_round() {
        let mut a = app();
        a.update(Key::Left);
        assert_eq!(a.key, Hotkey::Fn);
    }

    /// Down from the first row to `row`, which this system offers.
    fn down_to(a: &mut App, row: Row) {
        let at = rows().iter().position(|r| *r == row).unwrap();
        for _ in 0..at {
            a.update(Key::Down);
        }
        assert_eq!(a.row(), row);
    }

    #[test]
    #[cfg(not(target_os = "macos"))]
    fn enter_flips_the_language() {
        let mut a = app();
        down_to(&mut a, Row::Language);
        assert_eq!(
            a.update(Key::Enter),
            vec![Effect::Save(Setting::Language(Language::Any))]
        );
        assert_eq!(
            a.update(Key::Left),
            vec![Effect::Save(Setting::Language(Language::English))]
        );
    }

    #[test]
    fn enter_toggles_sounds() {
        let mut a = app();
        down_to(&mut a, Row::Sounds);
        assert_eq!(
            a.update(Key::Enter),
            vec![Effect::Save(Setting::Sounds(false))]
        );
        assert_eq!(
            a.update(Key::Enter),
            vec![Effect::Save(Setting::Sounds(true))]
        );
    }

    /// What `callbox config get --json` shows under each setting, the same
    /// whatever its value.
    #[test]
    fn each_row_has_help_of_its_own() {
        let help: Vec<_> = ALL.iter().map(|row| row.help()).collect();
        assert_eq!(
            help,
            [
                "tap or hold to dictate",
                "English, or any of 25 languages",
                "a sound as dictation starts and stops",
                "how loud the Mac's other sound plays while you dictate, as a percentage of your volume",
                "keeps the last 10 for callbox history; off forgets them",
                "knows names such as Vercel and Netlify",
                "reads AGENTS.md and README.md locally (macOS 26 or higher)",
            ]
        );
    }

    /// On by default, and only where the recogniser scores terms.
    #[test]
    #[cfg(target_os = "macos")]
    fn enter_toggles_the_built_in_vocabulary() {
        let mut a = app();
        assert!(a.builtin_vocabulary);
        down_to(&mut a, Row::BuiltinVocabulary);
        assert_eq!(
            a.update(Key::Enter),
            vec![Effect::Save(Setting::BuiltinVocabulary(false))]
        );
        assert_eq!(
            a.update(Key::Left),
            vec![Effect::Save(Setting::BuiltinVocabulary(true))]
        );
    }

    /// Off by default: it runs Apple's model on a project's docs.
    #[test]
    #[cfg(target_os = "macos")]
    fn enter_toggles_learning_a_project_s_vocabulary() {
        let mut a = app();
        assert!(!a.learn_vocabulary);
        down_to(&mut a, Row::Vocabulary);
        assert_eq!(
            a.update(Key::Enter),
            vec![Effect::Save(Setting::Vocabulary(true))]
        );
        assert_eq!(
            a.update(Key::Left),
            vec![Effect::Save(Setting::Vocabulary(false))]
        );
    }

    /// A Mac's one model hears every language, so there is no Language
    /// there, and hears every dictation again, with nothing to turn off.
    /// Elsewhere Language picks the model. Only a Mac has Apple's model to
    /// learn a project's vocabulary with.
    #[test]
    fn language_is_a_row_everywhere_but_a_mac_and_vocabulary_on_a_mac_alone() {
        assert_eq!(
            rows_on(Os::Mac),
            [
                Row::Key,
                Row::Sounds,
                Row::BackgroundVolume,
                Row::History,
                Row::BuiltinVocabulary,
                Row::Vocabulary
            ]
        );
        for os in [Os::Linux, Os::Windows] {
            assert_eq!(
                rows_on(os),
                [
                    Row::Key,
                    Row::Language,
                    Row::Sounds,
                    Row::BackgroundVolume,
                    Row::History
                ],
                "{os:?}"
            );
        }
    }

    #[test]
    fn the_volume_offers_30_beside_20() {
        assert_eq!(VOLUMES, [0, 10, 20, 30, 50, 100]);
    }

    #[test]
    fn the_volume_steps_through_its_levels() {
        let mut a = app();
        down_to(&mut a, Row::BackgroundVolume);
        assert_eq!(
            a.update(Key::Right),
            vec![Effect::Save(Setting::BackgroundVolume(100))]
        );
        a.update(Key::Left);
        assert_eq!(
            a.update(Key::Left),
            vec![Effect::Save(Setting::BackgroundVolume(30))]
        );
    }

    #[test]
    fn the_picker_saves_on_enter_and_cancels_on_esc() {
        let mut a = app();
        a.update(Key::Enter);
        assert_eq!(a.mode, Mode::Picker(0));
        a.update(Key::Down);
        a.update(Key::Down);
        assert!(a.update(Key::Esc).is_empty());
        assert_eq!(a.mode, Mode::List);
        assert_eq!(a.key, Hotkey::RightCommand);
        a.update(Key::Enter);
        a.update(Key::Down);
        a.update(Key::Down);
        let effects = a.update(Key::Enter);
        assert_eq!(
            effects,
            vec![Effect::Save(Setting::Key(Hotkey::RightControl))]
        );
        assert_eq!(a.mode, Mode::List);
    }

    #[test]
    fn q_and_esc_quit_from_the_list() {
        assert_eq!(app().update(Key::Char('q')), vec![Effect::Quit]);
        assert_eq!(app().update(Key::Esc), vec![Effect::Quit]);
    }

    #[test]
    fn where_the_compositor_binds_the_key_the_key_row_cannot_change() {
        let mut a = App::keyed(&Config::default(), false);
        assert!(a.update(Key::Enter).is_empty());
        assert_eq!(a.mode, Mode::List);
        assert!(a.update(Key::Right).is_empty());
        assert!(a.update(Key::Left).is_empty());
        assert!(!a.changed);
    }

    #[test]
    fn up_from_the_first_row_leaves_the_list() {
        let mut a = App::new(&Config::default());
        assert_eq!(a.update(Key::Up), vec![Effect::Leave]);
        a.update(Key::Down);
        assert!(a.update(Key::Up).is_empty());
    }
}
