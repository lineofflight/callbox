//! Drawing listen's settings and status into a part of `callbox config`'s
//! screen.

use super::app::{App, Mode, Row, rows};
use super::status::Status;
use crate::config::{Key, Language};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, List, ListItem, ListState, Paragraph};

fn value(app: &App, row: Row) -> String {
    match row {
        Row::Key if !app.own_key => "your compositor's".to_string(),
        Row::Key => app.key.label().to_string(),
        Row::Language => app.language.label().to_string(),
        Row::Sounds => (if app.sounds { "on" } else { "off" }).to_string(),
        Row::BackgroundVolume => format!("{}%", app.background_volume),
        Row::History => (if app.history { "on" } else { "off" }).to_string(),
        Row::BuiltinVocabulary => (if app.builtin_vocabulary { "on" } else { "off" }).to_string(),
        Row::Vocabulary => (if app.learn_vocabulary { "on" } else { "off" }).to_string(),
    }
}

/// The line beside `row`: what its value does, where that depends on it.
fn hint(app: &App, row: Row) -> &'static str {
    match row {
        Row::Language => match app.language {
            Language::English => "English only",
            Language::Any => "any of 25 languages",
        },
        Row::BackgroundVolume => match app.background_volume {
            0 => "the Mac's other sound is muted while you dictate",
            100 => "the Mac's other sound is left at your volume",
            _ => "of your volume, for other sound while you dictate",
        },
        Row::Key if !app.own_key => "bound there to callbox key press and release",
        Row::Key | Row::Sounds | Row::History | Row::BuiltinVocabulary | Row::Vocabulary => {
            row.help()
        }
    }
}

/// Draw the settings, then the status below them, inside `area`.
pub fn draw_in(frame: &mut Frame, area: Rect, app: &App, status: &Status) {
    let rows = rows();
    let [settings, _, status_area] = Layout::vertical([
        Constraint::Length(rows.len() as u16),
        Constraint::Length(1),
        Constraint::Min(0),
    ])
    .areas(area);

    let dim = Style::new().add_modifier(Modifier::DIM);
    let items: Vec<ListItem> = rows
        .iter()
        .map(|&row| {
            ListItem::new(Line::from(vec![
                Span::raw(format!("{:12}", row.label())),
                Span::styled(
                    format!("{:22}", value(app, row)),
                    Style::new().add_modifier(Modifier::BOLD),
                ),
                Span::styled(hint(app, row), dim),
            ]))
        })
        .collect();
    let mut state = ListState::default().with_selected(Some(app.cursor));
    frame.render_stateful_widget(
        List::new(items)
            .highlight_symbol("> ")
            .highlight_style(Style::new().add_modifier(Modifier::REVERSED)),
        settings,
        &mut state,
    );

    let mut lines = vec![Line::from(Span::styled("Status", dim))];
    match status.daemon.as_deref() {
        Some([state, rows @ ..]) => {
            lines.push(Line::from(format!("Daemon      {state}")));
            lines.extend(rows.iter().map(|l| Line::from(format!("            {l}"))));
        }
        _ => lines.push(Line::from("Daemon      not running")),
    }
    lines.push(Line::from(format!("Config      {}", status.config_file)));
    lines.push(Line::from(format!(
        "Vocabulary  {} ({} terms)",
        status.vocabulary_file, status.terms
    )));
    for (name, present) in &status.models {
        lines.push(Line::from(format!(
            "Models      {name}: {}",
            if *present { "present" } else { "missing" }
        )));
    }
    frame.render_widget(Paragraph::new(lines), status_area);

    if let Mode::Picker(at) = app.mode {
        picker(frame, area, at);
    }
}

fn picker(frame: &mut Frame, area: Rect, at: usize) {
    let height = Key::ALL.len() as u16 + 2;
    // Just below the Key row.
    let rect = Rect {
        x: area.x + 14,
        y: area.y + 1,
        width: 22.min(area.width.saturating_sub(14)),
        height: height.min(area.height.saturating_sub(1)),
    };
    let items: Vec<ListItem> = Key::ALL.iter().map(|k| ListItem::new(k.label())).collect();
    let mut state = ListState::default().with_selected(Some(at));
    frame.render_widget(Clear, rect);
    frame.render_stateful_widget(
        List::new(items)
            .block(Block::bordered().title("Key"))
            .highlight_symbol("> ")
            .highlight_style(Style::new().add_modifier(Modifier::REVERSED)),
        rect,
        &mut state,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    fn status() -> Status {
        Status {
            daemon: Some(vec![
                "on".into(),
                "recogniser  Core ML".into(),
                "dictations  3".into(),
            ]),
            config_file: "/c/config.toml".into(),
            vocabulary_file: "/c/vocabulary.txt".into(),
            terms: 2,
            models: vec![("Core ML (Mac)", true), ("ONNX", false)],
        }
    }

    fn render(app: &App) -> String {
        let mut terminal = Terminal::new(TestBackend::new(90, 28)).unwrap();
        terminal
            .draw(|f| draw_in(f, f.area(), app, &status()))
            .unwrap();
        terminal
            .backend()
            .buffer()
            .content()
            .chunks(90)
            .map(|row| row.iter().map(|c| c.symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn the_screen_shows_settings_and_status() {
        let text = render(&App::keyed(&Config::default(), true));
        // A Mac's one model hears every language: none to pick there.
        let language = ["Language    English", "English only"];
        if Language::offered(common::Os::HERE) {
            for want in language {
                assert!(text.contains(want), "no {want:?} in\n{text}");
            }
        } else {
            assert!(!text.contains("Language"), "{text}");
        }
        for want in [
            "Right Command",
            "Sounds",
            "on",
            "Background  50%",
            "of your volume, for other sound while you dictate",
            "Daemon      on",
            "            recogniser  Core ML",
            "/c/config.toml",
            "2 terms",
            "present",
            "missing",
        ] {
            assert!(text.contains(want), "no {want:?} in\n{text}");
        }
    }

    #[test]
    fn where_the_compositor_binds_the_key_the_row_says_so() {
        let text = render(&App::keyed(&Config::default(), false));
        assert!(text.contains("your compositor's"), "{text}");
        assert!(
            text.contains("bound there to callbox key press and release"),
            "{text}"
        );
        assert!(!text.contains("Right Command"), "{text}");
    }

    #[test]
    fn the_picker_lists_the_keys() {
        let mut app = App::keyed(&Config::default(), true);
        app.mode = Mode::Picker(0);
        let text = render(&app);
        for want in ["Right Option", "Right Shift", "Fn"] {
            assert!(text.contains(want), "no {want:?} in\n{text}");
        }
    }
}
