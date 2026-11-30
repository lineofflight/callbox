//! One `config.toml` for both parts: say writes its settings in
//! `[speech]`, `[projects]` and `[agents]`, listen in `[dictation]`, and each
//! parser reads its own, leaving the other's lines, and the user's
//! comments, as they were.

use std::path::Path;

#[test]
fn both_parts_write_one_file_and_keep_each_other_s_lines() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    std::fs::write(
        &path,
        "[speech]\n# the voice agents start from\nvoice = \"charles\"\n\n[projects.\"~/x\"]\nvoice = \"eve\"\n\n[dictation]\nkey = \"fn\"\n",
    )
    .unwrap();

    say::settings::save(&path, "volume", say::settings::Value::Number(0.5)).unwrap();
    listen::tui::save(&path, &listen::tui::app::Setting::BackgroundVolume(0)).unwrap();

    let text = std::fs::read_to_string(&path).unwrap();
    // The order, the comment and the `[dictation]` table are as they were;
    // each part's change lands in its own place.
    assert_eq!(
        text,
        "[speech]\n# the voice agents start from\nvoice = \"charles\"\nvolume = 0.5\n\n[projects.\"~/x\"]\nvoice = \"eve\"\n\n[dictation]\nkey = \"fn\"\nbackground.volume = 0\n"
    );

    let (say, warnings) = say::config::Config::parse(&text, Some(Path::new("/Users/me")));
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(say.voice.id, "charles");
    assert_eq!(say.volume, 0.5);
    assert_eq!(say.projects.len(), 1, "{text}");
    assert_eq!(say.projects[0].dir, "~/x");
    assert_eq!(say.projects[0].overrides.voice, say::voices::find("eve"));

    let (listen, warnings) = listen::config::Config::parse(&text);
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(listen.key, listen::config::Key::Fn);
    assert_eq!(listen.background.volume, 0);
}
