//! One `config.toml` for both parts: say writes its settings at the top
//! and in `[projects]` and `[agents]`, listen in `[listen]`, and each
//! parser reads its own, leaving the other's lines, and the user's
//! comments, as they were.

use std::path::Path;

#[test]
fn both_parts_write_one_file_and_keep_each_other_s_lines() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    std::fs::write(
        &path,
        "# the voice agents start from\nvoice = \"bf_emma\"\n\n[projects.\"~/x\"]\nspeed = 0.9\n\n[listen]\nkey = \"fn\"\n",
    )
    .unwrap();

    say::settings::save(&path, "speed", say::settings::Value::Number(1.2)).unwrap();
    listen::tui::save(&path, &listen::tui::app::Setting::Volume(0)).unwrap();

    let text = std::fs::read_to_string(&path).unwrap();
    // The order, the comment and the `[listen]` table are as they were;
    // each part's change lands in its own place.
    assert_eq!(
        text,
        "# the voice agents start from\nvoice = \"bf_emma\"\nspeed = 1.2\n\n[projects.\"~/x\"]\nspeed = 0.9\n\n[listen]\nkey = \"fn\"\nvolume = 0\n"
    );

    let (say, warnings) = say::config::Config::parse(&text, Some(Path::new("/Users/me")));
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(say.voice.id, "bf_emma");
    assert_eq!(say.speed, 1.2);
    assert_eq!(say.projects.len(), 1, "{text}");
    assert_eq!(say.projects[0].dir, "~/x");
    assert_eq!(say.projects[0].overrides.speed, Some(0.9));

    let (listen, warnings) = listen::config::Config::parse(&text);
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(listen.key, listen::config::Key::Fn);
    assert_eq!(listen.volume, 0);
}
