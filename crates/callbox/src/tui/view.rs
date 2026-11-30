//! Draws `callbox config` in bands, top to bottom: the title and the config
//! file; the tab bar; the tab's settings, or the picker for one of them in
//! their place; the setting's help; key hints; and the status when there
//! is one. Blank rows set them apart and give
//! way first on a short terminal.

use super::app::{App, Focus, Tab};
use super::logo;
use super::stats;
use super::status;
use crate::daemon::protocol::PartState;
use listen::tui::app as listen_app;
use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::symbols::line;
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{
    Axis, Chart, Dataset, GraphType, HighlightSpacing, LineGauge, List, ListItem, ListState,
    Paragraph,
};
use say::settings::{Kind, SETTINGS, Setting, VOICE, Value};
use say::voices::{self, Gender};

/// The cursor's mark, and the room it takes on every row of a list.
const CURSOR: &str = "> ";

/// How far everything under the title sits in.
const INDENT: u16 = 2;

/// The cursor's row and the current tab: the terminal's blue.
const CURRENT: Style = Style::new().fg(Color::Blue);

/// A band of the screen, in screen order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Band {
    Brand,
    Tabs,
    AboveBody,
    Body,
    BelowBody,
    Help,
    AboveHints,
    Hints,
    Status,
}

/// What a short terminal gives up, first to last: the blank rows, then
/// what the body does best without, then the voice row. The tab bar goes
/// only before the hints.
const GIVE_WAY: [Band; 8] = [
    Band::AboveHints,
    Band::BelowBody,
    Band::AboveBody,
    Band::Help,
    Band::Status,
    Band::Brand,
    Band::Tabs,
    Band::Hints,
];

/// The whole screen. `file` is the config file as the title row shows
/// it; `logo` drifts the colours through the title.
pub fn draw(frame: &mut Frame, app: &App, file: &str, logo: &logo::State) {
    let bands = bands(app, frame.area().height, file);
    let heights = bands.iter().map(|&(_, rows)| Constraint::Length(rows));
    let areas = Layout::vertical(heights.chain([Constraint::Min(0)])).split(frame.area());
    for (&(band, _), &area) in bands.iter().zip(areas.iter()) {
        let inner = indented(area);
        match band {
            Band::Brand => brand(frame, area, app, file, logo),
            Band::Tabs => frame.render_widget(Paragraph::new(tabs_row(app)), area),
            Band::Body => match app.tab {
                Tab::Status => status_view(frame, app, inner, file),
                Tab::Stats => stats_view(frame, app, inner),
                Tab::You => {
                    listen::tui::view::draw_in(frame, inner, &app.listen, &app.listen_status)
                }
                Tab::PerAgent if app.agent.is_none() => agent_list(frame, app, inner),
                _ => match app.focus {
                    Focus::Picker => picker(frame, app, inner),
                    Focus::List | Focus::Tabs | Focus::Agents => list(frame, app, inner),
                    Focus::SubTabs => {
                        unreachable!("Focus::SubTabs only occurs on the Stats tab")
                    }
                },
            },
            Band::Help => frame.render_widget(Paragraph::new(help_lines(app)).dim(), inner),
            Band::Hints => frame.render_widget(Paragraph::new(key_hints(app)), inner),
            Band::Status => {
                if let Some(text) = &app.status {
                    frame.render_widget(Paragraph::new(text.as_str()).yellow(), inner);
                }
            }
            _ => {}
        }
    }
}

/// The bands that fit in `height` rows, each with its rows. While others
/// give way, the body keeps all it wants up to a picker's title, gap and
/// five choices; then it takes what it wants of the rest. The tab bar
/// gives way on a short terminal, like the other bands.
fn bands(app: &App, height: u16, file: &str) -> Vec<(Band, u16)> {
    let wanted = wanted(app, file);
    // Room for the project or agent note on a settings tab, so switching
    // keeps the rows still; the Status and Stats tabs and the Agents
    // tab's own list have no per-setting help.
    let settings_tab = matches!(app.tab, Tab::Agents | Tab::Project)
        || (app.tab == Tab::PerAgent && app.agent.is_some());
    let help = if !settings_tab {
        0
    } else if app.project.is_some() || !app.agents.is_empty() {
        2
    } else {
        1
    };
    // The Status, Stats and Listen tabs' bodies are a fixed dump, not a
    // picker, so they take all they want rather than giving way at five
    // choices.
    let body_cap = if matches!(app.tab, Tab::Status | Tab::Stats | Tab::You) {
        wanted
    } else {
        2 + 5
    };
    let mut bands = vec![
        (Band::Brand, 1),
        (Band::Tabs, 1),
        (Band::AboveBody, 1),
        (Band::Body, wanted.min(body_cap)),
        (Band::BelowBody, 1),
    ];
    if help > 0 {
        bands.push((Band::Help, help));
    }
    bands.extend([(Band::AboveHints, 1), (Band::Hints, 1)]);
    if app.status.is_some() {
        bands.push((Band::Status, 1));
    }
    for band in GIVE_WAY {
        if bands.iter().map(|&(_, rows)| rows).sum::<u16>() <= height {
            break;
        }
        bands.retain(|&(b, _)| b != band);
    }
    let others: u16 = bands
        .iter()
        .filter(|&&(b, _)| b != Band::Body)
        .map(|&(_, rows)| rows)
        .sum();
    for (band, rows) in &mut bands {
        if *band == Band::Body {
            *rows = wanted.min(height.saturating_sub(others));
        }
    }
    bands
}

/// The rows the body would fill: the Status tab's own dump, the list (as
/// long on every settings tab so switching keeps the rows still), or a
/// picker's title, a gap and its choices.
fn wanted(app: &App, file: &str) -> u16 {
    match app.tab {
        Tab::Status => return status_lines(app, file).len() as u16,
        Tab::Stats => return stats_wanted(app),
        Tab::You => return listen_wanted(app),
        Tab::Agents | Tab::Project | Tab::PerAgent => {}
    }
    if app.tab == Tab::PerAgent && app.agent.is_none() {
        return app.agents.len().max(1) as u16;
    }
    let rows = match (app.focus, app.setting().kind) {
        (Focus::List | Focus::Tabs | Focus::Agents, _) => SETTINGS.len(),
        (Focus::Picker, Kind::Voice) => 2 + voice_rows(app).0.len(),
        (Focus::Picker, Kind::Number { .. } | Kind::Hours) => 2 + 1,
        (Focus::SubTabs, _) => unreachable!("Focus::SubTabs only occurs on the Stats tab"),
    };
    rows as u16
}

/// The rows the You tab's body fills: listen's settings, a blank,
/// then its status lines, as `listen::tui::view::draw_in` lays them out;
/// while the key picker is open, room for it under the Key row too.
fn listen_wanted(app: &App) -> u16 {
    let status = &app.listen_status;
    let daemon = 1 + status.daemon.as_ref().map_or(0, Vec::len);
    let status_lines = 1 + daemon + 2 + status.models.len();
    let rows = listen_app::rows().len() + 1 + status_lines;
    let picker = match app.listen.mode {
        listen_app::Mode::Picker(_) => 1 + listen::config::Key::ALL.len() + 2,
        _ => 0,
    };
    rows.max(picker) as u16
}

/// `area` less the columns everything under the title is indented by.
fn indented(area: Rect) -> Rect {
    let [_, inner] =
        Layout::horizontal([Constraint::Length(INDENT), Constraint::Min(0)]).areas(area);
    inner
}

/// The top row: "callbox" drifting through the gradient on the left; on
/// the right "Muted" in a warning colour while the daemon says it is,
/// then the file, dim.
fn brand(frame: &mut Frame, area: Rect, app: &App, file: &str, logo: &logo::State) {
    let left = logo::title("callbox", logo);
    let left_width: usize = left.iter().map(|s| s.content.chars().count()).sum();
    let mut right = Vec::new();
    if let Some(m) = title_mute(app) {
        right.push(Span::from(m).yellow());
        right.push(Span::raw("  "));
    }
    right.push(Span::from(file.to_string()).dim());
    let [name_area, _, file_area] = Layout::horizontal([
        Constraint::Length(left_width as u16),
        Constraint::Length(1),
        Constraint::Min(0),
    ])
    .areas(area);
    frame.render_widget(Paragraph::new(Line::from(left)), name_area);
    frame.render_widget(
        Paragraph::new(Line::from(right)).alignment(Alignment::Right),
        file_area,
    );
}

/// The tab row, as Claude Code's /config has it: "Config" in bold, then
/// the tabs. Project shows only inside a project; Agents and Status
/// always, so the bar always shows now.
fn tabs_row(app: &App) -> Line<'static> {
    let mut spans = vec![Span::from("Config").bold().light_blue(), Span::raw(" ")];
    let tabs = app.tab_sequence().into_iter().map(|tab| (tab.label(), tab));
    spans.extend(tab_spans(tabs, app.tab, app.focus == Focus::Tabs));
    Line::from(spans)
}

/// "Muted", "Muted, `<n>` left" or "Muted until `<time>`" beside the
/// title; `None` unless the daemon is reachable and says it is muted.
fn title_mute(app: &App) -> Option<String> {
    match &app.health {
        status::Health::Reachable(info) => mute_label(info),
        status::Health::Unreachable | status::Health::Held => None,
    }
}

/// `info`'s mute in words, as `callbox status` puts it.
fn mute_label(info: &status::Info) -> Option<String> {
    let until = crate::status::clock(info.unmute_at);
    crate::status::mute_label(
        info.muted,
        info.quiet_hours,
        info.unmute_in_secs,
        until.as_deref(),
    )
}

/// Each of `tabs` by name, padded by a space, the `current` one lit or,
/// while its row has focus, filled: the lit colours reversed, so the
/// text takes the terminal's own background, white on a light theme and
/// dark on a dark one.
fn tab_spans<T: PartialEq>(
    tabs: impl IntoIterator<Item = (&'static str, T)>,
    current: T,
    focused: bool,
) -> Vec<Span<'static>> {
    let lit = if focused {
        Style::new()
            .fg(Color::LightBlue)
            .add_modifier(Modifier::REVERSED)
    } else {
        Style::new().fg(Color::LightBlue).bold()
    };
    tabs.into_iter()
        .map(|(name, tab)| {
            let text = format!(" {name} ");
            if tab == current {
                Span::styled(text, lit)
            } else {
                Span::raw(text)
            }
        })
        .collect()
}

/// A list as every list here draws one: the cursor's row blue behind
/// `CURSOR`, its column kept even while nothing is selected.
fn cursor_list<'a, T: Into<ListItem<'a>>>(items: impl IntoIterator<Item = T>) -> List<'a> {
    List::new(items)
        .highlight_symbol(CURSOR)
        .highlight_style(CURRENT)
        .highlight_spacing(HighlightSpacing::Always)
}

/// The first of `total` rows to show, `visible` at a time, so the
/// `cursor`'s stays centred until the end is in view.
fn centred_offset(cursor: usize, total: usize, visible: usize) -> usize {
    cursor
        .saturating_sub(visible / 2)
        .min(total.saturating_sub(visible))
}

/// A value as the list shows it: a voice by name, a number as the file
/// writes it.
fn shown(value: Value) -> String {
    match value {
        Value::Voice(voice) => voice.name.to_string(),
        number => number.to_string(),
    }
}

/// Each setting the tab lists with its value, the values in a column
/// that stays put across tabs, the cursor's row blue; a project row its
/// entry leaves out reads `default (<value>)`, dim. No row shows as the
/// cursor once focus has moved up to the tab bar.
fn list(frame: &mut Frame, app: &App, area: Rect) {
    let width = SETTINGS.iter().map(|s| s.label.len()).max().unwrap_or(0) + 3;
    let rows: Vec<ListItem> = app
        .rows()
        .into_iter()
        .map(|setting| {
            let value = match app.value(setting) {
                Some(value) => Span::raw(shown(value)),
                None => Span::raw(format!("default ({})", shown(setting.of(&app.saved)))).dim(),
            };
            ListItem::new(Line::from(vec![
                Span::raw(format!("{:<width$}", setting.label)),
                value,
            ]))
        })
        .collect();
    let list = cursor_list(rows);
    let selected = (app.focus != Focus::Tabs).then_some(app.row);
    let mut state = ListState::default().with_selected(selected);
    frame.render_stateful_widget(list, area, &mut state);
}

/// The Per agent tab's own list: every agent's name, dim (with no marker
/// symbol) while it is not connected right now; or, with none at all, a
/// dim line saying they appear once they connect.
fn agent_list(frame: &mut Frame, app: &App, area: Rect) {
    if app.agents.is_empty() {
        frame.render_widget(
            Paragraph::new("agents appear here once they connect").dim(),
            area,
        );
        return;
    }
    let rows: Vec<ListItem> = app
        .agents
        .iter()
        .map(|a| {
            let name = Line::from(a.name.clone());
            ListItem::new(if a.connected { name } else { name.dim() })
        })
        .collect();
    let list = cursor_list(rows);
    let selected = (app.focus == Focus::Agents).then_some(app.agent_row);
    let mut state = ListState::default().with_selected(selected);
    frame.render_stateful_widget(list, area, &mut state);
}

/// The choices for the setting under the list's cursor, under a title
/// naming it and, on a project's tab or a drilled-into agent's, whose it
/// is.
fn picker(frame: &mut Frame, app: &App, area: Rect) {
    let setting = app.setting();
    let title = if let Some(project) = app.project_tab() {
        format!("{} for {}", setting.label, project.dir)
    } else if let Some(agent) = app.agent_tab() {
        format!("{} for {}", setting.label, agent.name)
    } else {
        setting.label.to_string()
    };
    let [title_area, _, choices] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Min(0),
    ])
    .areas(area);
    frame.render_widget(Paragraph::new(Span::from(title).bold()), title_area);
    match setting.kind {
        Kind::Voice => voice_list(frame, app, choices),
        Kind::Number { min, max, .. } => number(frame, app, setting, choices, min, max),
        Kind::Hours => hours(frame, app, choices),
    }
}

/// The quiet hours in their picker, the end under the cursor blue; `off`
/// with none.
fn hours(frame: &mut Frame, app: &App, area: Rect) {
    let line = match app.hours {
        None => Line::from(say::mute::OFF),
        Some(window) => {
            let lit = |end: bool| {
                if app.hours_end == end {
                    CURRENT
                } else {
                    Style::new()
                }
            };
            Line::from(vec![
                Span::styled(window.start.to_string(), lit(false)),
                Span::raw(" to "),
                Span::styled(window.end.to_string(), lit(true)),
            ])
        }
    };
    // In line with the voice headings, past the cursor's room.
    let [_, area] =
        Layout::horizontal([Constraint::Length(CURSOR.len() as u16), Constraint::Min(0)])
            .areas(area);
    frame.render_widget(Paragraph::new(line), area);
}

/// The voices under their languages, and the user's own under
/// `OWN_HEADING`, each by name with its gender, if any, dim beside it in
/// an aligned column; `*` on the tab's own and, on a project's tab,
/// `default` on the voice it falls back to. The cursor's row also carries
/// its id, dim, at the end, so it stays discoverable without cluttering
/// every other row. Returns the rows and which one the cursor is on.
fn voice_rows(app: &App) -> (Vec<Line<'static>>, usize) {
    let chosen = match app.value(&VOICE) {
        Some(Value::Voice(voice)) => Some(voice.id),
        _ => None,
    };
    let fallback = app.scoped().then_some(app.saved.voice.id);
    // Room for the longest name and a star, so the genders line up.
    let name_width = app
        .voices
        .iter()
        .map(|v| v.name.chars().count())
        .max()
        .unwrap_or(0)
        + 2;
    // "female" is the longer of the two gender words.
    let gender_width = "female".len();
    let mut rows = Vec::new();
    let mut cursor = 0;
    let mut heading = None;
    for (i, voice) in app.voices.iter().enumerate() {
        let group = match voice.language {
            Some(language) => language.name(),
            None => voices::OWN_HEADING,
        };
        if heading != Some(group) {
            heading = Some(group);
            rows.push(Line::from(group).bold());
        }
        let on_cursor = i == app.voice_row;
        if on_cursor {
            cursor = rows.len();
        }
        let star = if chosen == Some(voice.id) { " *" } else { "" };
        let name = format!("{}{star}", voice.name);
        let gender = voice.gender.map_or("", Gender::word);
        let mut spans = vec![
            Span::raw(format!("  {name:<name_width$}  ")),
            Span::raw(format!("{gender:<gender_width$}")).dim(),
        ];
        if on_cursor {
            spans.push(Span::raw(format!("   {}", voice.id)).dim());
        }
        if fallback == Some(voice.id) {
            spans.push(Span::raw("  default").dim());
        }
        rows.push(Line::from(spans));
    }
    (rows, cursor)
}

/// The voice picker, its cursor's row blue and kept centred as it scrolls,
/// and as wide as the rows.
fn voice_list(frame: &mut Frame, app: &App, area: Rect) {
    let (rows, cursor) = voice_rows(app);
    let widest = rows.iter().map(Line::width).max().unwrap_or(0) + CURSOR.len();
    let area = Rect {
        width: area.width.min(widest as u16),
        ..area
    };
    let offset = centred_offset(cursor, rows.len(), area.height as usize);
    let list = cursor_list(rows);
    let mut state = ListState::default()
        .with_selected(Some(cursor))
        .with_offset(offset);
    frame.render_stateful_widget(list, area, &mut state);
}

/// A slider across `min` to `max`, filled up to where it is, labelled
/// `default (<n>)` while it sits on the default of a project row its entry
/// leaves out.
fn number(frame: &mut Frame, app: &App, setting: &Setting, area: Rect, min: f64, max: f64) {
    let n = app.slider;
    let label = match app.value(setting) {
        None if setting.of(&app.settings()) == Value::Number(n) => format!("default ({n:?}) "),
        _ => format!("{n:?} "),
    };
    // In line with the voice headings, past the cursor's room.
    let [_, area] =
        Layout::horizontal([Constraint::Length(CURSOR.len() as u16), Constraint::Min(0)])
            .areas(area);
    let [gauge] = Layout::vertical([Constraint::Length(1)]).areas(area);
    frame.render_widget(
        LineGauge::default()
            .ratio(((n - min) / (max - min)).clamp(0.0, 1.0))
            .label(label)
            .filled_symbol(line::THICK_HORIZONTAL)
            .unfilled_style(Style::new().dim()),
        gauge,
    );
}

/// The setting's help; on a project's tab, whose it is; drilled into an
/// agent on the Per agent tab, the breadcrumb leading to it.
fn help_lines(app: &App) -> Text<'static> {
    let mut lines = Vec::new();
    if let Some(agent) = app.agent_tab() {
        lines.push(Line::from(format!("Agents › {}", agent.name)).bold());
    }
    lines.push(Line::from(app.setting().help(app.os)));
    if let Some(project) = app.project_tab() {
        lines.push(Line::from(format!(
            "Only for agents working in {}.",
            project.dir
        )));
    }
    Text::from(lines)
}

/// The keys the tab bar, the Status tab, the Per agent tab's own list, the
/// list or the open picker take, each dim: `↑ tabs` on the Status tab and
/// on the list's first row, since that is where ↑ reaches the tab bar,
/// `⌫ reset` on a project's tab or a drilled-into agent's, and `Esc to go
/// back` rather than `close` while drilled into an agent, since Esc there
/// returns to its list instead of quitting.
fn key_hints(app: &App) -> Line<'static> {
    if app.focus == Focus::Tabs {
        return hint_line(&[("←/→/Tab", "switch"), ("↓", "return"), ("Esc", "close")]);
    }
    if app.focus == Focus::SubTabs {
        return hint_line(&[("←/→", "switch"), ("↓", "return"), ("Esc", "close")]);
    }
    if app.tab == Tab::You {
        return listen_hints(app);
    }
    if app.tab == Tab::Status {
        return hint_line(&[("↑", "tabs"), ("Esc", "close")]);
    }
    if app.tab == Tab::Stats {
        return stats_hints(app);
    }
    if app.tab == Tab::PerAgent && app.agent.is_none() {
        return agent_list_hints(app);
    }
    let esc = if app.agent_tab().is_some() {
        ("Esc", "go back")
    } else {
        ("Esc", "close")
    };
    let (keys, last): (Vec<(&str, &str)>, _) = match (app.focus, app.setting().kind) {
        (Focus::List, _) if app.row == 0 => (
            vec![("Enter/Space", "change"), ("↑", "tabs"), ("p", "play")],
            esc,
        ),
        (Focus::List | Focus::Tabs, _) => (vec![("Enter/Space", "change"), ("p", "play")], esc),
        (Focus::Picker, Kind::Voice) => (
            vec![("Enter/Space", "choose"), ("p", "play")],
            ("Esc", "cancel"),
        ),
        (Focus::Picker, Kind::Number { .. }) => (
            vec![("←/→", "adjust"), ("Enter/Space", "save"), ("p", "play")],
            ("Esc", "cancel"),
        ),
        (Focus::Picker, Kind::Hours) if app.hours.is_none() => (
            vec![("↑/↓", "turn on"), ("Enter/Space", "save")],
            ("Esc", "cancel"),
        ),
        (Focus::Picker, Kind::Hours) => (
            vec![
                ("↑/↓", "adjust"),
                ("←/→", "switch"),
                ("⌫", "turn off"),
                ("Enter/Space", "save"),
            ],
            ("Esc", "cancel"),
        ),
        (Focus::SubTabs, _) => unreachable!("Focus::SubTabs is handled above"),
        (Focus::Agents, _) => unreachable!("Focus::Agents shows agent_list_hints instead"),
    };
    let mut hints = keys;
    if app.scoped() {
        hints.push(("⌫", "reset"));
    }
    hints.push(last);
    hint_line(&hints)
}

/// The Stats tab's own hints, from its content (`Focus::List`): `r` to
/// cycle the date range always, `↑/↓ to scroll` only on the Agents
/// sub-tab with more agents than fit, and `↑ to sub-tabs` only while
/// scrolled to the top, since further up is where ↑ takes it.
fn stats_hints(app: &App) -> Line<'static> {
    let mut hints = vec![("r", "cycle dates")];
    if app.stats_tab == stats::Tab::Agents && app.stats_data.agents.len() > 1 {
        hints.push(("↑/↓", "scroll"));
    }
    if app.stats_scroll == 0 {
        hints.push(("↑", "sub-tabs"));
    }
    hints.push(("Esc", "close"));
    hint_line(&hints)
}

/// The You tab's hints, from listen's mode: on its list Enter changes
/// the row and ←/→ cycle it, but for the Key row where the compositor
/// binds the key, `↑ tabs` from its top row; the key picker browses and
/// chooses.
fn listen_hints(app: &App) -> Line<'static> {
    match &app.listen.mode {
        listen_app::Mode::List => {
            let fixed = app.listen.row() == listen_app::Row::Key && !app.listen.own_key;
            let mut hints = if fixed {
                vec![]
            } else {
                vec![("Enter", "change"), ("←/→", "cycle")]
            };
            if app.listen.cursor == 0 {
                hints.push(("↑", "tabs"));
            }
            hints.push(("Esc", "close"));
            hint_line(&hints)
        }
        listen_app::Mode::Picker(_) => {
            hint_line(&[("↑/↓", "browse"), ("Enter", "choose"), ("Esc", "cancel")])
        }
    }
}

/// The Per agent tab's own list hints: `Enter to open` only when there is
/// an agent under the cursor to drill into, `↑ tabs` from its top row.
fn agent_list_hints(app: &App) -> Line<'static> {
    let mut hints = Vec::new();
    if !app.agents.is_empty() {
        hints.push(("Enter/Space", "open"));
    }
    if app.agent_row == 0 {
        hints.push(("↑", "tabs"));
    }
    hints.push(("Esc", "close"));
    hint_line(&hints)
}

/// Renders `hints` as Claude Code does: "Enter/Space to change · Esc to
/// close", all dim.
fn hint_line(hints: &[(&str, &str)]) -> Line<'static> {
    let text: Vec<String> = hints
        .iter()
        .map(|(key, word)| format!("{key} to {word}"))
        .collect();
    Line::from(Span::raw(text.join(" · ")).dim())
}

/// The Status tab: what a user checks when speech doesn't work, grouped
/// under small headings. Read-only.
fn status_view(frame: &mut Frame, app: &App, area: Rect, file: &str) {
    frame.render_widget(Paragraph::new(Text::from(status_lines(app, file))), area);
}

fn heading(name: &'static str) -> Line<'static> {
    Line::from(name).bold()
}

/// Every line the Status tab shows, in order.
fn status_lines(app: &App, file: &str) -> Vec<Line<'static>> {
    let mut lines = vec![heading("Daemon")];
    lines.extend(daemon_lines(app));
    lines.push(Line::default());
    lines.push(heading("Agents"));
    lines.extend(agent_lines(app));
    lines.push(Line::default());
    lines.push(heading("Config"));
    lines.extend(config_lines(app, file));
    lines.push(Line::default());
    lines.push(heading("Models"));
    lines.extend(model_lines(app));
    lines
}

/// A row indented under one of the Status tab's headings: `label` padded
/// to `width`, then `value`.
fn status_row(width: usize, label: &str, value: impl Into<String>) -> Line<'static> {
    Line::from(format!("  {label:<width$}{}", value.into()))
}

/// callbox running, with its pid and version, or starting, with what
/// speech is doing; or not, with the hint to start it, or what holds
/// speech's port instead. Then speech's `/health` state, the mute folded
/// in, when it answers; speech's failure, once it has failed; and
/// dictation, as the daemon has it.
fn daemon_lines(app: &App) -> Vec<Line<'static>> {
    let first = match &app.daemon {
        Some(daemon) if daemon.say.state == PartState::Starting => {
            ("Starting", daemon.say.detail.clone().unwrap_or_default())
        }
        Some(daemon) => (
            "Running",
            format!("pid {}, v{}", daemon.pid, daemon.version),
        ),
        None if app.health == status::Health::Held => (
            "Not running",
            format!("port {} is held by another service", common::port()),
        ),
        None => ("Not running", "callbox start".to_string()),
    };
    let mut rows = vec![first];
    if let status::Health::Reachable(info) = &app.health {
        rows.push(("State", state_word(info)));
    }
    let listen = match &app.daemon {
        Some(daemon) => {
            if daemon.say.state == PartState::Failed {
                rows.push(("speech", crate::status::part_word(&daemon.say)));
            }
            crate::status::listen_word(&daemon.listen)
        }
        None => "off".to_string(),
    };
    rows.push(("dictation", listen));
    // The values line up 3 past the daemon's word, "Starting" with
    // "Running".
    let word = if app.daemon.is_some() {
        "Running"
    } else {
        "Not running"
    };
    let width = word.len() + 3;
    rows.into_iter()
        .map(|(label, value)| status_row(width, label, value))
        .collect()
}

/// `/health`'s state, "muted" folded in when it is.
fn state_word(info: &status::Info) -> String {
    match mute_label(info) {
        Some(mute) => format!("{}, {}", info.state, mute.to_lowercase()),
        None => info.state.clone(),
    }
}

/// Each connected agent by name, voice and project directory if any; or
/// that none are connected, which is as true with the daemon down as
/// with it up and idle.
fn agent_lines(app: &App) -> Vec<Line<'static>> {
    let agents: &[status::AgentRow] = match &app.health {
        status::Health::Reachable(info) => &info.agents,
        status::Health::Unreachable | status::Health::Held => &[],
    };
    if agents.is_empty() {
        return vec![Line::from("  none connected")];
    }
    agents
        .iter()
        .map(|a| {
            let voice = voices::find(&a.voice)
                .map(|v| v.name.to_string())
                .unwrap_or_else(|| a.voice.clone());
            let project = a
                .project
                .as_deref()
                .map(|dir| format!(" in {dir}"))
                .unwrap_or_default();
            Line::from(format!("  {} — {voice}{project}", a.name))
        })
        .collect()
}

/// The config file and how many of the vocabulary's terms say how they
/// are pronounced, which are the ones speech uses: local to `callbox
/// config`, so shown whether or not the daemon is reachable.
fn config_lines(app: &App, file: &str) -> Vec<Line<'static>> {
    let width = "Vocabulary".len() + 2;
    let said = app.vocabulary.pronounced();
    vec![
        status_row(width, "File", file.to_string()),
        status_row(
            width,
            "Vocabulary",
            format!("{said} pronunciation{}", plural(said as u64)),
        ),
    ]
}

/// Whether each model the current voice needs is cached, from
/// `say::models`: works without the daemon. A pack fetched the first time
/// its language is spoken is not missing until then.
fn model_lines(app: &App) -> Vec<Line<'static>> {
    let rows = status::model_rows(app.saved.voice, app.cache_dir.as_deref());
    let width = rows.iter().map(|r| r.label.len()).max().unwrap_or(0) + 2;
    rows.into_iter()
        .map(|r| {
            let state = if r.present {
                "present"
            } else if r.when_spoken {
                "fetched when first spoken"
            } else {
                "missing"
            };
            status_row(width, &r.label, state)
        })
        .collect()
}

/// The Stats tab's own fixed rows: the sub-tab row, a blank, the range
/// row, a blank, then the current sub-tab's content, or the empty
/// state when nothing has ever been recorded.
fn stats_wanted(app: &App) -> u16 {
    4 + if app.stats_data.is_empty() {
        1
    } else {
        match app.stats_tab {
            stats::Tab::Overview => overview_wanted(&app.stats_overview),
            stats::Tab::Agents => agents_wanted(&app.stats_agents),
        }
    }
}

/// The Stats tab: the sub-tab row, the range row, then the current
/// sub-tab, or the empty state without a database to read yet.
fn stats_view(frame: &mut Frame, app: &App, area: Rect) {
    let [subtabs_area, _, range_area, _, content_area] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Min(0),
    ])
    .areas(area);
    frame.render_widget(Paragraph::new(sub_tab_bar(app)), subtabs_area);
    frame.render_widget(Paragraph::new(range_row(app)), range_area);
    if app.stats_data.is_empty() {
        frame.render_widget(
            Paragraph::new("Nothing yet: let an agent speak.").dim(),
            content_area,
        );
        return;
    }
    match app.stats_tab {
        stats::Tab::Overview => overview_view(frame, &app.stats_overview, content_area),
        stats::Tab::Agents => agents_render(frame, app, &app.stats_agents, content_area),
    }
}

/// Overview and Agents, the current one lit — filled only while the
/// sub-tab row itself has focus, same as the main tab bar.
fn sub_tab_bar(app: &App) -> Line<'static> {
    let tabs = [stats::Tab::Overview, stats::Tab::Agents].map(|tab| (tab.label(), tab));
    Line::from(tab_spans(tabs, app.stats_tab, app.focus == Focus::SubTabs))
}

/// All time · Last 7 days · Last 30 days, the current one lit; `r`
/// cycles it.
fn range_row(app: &App) -> Line<'static> {
    let mut spans = Vec::new();
    for (i, range) in stats::Range::ALL.into_iter().enumerate() {
        if i > 0 {
            spans.push(Span::raw(" · ").dim());
        }
        if range == app.stats_range {
            spans.push(Span::from(range.label()).light_blue().bold());
        } else {
            spans.push(Span::from(range.label()).dim());
        }
    }
    Line::from(spans)
}

/// The heatmap's fixed row count: a month-label row, 7 day rows, a
/// blank, and the legend. Independent of width, unlike how many of the
/// weeks it holds actually show.
const HEATMAP_LINES: u16 = 1 + 7 + 1 + 1;

/// How wide the day-of-week gutter is: a 3-letter label and a space.
const HEATMAP_GUTTER: u16 = 4;

const WEEKDAY_LABELS: [&str; 7] = ["Mon", "   ", "Wed", "   ", "Fri", "   ", "   "];

/// The Overview sub-tab's fixed row count at any width.
fn overview_wanted(overview: &stats::Overview) -> u16 {
    HEATMAP_LINES + 1 + figures_lines(overview).len() as u16
}

/// The heatmap, then two columns of figures.
fn overview_view(frame: &mut Frame, overview: &stats::Overview, area: Rect) {
    let mut lines = heatmap_lines(overview, area.width);
    lines.push(Line::default());
    lines.extend(figures_lines(overview));
    frame.render_widget(Paragraph::new(Text::from(lines)), area);
}

/// As many of `overview`'s weeks as fit `width`, up to a year: the
/// month-label row, the 7 day rows, a blank, then the legend.
fn heatmap_lines(overview: &stats::Overview, width: u16) -> Vec<Line<'static>> {
    let weeks = visible_weeks(&overview.weeks, width);
    let shades = logo::colours(4, 0.0);
    let mut lines = Vec::with_capacity(HEATMAP_LINES as usize);
    lines.push(month_label_line(weeks));
    for day in 0..7 {
        lines.push(heatmap_day_line(weeks, day, overview.heatmap_max, &shades));
    }
    lines.push(Line::default());
    lines.push(heatmap_legend(&shades));
    lines
}

/// The trailing weeks of `weeks` that fit a `width`-wide gutter and one
/// column per week.
fn visible_weeks(weeks: &[stats::Week], width: u16) -> &[stats::Week] {
    let capacity = width.saturating_sub(HEATMAP_GUTTER) as usize;
    let take = capacity.min(weeks.len());
    &weeks[weeks.len() - take..]
}

/// The month's short name over the first visible week that holds its
/// 1st, skipping one that would overlap the label before it.
fn month_label_line(weeks: &[stats::Week]) -> Line<'static> {
    let mut chars = vec![' '; HEATMAP_GUTTER as usize + weeks.len()];
    let mut placed_until: i64 = -1;
    for (i, week) in weeks.iter().enumerate() {
        let day: u32 = week.start[8..10].parse().unwrap_or(1);
        if day > 7 {
            continue;
        }
        let col = HEATMAP_GUTTER as usize + i;
        if (col as i64) < placed_until {
            continue;
        }
        let month: usize = week.start[5..7].parse().unwrap_or(1);
        let name = stats::MONTHS[(month.max(1) - 1) % 12];
        for (j, ch) in name.chars().enumerate() {
            if let Some(slot) = chars.get_mut(col + j) {
                *slot = ch;
            }
        }
        placed_until = (col + name.chars().count()) as i64;
    }
    Line::from(chars.into_iter().collect::<String>()).dim()
}

/// One weekday's row: its label (Mon, Wed or Fri; blank otherwise) then
/// a cell per visible week.
fn heatmap_day_line(
    weeks: &[stats::Week],
    day: usize,
    max: u64,
    shades: &[Color],
) -> Line<'static> {
    let mut spans = vec![Span::raw(format!("{} ", WEEKDAY_LABELS[day])).dim()];
    spans.extend(
        weeks
            .iter()
            .map(|week| heatmap_cell(week.days[day], max, shades)),
    );
    Line::from(spans)
}

/// A heatmap cell: blank for a day that has not happened yet, a dim dot
/// for one with nothing recorded, else a filled square in one of
/// `shades` (from `logo::colours`, the Aurora gradient's own stops).
fn heatmap_cell(value: Option<u64>, max: u64, shades: &[Color]) -> Span<'static> {
    match value {
        None => Span::raw(" "),
        Some(0) => Span::raw("·").dim(),
        Some(replies) => {
            let shade = stats::heatmap_shade(replies, max);
            Span::styled("■", Style::new().fg(shades[shade.saturating_sub(1)]))
        }
    }
}

/// "Less ▪ ▪ ▪ ▪ More", the squares in `shades`.
fn heatmap_legend(shades: &[Color]) -> Line<'static> {
    let mut spans = vec![Span::raw("Less ").dim()];
    for &shade in shades {
        spans.push(Span::styled("▪ ", Style::new().fg(shade)));
    }
    spans.push(Span::raw("More").dim());
    Line::from(spans)
}

/// `n` with the plural `s` unless it is exactly 1.
fn plural(n: u64) -> &'static str {
    if n == 1 { "" } else { "s" }
}

/// The Overview's two columns of figures, one row each: on the left what
/// the selected range holds, on the right what every day ever recorded
/// does. The left column is as wide as its longest row plus a 2-space gap,
/// so both columns line up.
fn figures_lines(overview: &stats::Overview) -> Vec<Line<'static>> {
    let chattiest = match &overview.chattiest_agent {
        Some((agent, share)) => format!("{agent} ({:.0}%)", share * 100.0),
        None => "—".to_string(),
    };
    let most_active = match &overview.most_active_day {
        Some((day, 1)) => format!("{} (1 reply)", stats::short_date(day)),
        Some((day, n)) => format!("{} ({n} replies)", stats::short_date(day)),
        None => "—".to_string(),
    };
    let left = [
        format!("Replies          {}", stats::format_count(overview.replies)),
        format!(
            "Listening        {}",
            stats::format_duration(overview.listening_ms)
        ),
        format!(
            "Characters       {}",
            stats::format_count(overview.characters)
        ),
        format!("Chattiest agent  {chattiest}"),
    ];
    let right = [
        format!(
            "Active days      {}/{}",
            overview.active_days, overview.days_since_first
        ),
        format!("Most active day  {most_active}"),
        format!(
            "Longest streak   {} day{}",
            overview.longest_streak,
            plural(overview.longest_streak)
        ),
        format!(
            "Current streak   {} day{}",
            overview.current_streak,
            plural(overview.current_streak)
        ),
    ];
    let width = left.iter().map(|l| l.chars().count()).max().unwrap_or(0) + 2;
    left.into_iter()
        .zip(right)
        .map(|(l, r)| Line::from(format!("{l:<width$}{r}")))
        .collect()
}

/// How tall the Agents sub-tab's chart is.
const AGENT_CHART_HEIGHT: u16 = 8;

/// The rows an agent's card takes: its 2 lines and a blank.
const AGENT_CARD_ROWS: u16 = 3;

/// The Agents sub-tab's fixed row count at any width: the chart, its
/// legend, a blank, then a card per agent.
fn agents_wanted(view: &stats::AgentsView) -> u16 {
    if view.summaries.is_empty() {
        return AGENT_CHART_HEIGHT + 2 + 1;
    }
    AGENT_CHART_HEIGHT + 2 + view.summaries.len() as u16 * AGENT_CARD_ROWS
}

/// The listening-per-day chart, its legend, then each agent's card,
/// scrolling with `app.stats_scroll` when there are more than fit. Each
/// agent's colour is its position among `view.summaries`' spread across
/// `logo::colours`, the same Aurora gradient the heatmap shades from.
fn agents_render(frame: &mut Frame, app: &App, view: &stats::AgentsView, area: Rect) {
    if view.summaries.is_empty() {
        frame.render_widget(Paragraph::new("No agents yet.").dim(), area);
        return;
    }
    let colours = logo::colours(view.summaries.len(), 0.0);
    let chart_height = AGENT_CHART_HEIGHT.min(area.height);
    let [chart_area, legend_area, _, cards_area] = Layout::vertical([
        Constraint::Length(chart_height),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Min(0),
    ])
    .areas(area);
    agent_chart(frame, view, &colours, chart_area);
    frame.render_widget(Paragraph::new(agents_legend(view, &colours)), legend_area);
    render_agent_cards(frame, app, view, &colours, cards_area);
}

/// One line per agent, coloured, feeding the chart below.
fn agent_chart(frame: &mut Frame, view: &stats::AgentsView, colours: &[Color], area: Rect) {
    let max_x = view
        .series
        .iter()
        .flat_map(|s| s.points.iter().map(|p| p.0))
        .fold(0.0_f64, f64::max);
    let max_y = view
        .series
        .iter()
        .flat_map(|s| s.points.iter().map(|p| p.1))
        .fold(0.0_f64, f64::max);
    let datasets: Vec<Dataset> = view
        .series
        .iter()
        .enumerate()
        .filter(|(_, s)| !s.points.is_empty())
        .map(|(i, s)| {
            Dataset::default()
                .data(&s.points)
                .graph_type(GraphType::Line)
                .style(Style::new().fg(colours[i]))
        })
        .collect();
    let chart = Chart::new(datasets)
        .x_axis(Axis::default().bounds([0.0, max_x.max(1.0)]))
        .y_axis(Axis::default().bounds([0.0, max_y.max(1.0)]))
        .legend_position(None);
    frame.render_widget(chart, area);
}

/// Each agent's name in its chart colour, a space apart.
fn agents_legend(view: &stats::AgentsView, colours: &[Color]) -> Line<'static> {
    let mut spans = Vec::new();
    for (i, summary) in view.summaries.iter().enumerate() {
        if i > 0 {
            spans.push(Span::raw("  "));
        }
        spans.push(Span::styled("■ ", Style::new().fg(colours[i])));
        spans.push(Span::raw(summary.agent.clone()));
    }
    Line::from(spans)
}

/// How many rows of cards fit `height`, the last needing no blank.
fn cards_that_fit(height: u16) -> usize {
    ((height + 1) / AGENT_CARD_ROWS) as usize
}

/// Each agent's card, its name and share over its dim reply line, one or
/// two columns wide; a dim "`<a>`-`<b>` of `<n>` agents
/// (↑/↓ to scroll)" line when more exist than fit.
fn render_agent_cards(
    frame: &mut Frame,
    app: &App,
    view: &stats::AgentsView,
    colours: &[Color],
    area: Rect,
) {
    let total = view.summaries.len();
    if total == 0 || area.height == 0 {
        return;
    }
    let columns: u16 = if area.width >= 60 && total > 1 { 2 } else { 1 };
    let rows_height = area.height.saturating_sub(1);
    let rows = cards_that_fit(rows_height).max(1);
    let start = app.stats_scroll.min(total.saturating_sub(1));
    let visible = (rows * columns as usize).min(total - start);
    let end = start + visible;

    let col_width = area.width / columns;
    for (i, summary) in view.summaries[start..end].iter().enumerate() {
        let col = i as u16 % columns;
        let row = i as u16 / columns;
        let y = area.y + row * AGENT_CARD_ROWS;
        if y >= area.y + area.height {
            continue;
        }
        let card_area = Rect {
            x: area.x + col * col_width,
            y,
            width: col_width,
            height: (AGENT_CARD_ROWS - 1).min(area.y + area.height - y),
        };
        frame.render_widget(
            Paragraph::new(agent_card_lines(summary, colours[start + i])),
            card_area,
        );
    }
    if total > visible {
        let hint = format!(
            "{}-{} of {total} agent{} (↑/↓ to scroll)",
            start + 1,
            end,
            plural(total as u64)
        );
        let hint_area = Rect {
            x: area.x,
            y: area.y + area.height - 1,
            width: area.width,
            height: 1,
        };
        frame.render_widget(Paragraph::new(hint).dim(), hint_area);
    }
}

/// One agent's card: its name and share, then a dim line, replies and
/// listening time.
fn agent_card_lines(summary: &stats::AgentSummary, colour: Color) -> Vec<Line<'static>> {
    vec![
        Line::from(vec![
            Span::styled(summary.agent.clone(), Style::new().fg(colour)),
            Span::raw(format!(" ({:.0}%)", summary.share * 100.0)).dim(),
        ]),
        Line::from(format!(
            "  Replies {} · Listening {}",
            stats::format_count(summary.replies),
            stats::format_duration(summary.listening_ms)
        ))
        .dim(),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::daemon::protocol::{DaemonStatus, PartState, PartStatus};
    use crate::tui::app::{Agent, Key, Project};
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::buffer::{Buffer, Cell};
    use ratatui::style::Modifier;
    use say::config::{Overrides, Settings};
    use say::settings::Os;
    use say::store;
    use say::voices::{self, Voice};

    const WEBSITE: &str = "~/code/website";

    /// A still, coloured logo: deterministic, so it never flakes a
    /// render test that doesn't care about it.
    fn logo() -> logo::State {
        logo::State::stub(true)
    }

    fn drawn(app: &App, width: u16, height: u16) -> Buffer {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal
            .draw(|frame| draw(frame, app, "~/.config/callbox/config.toml", &logo()))
            .unwrap();
        terminal.backend().buffer().clone()
    }

    /// The screen as text, one string per row.
    fn screen(app: &App, width: u16, height: u16) -> Vec<String> {
        let buffer = drawn(app, width, height);
        (0..height)
            .map(|y| (0..width).map(|x| buffer[(x, y)].symbol()).collect())
            .collect()
    }

    /// `screen`, each row without its trailing blanks.
    fn trimmed(app: &App, width: u16, height: u16) -> Vec<String> {
        screen(app, width, height)
            .into_iter()
            .map(|row| row.trim_end().to_string())
            .collect()
    }

    /// The column `text` starts at in `row`.
    fn column(row: &str, text: &str) -> usize {
        let at = row
            .find(text)
            .unwrap_or_else(|| panic!("{text:?} not in {row:?}"));
        row[..at].chars().count()
    }

    /// The cell `text` starts in, on the first row of a 100x30 screen
    /// holding `row`.
    fn cell(app: &App, row: &str, text: &str) -> Cell {
        let rows = screen(app, 100, 30);
        let y = row_with(&rows, row);
        let x = column(&rows[y], text);
        drawn(app, 100, 30)[(x as u16, y as u16)].clone()
    }

    /// Whether a tab's cell is drawn filled: its lit colour reversed, so
    /// the text takes the terminal's own background.
    fn filled(cell: &Cell) -> bool {
        cell.fg == Color::LightBlue && cell.modifier.contains(Modifier::REVERSED)
    }

    /// The modifiers of the first cell of `text` on a 100x30 screen.
    fn modifiers_of(app: &App, text: &str) -> Modifier {
        cell(app, text, text).modifier
    }

    /// The key hints as text.
    fn hints(app: &App) -> String {
        key_hints(app).to_string()
    }

    fn voice(id: &str) -> &'static Voice {
        voices::find(id).unwrap()
    }

    fn michael() -> Overrides {
        Overrides {
            voice: Some(voice("michael")),
            ..Overrides::default()
        }
    }

    /// The screen in `~/code/website`, whose entry sets `overrides`.
    fn project_app(overrides: Overrides) -> App {
        let project = Project {
            dir: WEBSITE.into(),
            overrides,
        };
        App::new(Settings::default(), Some(project), None)
    }

    /// As `project_app`, on the project's tab.
    fn project_tab(overrides: Overrides) -> App {
        let mut app = project_app(overrides);
        app.update(Key::Tab);
        app
    }

    /// `app` after `keys`.
    fn pressed(mut app: App, keys: &[Key]) -> App {
        for key in keys {
            app.update(*key);
        }
        app
    }

    /// The first row holding `text`.
    fn row_with(rows: &[String], text: &str) -> usize {
        rows.iter()
            .position(|r| r.contains(text))
            .unwrap_or_else(|| panic!("{text:?} is not on screen:\n{}", rows.join("\n")))
    }

    /// With a key of callbox's own on the You tab, as on a Mac, whatever
    /// system runs the tests.
    fn app() -> App {
        let mut app = App::new(Settings::default(), None, None);
        app.listen = listen::tui::app::App::keyed(&listen::config::Config::default(), true);
        app
    }

    #[test]
    fn the_screen_is_laid_out_like_agy_s() {
        let app = project_tab(Overrides::default());
        assert!(
            screen(&app, 100, 20)[0].ends_with(" ~/.config/callbox/config.toml"),
            "the file flush right"
        );
        let rows = trimmed(&app, 100, 20);
        assert!(
            rows[0].starts_with("callbox  "),
            "callbox on top: {:?}",
            rows[0]
        );
        assert!(
            rows[1].starts_with("Config  Agents  Project  Per agent  You  Status  "),
            "Config leads the tabs: {:?}",
            rows[1]
        );
        assert_eq!(
            rows[2..11],
            [
                "",
                "  > Voice         default (Charles)",
                "",
                "",
                "",
                "  The voice that speaks agents' replies, in every language.",
                "  Only for agents working in ~/code/website.",
                "",
                "  Enter/Space to change · ↑ to tabs · p to play · ⌫ to reset · Esc to close",
            ],
            "no volume or quiet hours row, but their room kept"
        );
        assert!(rows[11..].iter().all(String::is_empty), "{rows:#?}");
        assert!(modifiers_of(&app, "callbox").contains(Modifier::BOLD));
        assert!(modifiers_of(&app, "Config").contains(Modifier::BOLD));
        assert!(modifiers_of(&app, "~/.config/callbox/config.toml").contains(Modifier::DIM));
    }

    #[test]
    fn without_a_project_the_tab_bar_and_list_sit_under_the_title() {
        let rows = trimmed(&app(), 100, 20);
        assert!(
            rows[0].starts_with("callbox ") && rows[0].ends_with(" ~/.config/callbox/config.toml"),
            "{:?}",
            rows[0]
        );
        assert!(
            rows[1].starts_with("Config  Agents  Per agent  You  Status  "),
            "{:?}",
            rows[1]
        );
        assert_eq!(
            rows[2..10],
            [
                "",
                "  > Voice         Charles",
                "    Volume        0.8",
                "    Quiet hours   off",
                "",
                "  The voice that speaks agents' replies, in every language.",
                "",
                "  Enter/Space to change · ↑ to tabs · p to play · Esc to close",
            ]
        );
        assert!(rows[10..].iter().all(String::is_empty), "{rows:#?}");
    }

    #[test]
    fn a_short_terminal_drops_blank_rows_before_content() {
        let rows = screen(&app(), 100, 5);
        for (row, text) in rows.iter().zip([
            "Config",
            "  > Voice         Charles",
            "    Volume        0.8",
            "    Quiet hours   off",
            "  Enter/Space to change",
        ]) {
            assert!(row.starts_with(text), "{text:?} in {rows:#?}");
        }
        let rows = screen(&app(), 100, 4);
        assert!(
            rows[0].starts_with("  > Voice"),
            "the list first: {rows:#?}"
        );
        assert!(rows[3].starts_with("  Enter/Space to change"), "{rows:#?}");

        // The picker keeps its title and five voices.
        let app = pressed(project_tab(michael()), &[Key::Enter]);
        let rows = trimmed(&app, 100, 14);
        assert!(
            rows[1].starts_with("Config  Agents  Project  Per agent  You  Status"),
            "{rows:#?}"
        );
        let title = row_with(&rows, "Voice for ~/code/website");
        let help = row_with(&rows, "The voice that speaks");
        assert_eq!(help - title, 2 + 5 + 1, "{rows:#?}");
        assert!(rows[13].contains("Esc to cancel"), "{rows:#?}");
    }

    #[test]
    fn the_list_shows_each_setting_with_its_value() {
        let rows = screen(&app(), 100, 20);
        let voice = row_with(&rows, "> Voice");
        let volume = row_with(&rows, "  Volume");
        assert_eq!(volume, voice + 1);
        assert_eq!(
            rows[voice].trim_end(),
            "  > Voice         Charles",
            "the name alone"
        );
        assert_eq!(rows[volume].trim_end(), "    Volume        0.8");
        assert_eq!(
            column(&rows[voice], "Charles"),
            column(&rows[volume], "0.8"),
            "values line up"
        );
        let help = row_with(&rows, "  The voice that speaks agents' replies");
        assert_eq!(help, volume + 3, "the help follows the list");
        row_with(&rows, "~/.config/callbox/config.toml");
        row_with(&rows, "Esc to close");
        for gone in ["charles", "English", "callbox config", "│", "┌"] {
            assert!(!rows.iter().any(|r| r.contains(gone)), "{gone:?}");
        }
    }

    #[test]
    fn the_title_stays_visible_in_a_narrow_header() {
        for app in [app(), project_app(michael())] {
            let rows = screen(&app, 30, 30);
            assert!(rows[0].starts_with("callbox"), "{:?}", rows[0]);
        }
    }

    #[test]
    fn the_cursor_row_is_blue_from_its_mark_to_its_value() {
        let app = app();
        for text in ["> ", "Voice", "Charles"] {
            let cell = cell(&app, "> Voice", text);
            assert_eq!(cell.fg, Color::Blue, "{text}");
            assert_eq!(cell.bg, Color::Reset, "{text}: no fill");
            assert!(!cell.modifier.contains(Modifier::REVERSED), "{text}");
        }
        assert_eq!(
            cell(&app, "Volume", "Volume").fg,
            Color::Reset,
            "other rows keep the terminal's colour"
        );
    }

    #[test]
    fn enter_opens_the_picker_in_place_of_the_list() {
        let app = pressed(app(), &[Key::Enter]);
        let rows = screen(&app, 100, 20);
        let title = row_with(&rows, "  Voice");
        assert_eq!(rows[title].trim(), "Voice");
        let heading = row_with(&rows, "English");
        assert_eq!(rows[heading].trim(), "English", "the language alone");
        assert!(heading > title, "{rows:?}");
        assert!(!rows.iter().any(|r| r.contains("Volume")), "no list");
        row_with(&rows, "  The voice that speaks agents' replies");

        let rows = screen(&pressed(app, &[Key::Esc]), 100, 20);
        row_with(&rows, "Volume");
    }

    #[test]
    fn the_voice_picker_heads_each_language_by_its_name_alone() {
        let app = pressed(app(), &[Key::Enter]);
        let headings: Vec<String> = voice_rows(&app)
            .0
            .iter()
            .map(Line::to_string)
            .filter(|row| !row.starts_with(' '))
            .collect();
        assert_eq!(
            headings,
            [
                "English",
                "French",
                "German",
                "Spanish",
                "Portuguese",
                "Italian",
                "Dutch"
            ]
        );
    }

    #[test]
    fn the_picker_heads_the_user_s_voices_your_voices() {
        let mut app = pressed(app(), &[Key::Enter]);
        // One of the user's, leaked as `voices::scan` leaks one, but kept
        // to this app, so no other test's picker has it.
        let me: &'static Voice = Box::leak(Box::new(Voice {
            id: "picker-me",
            name: "Picker-me",
            language: None,
            gender: None,
            origin: "yours",
            license: "yours",
        }));
        app.voices.push(me);
        let rows = voice_rows(&app).0;
        let [.., heading, last] = &rows[..] else {
            panic!("{rows:?}")
        };
        assert_eq!(heading.to_string(), voices::OWN_HEADING);
        assert!(heading.style.add_modifier.contains(Modifier::BOLD));
        assert_eq!(last.to_string().trim_end(), "  Picker-me", "no gender");
    }

    #[test]
    fn voices_read_by_name_with_their_gender_dim_beside() {
        let app = pressed(app(), &[Key::Enter]);
        let rows = screen(&app, 100, 30);
        let vera_row = row_with(&rows, "Vera");
        let paul_row = row_with(&rows, "Paul");
        assert!(rows[vera_row].contains("female"), "{:?}", rows[vera_row]);
        assert!(rows[paul_row].contains("male"), "{:?}", rows[paul_row]);
        assert_eq!(
            column(&rows[vera_row], "female"),
            column(&rows[paul_row], "male"),
            "genders line up"
        );
        assert!(modifiers_of(&app, "female").contains(Modifier::DIM));
        assert!(!modifiers_of(&app, "Vera").contains(Modifier::DIM));
    }

    #[test]
    fn only_the_cursor_row_shows_its_id() {
        let mut app = pressed(app(), &[Key::Enter]);
        let rows = screen(&app, 100, 30);
        assert!(
            rows[row_with(&rows, "Charles *")].contains("charles"),
            "the cursor's own row"
        );
        assert!(!rows.iter().any(|r| r.contains("vera")), "not another row");

        app.voice_row = app.voices.iter().position(|v| v.id == "vera").unwrap();
        let rows = screen(&app, 100, 30);
        assert!(
            rows[row_with(&rows, "Vera")].contains("vera"),
            "now the cursor's row"
        );
        assert!(
            !rows.iter().any(|r| r.contains("charles")),
            "Charles's is gone"
        );
        assert!(modifiers_of(&app, "vera").contains(Modifier::DIM));
    }

    #[test]
    fn the_voice_cursor_row_is_blue_with_its_id_still_dim() {
        let app = pressed(app(), &[Key::Enter]);
        for text in ["> ", "Charles *", "charles"] {
            let cell = cell(&app, "charles", text);
            assert_eq!(cell.fg, Color::Blue, "{text}");
            assert_eq!(cell.bg, Color::Reset, "{text}: no fill");
            assert!(!cell.modifier.contains(Modifier::REVERSED), "{text}");
        }
        assert!(
            cell(&app, "charles", "charles")
                .modifier
                .contains(Modifier::DIM)
        );
        assert_eq!(cell(&app, "Vera", "Vera").fg, Color::Reset);
    }

    #[test]
    fn the_picker_names_the_project_on_its_tab() {
        let rows = screen(&pressed(project_tab(michael()), &[Key::Enter]), 100, 20);
        row_with(&rows, "  Voice for ~/code/website");
        let rows = screen(&pressed(project_app(michael()), &[Key::Enter]), 100, 20);
        assert_eq!(rows[row_with(&rows, "  Voice")].trim(), "Voice");
    }

    #[test]
    fn the_voice_cursor_stays_in_view() {
        let mut app = pressed(app(), &[Key::Enter]);
        app.voice_row = app.voices.len() - 1;
        let rows = screen(&app, 100, 15);
        row_with(&rows, "daan");
        row_with(&rows, "Enter/Space to choose");
    }

    #[test]
    fn the_voice_cursor_stays_centred_past_the_first_page() {
        let mut app = pressed(app(), &[Key::Enter]);
        app.voice_row = app.voices.iter().position(|v| v.id == "michael").unwrap();
        let rows = screen(&app, 100, 15);
        let selected = row_with(&rows, "michael");
        row_with(&rows[..selected], "Mary");
        row_with(&rows[selected + 1..], "Paul");
    }

    #[test]
    fn the_volume_picker_shows_the_value() {
        let app = App::new(
            Settings {
                volume: 0.55,
                ..Settings::default()
            },
            None,
            None,
        );
        let rows = screen(&app, 100, 20);
        row_with(&rows, "Volume        0.55");
        let rows = screen(&pressed(app, &[Key::Down, Key::Enter]), 100, 20);
        let title = row_with(&rows, "  Volume");
        assert_eq!(rows[title].trim(), "Volume");
        assert!(rows[title + 2].contains("0.55"), "{rows:?}");
        assert!(!rows.iter().any(|r| r.contains("Voice")), "no list");
        assert!(!rows.iter().any(|r| r.contains('…')), "no range: {rows:?}");
    }

    #[test]
    fn quiet_hours_show_in_the_list_and_their_picker() {
        let rows = screen(&app(), 100, 20);
        row_with(&rows, "Quiet hours   off");
        let night = Settings {
            quiet_hours: say::mute::hours("22:00-07:00").unwrap(),
            ..Settings::default()
        };
        let app = App::new(night, None, None);
        let rows = screen(&app, 100, 20);
        row_with(&rows, "Quiet hours   22:00-07:00");

        let mut app = pressed(app, &[Key::Down, Key::Down, Key::Enter]);
        let rows = screen(&app, 100, 20);
        let title = row_with(&rows, "  Quiet hours");
        assert_eq!(rows[title].trim(), "Quiet hours");
        assert_eq!(rows[title + 2].trim(), "22:00 to 07:00");
        let lit = |app: &App, time: &str| cell(app, " to ", time).fg == Color::Blue;
        assert!(lit(&app, "22:00") && !lit(&app, "07:00"), "on the start");
        assert_eq!(
            hints(&app),
            "↑/↓ to adjust · ←/→ to switch · ⌫ to turn off · Enter/Space to save · Esc to cancel"
        );
        app.update(Key::Right);
        assert!(!lit(&app, "22:00") && lit(&app, "07:00"), "on the end");
        app.update(Key::Up);
        let rows = screen(&app, 100, 20);
        assert_eq!(rows[title + 2].trim(), "22:00 to 07:15", "unsaved");
        app.update(Key::Backspace);
        let rows = screen(&app, 100, 20);
        assert_eq!(rows[title + 2].trim(), "off");
        assert_eq!(
            hints(&app),
            "↑/↓ to turn on · Enter/Space to save · Esc to cancel"
        );
    }

    #[test]
    fn the_volume_slider_fills_up_to_the_value() {
        let slider = |volume| {
            let app = App::new(
                Settings {
                    volume,
                    ..Settings::default()
                },
                None,
                None,
            );
            let rows = screen(&pressed(app, &[Key::Down, Key::Enter]), 100, 20);
            rows[row_with(&rows, "  Volume") + 2].clone()
        };
        let (low, mid, high) = (slider(0.1), slider(0.55), slider(1.0));
        assert!(!low.contains('━') && low.contains('─'), "{low:?}");
        assert!(mid.contains('━') && mid.contains('─'), "{mid:?}");
        assert!(high.contains('━') && !high.contains('─'), "{high:?}");
    }

    #[test]
    fn the_slider_shows_its_unsaved_value() {
        let gauge = |app: App| {
            let rows = screen(&pressed(app, &[Key::Down, Key::Enter, Key::Right]), 100, 20);
            rows[row_with(&rows, "  Volume") + 2].clone()
        };
        let moved = gauge(app());
        assert!(moved.contains("0.85"), "{moved:?}");
    }

    #[test]
    fn the_status_shows_under_the_hints() {
        let app = App::new(
            Settings::default(),
            None,
            Some("previews off: callbox is not running".into()),
        );
        let rows = trimmed(&app, 100, 30);
        let hints = row_with(&rows, "Esc to close");
        assert_eq!(rows[hints + 1], "  previews off: callbox is not running");
    }

    #[test]
    fn the_current_tab_is_lit_and_filled_once_the_tab_bar_has_focus() {
        let mut app = project_app(michael());
        let rows = trimmed(&app, 100, 30);
        assert!(
            rows[1].starts_with("Config  Agents  Project  Per agent  You  Status"),
            "{:?}",
            rows[1]
        );
        assert!(!rows.iter().any(|r| r.contains(WEBSITE)), "not on this tab");
        let tab = |app: &App, name| cell(app, "Agents  Project  Per agent  You  Status", name);
        assert_eq!(tab(&app, "Agents").fg, Color::LightBlue, "lit");
        assert_eq!(tab(&app, "Agents").bg, Color::Reset, "not filled");
        assert_eq!(tab(&app, "Project").fg, Color::Reset);
        app.update(Key::Tab);
        assert_eq!(tab(&app, "Agents").fg, Color::Reset);
        assert_eq!(tab(&app, "Project").fg, Color::LightBlue);

        app.update(Key::Up);
        assert_eq!(app.focus, Focus::Tabs);
        assert!(filled(&tab(&app, "Project")), "filled");
        assert_eq!(tab(&app, "Agents").bg, Color::Reset);
        app.update(Key::Right);
        app.update(Key::Right);
        assert!(filled(&tab(&app, "You")));
        app.update(Key::Right);
        assert!(filled(&tab(&app, "Status")));
    }

    #[test]
    fn without_a_project_the_tab_bar_still_shows_default_and_status() {
        let app = app();
        let rows = screen(&app, 100, 30);
        assert!(rows.iter().any(|r| r.contains("Agents")));
        assert!(rows.iter().any(|r| r.contains("Status")));
        assert!(!rows.iter().any(|r| r.contains("Project")));
        assert_eq!(
            hints(&app),
            "Enter/Space to change · ↑ to tabs · p to play · Esc to close"
        );
    }

    #[test]
    fn project_rows_its_entry_leaves_out_read_default() {
        let app = project_tab(Overrides::default());
        let rows = screen(&app, 100, 30);
        row_with(&rows, "Voice         default (Charles)");
        let under = cell(&app, "> Voice", "default (Charles)");
        assert_eq!(under.fg, Color::Blue, "under the cursor");
        assert!(under.modifier.contains(Modifier::DIM), "and still dim");

        let app = project_tab(michael());
        let rows = screen(&app, 100, 30);
        assert_eq!(
            rows[row_with(&rows, "> Voice")].trim_end(),
            "  > Voice         Michael"
        );
        assert!(!modifiers_of(&app, "Michael").contains(Modifier::DIM));
        for gone in ["(overridden)", "michael", "English"] {
            assert!(!rows.iter().any(|r| r.contains(gone)), "{gone}");
        }
    }

    #[test]
    fn the_default_tab_shows_the_default_settings_beside_a_project() {
        let rows = screen(&project_app(michael()), 100, 30);
        row_with(&rows, "Voice         Charles");
        row_with(&rows, "Volume        0.8");
        for gone in ["default (", "(overridden)", "Only for agents", "English"] {
            assert!(!rows.iter().any(|r| r.contains(gone)), "{gone}");
        }
    }

    #[test]
    fn a_project_row_s_help_names_its_directory_on_the_line_after() {
        let rows = trimmed(&project_tab(michael()), 100, 30);
        let help = row_with(
            &rows,
            "  The voice that speaks agents' replies, in every language.",
        );
        assert_eq!(
            rows[help + 1],
            "  Only for agents working in ~/code/website."
        );
    }

    #[test]
    fn switching_tabs_keeps_the_rows_where_they_are() {
        let mut app = project_app(michael());
        let before = screen(&app, 100, 30);
        app.update(Key::Tab);
        let after = screen(&app, 100, 30);
        for text in ["> Voice", "Esc to close"] {
            assert_eq!(row_with(&before, text), row_with(&after, text), "{text}");
        }
    }

    #[test]
    fn the_project_voice_picker_marks_its_voice_and_the_default() {
        let rows = screen(&pressed(project_tab(michael()), &[Key::Enter]), 100, 40);
        let michael = &rows[row_with(&rows, "Michael *")];
        assert!(
            michael.contains("michael"),
            "the cursor's own id: {michael:?}"
        );
        let default = &rows[row_with(&rows, "Charles")];
        assert!(default.contains("default"), "{default:?}");
        assert!(!default.contains("charles"), "not the cursor: {default:?}");
        assert!(!default.contains('*'), "{default:?}");
        assert!(!rows.iter().any(|r| r.contains("yours")));

        let app = pressed(project_tab(Overrides::default()), &[Key::Enter]);
        let rows = screen(&app, 100, 40);
        let default = &rows[row_with(&rows, "Charles")];
        assert!(default.contains("charles"), "now the cursor: {default:?}");
        assert!(default.contains("default"), "{default:?}");
        assert!(
            cell(&app, "charles", "default")
                .modifier
                .contains(Modifier::DIM)
        );
        assert!(
            !rows.iter().any(|r| r.contains(" *")),
            "the entry sets none"
        );
    }

    /// The default tab over `saved` on `os`, with the picker for the row
    /// `key` names open.
    fn picker_for_on(os: Os, saved: Settings, key: &str) -> App {
        let mut app = App::new(saved, None, None).on(os);
        while app.setting().key != key {
            app.update(Key::Down);
        }
        pressed(app, &[Key::Enter])
    }

    #[test]
    fn volume_s_help_speaks_of_a_mac_only_on_one() {
        let help = |os| {
            let rows = trimmed(&picker_for_on(os, Settings::default(), "volume"), 100, 30);
            rows[row_with(&rows, "How loud the voice speaks")].clone()
        };
        assert_eq!(
            help(Os::Mac),
            "  How loud the voice speaks, under your Mac's own volume."
        );
        for os in [Os::Linux, Os::Windows] {
            assert_eq!(
                help(os),
                "  How loud the voice speaks, under your computer's own volume.",
                "{os:?}"
            );
        }
    }

    #[test]
    fn the_project_tab_lists_no_volume_row() {
        let rows = screen(&project_tab(michael()), 100, 30);
        assert!(!rows.iter().any(|r| r.contains("Volume")), "{rows:#?}");
        let rows = screen(&project_app(michael()), 100, 30);
        row_with(&rows, "Volume        0.8");
    }

    #[test]
    fn key_hints_follow_the_list_and_the_picker() {
        let mut app = project_app(michael());
        assert_eq!(
            hints(&app),
            "Enter/Space to change · ↑ to tabs · p to play · Esc to close",
            "the list's first row"
        );
        app.update(Key::Enter);
        assert_eq!(
            hints(&app),
            "Enter/Space to choose · p to play · Esc to cancel"
        );
        app.update(Key::Esc);
        app.update(Key::Down);
        app.update(Key::Enter);
        assert_eq!(
            hints(&app),
            "←/→ to adjust · Enter/Space to save · p to play · Esc to cancel"
        );
        app.update(Key::Tab);
        assert_eq!(
            hints(&app),
            "Enter/Space to change · ↑ to tabs · p to play · ⌫ to reset · Esc to close",
            "on the project's one row"
        );
        app.update(Key::Enter);
        assert_eq!(
            hints(&app),
            "Enter/Space to choose · p to play · ⌫ to reset · Esc to cancel"
        );
    }

    #[test]
    fn hints_read_as_claude_code_s_all_dim() {
        let app = project_tab(michael());
        assert_eq!(
            hints(&app),
            "Enter/Space to change · ↑ to tabs · p to play · ⌫ to reset · Esc to close",
            "on the project tab's first row"
        );
        for text in ["Enter/Space", "to change", "·", "Esc"] {
            let cell = cell(&app, "Esc to close", text);
            assert_eq!(cell.fg, Color::Reset, "{text}");
            assert!(cell.modifier.contains(Modifier::DIM), "{text}");
        }
    }

    #[test]
    fn one_column_at_any_width() {
        let rows = screen(&app(), 40, 20);
        let voice = &rows[row_with(&rows, "> Voice")];
        assert!(voice.contains("Charles"), "{voice:?}");
        let rows = screen(&pressed(app(), &[Key::Enter]), 40, 20);
        let charles = &rows[row_with(&rows, "Charles *")];
        assert!(charles.contains("charles"), "{charles:?}");
    }

    #[test]
    fn a_tiny_terminal_does_not_panic() {
        // The list and each picker, on either tab, with a status.
        let open = |make: fn() -> App| {
            [
                make(),
                pressed(make(), &[Key::Enter]),
                pressed(make(), &[Key::Down, Key::Enter]),
                pressed(make(), &[Key::Down, Key::Down, Key::Enter]),
            ]
        };
        let with_status = || {
            let mut app = project_tab(michael());
            app.status = Some("previews off: callbox is not running".into());
            app
        };
        let statuses = || [status_tab(), pressed(status_tab(), &[Key::Up])];
        let stats_screens = || {
            [
                stats_app(stats::Data::default()),
                stats_app(stats_data()),
                {
                    let mut app = stats_app(stats_data());
                    app.stats_tab = stats::Tab::Agents;
                    app
                },
            ]
        };
        let listens = || {
            [
                listen_tab(),
                pressed(listen_tab(), &[Key::Up]),
                pressed(listen_tab(), &[Key::Enter]),
                pressed(
                    listen_tab(),
                    &[Key::Down, Key::Down, Key::Down, Key::Down, Key::Enter],
                ),
            ]
        };
        let screens = || {
            open(app)
                .into_iter()
                .chain(open(|| project_tab(michael())))
                .chain(open(with_status))
                .chain(statuses())
                .chain(listens())
                .chain(stats_screens())
        };
        for (width, height) in [
            (1, 1),
            (2, 2),
            (20, 5),
            (40, 8),
            (60, 3),
            (100, 4),
            (200, 2),
            (3, 40),
        ] {
            for app in screens() {
                screen(&app, width, height);
            }
        }
    }

    /// The Agents tab, having pressed Up from the list's first row.
    fn tabs_focused() -> App {
        let mut app = app();
        app.update(Key::Up);
        app
    }

    #[test]
    fn on_the_tab_bar_the_list_shows_no_cursor_and_the_current_tab_stays_filled() {
        let focused = tabs_focused();
        assert_eq!(focused.focus, Focus::Tabs);
        let rows = screen(&focused, 100, 30);
        assert!(
            !rows.iter().any(|r| r.contains("> Voice")),
            "no list cursor while the tab bar has focus: {rows:#?}"
        );
        row_with(&rows, "Voice"); // the row is still there, just unmarked
        let tab = |app: &App, name| cell(app, "Agents  Per agent  You  Status", name);
        assert!(
            filled(&tab(&focused, "Agents")),
            "the current tab is filled the same either way"
        );
    }

    #[test]
    fn the_tab_bar_s_own_hints_read_switch_return_close() {
        assert_eq!(
            hints(&tabs_focused()),
            "←/→/Tab to switch · ↓ to return · Esc to close"
        );
    }

    /// The cursor column stays reserved when focus moves to the tab bar
    /// and back, on the Say and Project lists.
    #[test]
    fn the_cursor_column_stays_put_when_the_tab_bar_takes_and_loses_focus() {
        let column_of = |app: &App, text: &str| {
            let rows = trimmed(app, 100, 30);
            column(&rows[row_with(&rows, text)], text)
        };
        for (mut app, anchor) in [(app(), "Voice"), (project_tab(michael()), "Voice")] {
            let before = column_of(&app, anchor);
            app.update(Key::Up);
            assert_eq!(app.focus, Focus::Tabs, "{anchor}: up should reach the tabs");
            let during = column_of(&app, anchor);
            assert_eq!(
                before, during,
                "{anchor}: shifted when the tab bar gained focus"
            );
            app.update(Key::Down);
            let after = column_of(&app, anchor);
            assert_eq!(
                before, after,
                "{anchor}: shifted when the tab bar lost focus"
            );
        }
    }

    #[test]
    fn tab_from_the_tab_bar_still_switches_and_leaves_the_tab_bar() {
        let mut focused = tabs_focused();
        focused.update(Key::Tab);
        assert_eq!(focused.tab, Tab::PerAgent, "the next tab, no project here");
        let rows = screen(&focused, 100, 30);
        row_with(&rows, "agents appear here once they connect");
        assert!(!hints(&focused).contains("switch"), "back to the list");
    }

    fn reachable(muted: bool, unmute_in_secs: Option<u64>) -> status::Health {
        status::Health::Reachable(status::Info {
            pid: 4242,
            version: "9.9.9".into(),
            state: "idle".into(),
            muted,
            unmute_in_secs,
            unmute_at: None,
            quiet_hours: false,
            agents: vec![],
        })
    }

    fn status_tab() -> App {
        let mut app = app();
        while app.tab != Tab::Status {
            app.update(Key::Tab);
        }
        app
    }

    /// The Agents tab's app, moved onto the You tab, listen's status
    /// gathered: no daemon, a vocabulary of two terms, the model there.
    fn listen_tab() -> App {
        let mut app = app();
        while app.tab != Tab::You {
            app.update(Key::Tab);
        }
        app.polled_listen(listen::tui::status::Status {
            daemon: None,
            config_file: "~/.config/callbox/config.toml".into(),
            vocabulary_file: "~/.config/callbox/vocabulary.txt".into(),
            terms: 2,
            models: vec![("Core ML", true)],
        });
        app
    }

    /// listen's rows and status sit in the body, under callbox's title and
    /// tab bar and over its hints, with listen's own hint beside each row.
    #[test]
    fn the_listen_tab_draws_listen_s_rows_inside_the_frame() {
        let app = listen_tab();
        let rows = trimmed(&app, 100, 30);
        assert!(
            rows[0].starts_with("callbox ") && rows[0].ends_with(" ~/.config/callbox/config.toml"),
            "{:?}",
            rows[0]
        );
        assert!(
            rows[1].starts_with("Config  Agents  Per agent  You  Status  Stats"),
            "{:?}",
            rows[1]
        );
        let mut listen = vec![
            "  > Key         Right Command         tap or hold to dictate",
            "    Sounds      on                    a sound as dictation starts and stops",
            "    Background  50%                   of your volume, for other sound while you dictate",
            "    History     on                    keeps the last 10 for callbox history; off forgets them",
        ];
        // Where dictations are heard again, a row for it before History.
        if listen::fix::offered(common::Os::HERE) {
            listen.insert(
                3,
                "    Fix         on                    mistakes when you let go, hearing it all again",
            );
        }
        // Where the language picks the model, a row for it after Key.
        if listen::config::Language::offered(common::Os::HERE) {
            listen.insert(1, "    Language    English               English only");
        }
        assert_eq!(rows[3..3 + listen.len()], listen);
        // The heading, not the tab of the same name.
        let status = rows.iter().position(|r| r == "  Status").unwrap();
        assert_eq!(rows[status + 1], "  Daemon      not running");
        assert_eq!(
            rows[status + 2],
            "  Config      ~/.config/callbox/config.toml"
        );
        assert_eq!(
            rows[status + 3],
            "  Vocabulary  ~/.config/callbox/vocabulary.txt (2 terms)"
        );
        assert_eq!(rows[status + 4], "  Models      Core ML: present");
        assert_eq!(
            hints(&app),
            "Enter to change · ←/→ to cycle · ↑ to tabs · Esc to close"
        );
        assert!(rows.iter().any(|r| r.contains("Esc to close")), "{rows:#?}");
    }

    #[test]
    fn where_the_compositor_binds_the_key_the_key_row_offers_no_change() {
        let mut app = listen_tab();
        app.listen = listen::tui::app::App::keyed(&listen::config::Config::default(), false);
        assert_eq!(hints(&app), "↑ to tabs · Esc to close");
        let app = pressed(app, &[Key::Down]);
        assert_eq!(hints(&app), "Enter to change · ←/→ to cycle · Esc to close");
    }

    #[test]
    fn listen_s_hints_follow_its_mode() {
        let app = pressed(listen_tab(), &[Key::Down]);
        assert_eq!(hints(&app), "Enter to change · ←/→ to cycle · Esc to close");
        let app = pressed(listen_tab(), &[Key::Enter]);
        assert_eq!(
            hints(&app),
            "↑/↓ to browse · Enter to choose · Esc to cancel"
        );
        let rows = screen(&app, 100, 30);
        for key in ["Right Option", "Right Shift", "F19"] {
            row_with(&rows, key);
        }
        let app = pressed(listen_tab(), &[Key::Up]);
        assert_eq!(
            hints(&app),
            "←/→/Tab to switch · ↓ to return · Esc to close"
        );
    }

    /// A part in `state`, with `detail` if any.
    fn part(state: PartState, detail: Option<&str>) -> PartStatus {
        PartStatus {
            state,
            detail: detail.map(str::to_string),
            ..PartStatus::default()
        }
    }

    /// The daemon answering on its socket, with `say` and `listen`.
    fn answering(say: PartStatus, listen: PartStatus) -> Option<DaemonStatus> {
        Some(DaemonStatus {
            version: "0.1.0".into(),
            pid: 4242,
            say,
            listen,
            grants: None,
        })
    }

    /// The Status tab's Daemon section, without the heading.
    fn daemon_rows(app: &App) -> Vec<String> {
        let rows = trimmed(app, 100, 30);
        let daemon = row_with(&rows, "Daemon");
        let end = rows[daemon..].iter().position(String::is_empty).unwrap();
        rows[daemon + 1..daemon + end].to_vec()
    }

    #[test]
    fn the_status_tab_reads_not_running_without_a_daemon() {
        let rows = trimmed(&status_tab(), 100, 30);
        assert_eq!(
            rows[2..23],
            [
                "",
                "  Daemon",
                "    Not running   callbox start",
                "    dictation     off",
                "",
                "  Agents",
                "    none connected",
                "",
                "  Config",
                "    File        ~/.config/callbox/config.toml",
                "    Vocabulary  0 pronunciations",
                "",
                "  Models",
                "    Pocket TTS, English     missing",
                "    Pocket TTS, French      fetched when first spoken",
                "    Pocket TTS, German      fetched when first spoken",
                "    Pocket TTS, Spanish     fetched when first spoken",
                "    Pocket TTS, Portuguese  fetched when first spoken",
                "    Pocket TTS, Italian     fetched when first spoken",
                "    Pocket TTS, Dutch       fetched when first spoken",
                "    Voice (Charles)         missing",
            ]
        );
    }

    /// Another service on the port, a PSST: not say, and named as what
    /// `callbox start` would be refused over.
    #[test]
    fn the_status_tab_says_who_holds_the_port() {
        let mut app = status_tab();
        app.polled_health(status::Health::Held);
        assert_eq!(
            daemon_rows(&app),
            [
                format!(
                    "    Not running   port {} is held by another service",
                    common::port()
                ),
                "    dictation     off".to_string(),
            ]
        );
        row_with(&trimmed(&app, 100, 30), "none connected");
    }

    /// A say on the port with no daemon on the socket, such as a `callbox
    /// run say --serve-only`: its state, though callbox is not running.
    #[test]
    fn the_status_tab_reads_say_s_state_outside_callbox() {
        let mut app = status_tab();
        app.polled_health(reachable(false, None));
        assert_eq!(
            daemon_rows(&app),
            [
                "    Not running   callbox start",
                "    State         idle",
                "    dictation     off",
            ]
        );
    }

    #[test]
    fn the_status_tab_reads_starting_with_a_download_in_progress() {
        let mut app = status_tab();
        let downloading = "downloading Pocket TTS, English (42 of 100 MB)";
        app.polled_daemon(answering(
            part(PartState::Starting, Some(downloading)),
            part(PartState::Off, None),
        ));
        assert_eq!(
            daemon_rows(&app),
            [
                "    Starting  downloading Pocket TTS, English (42 of 100 MB)",
                "    dictation off",
            ]
        );
        row_with(&trimmed(&app, 100, 30), "none connected");
    }

    #[test]
    fn the_status_tab_reads_starting_with_nothing_downloading_yet() {
        let mut app = status_tab();
        app.polled_daemon(answering(
            part(PartState::Starting, Some("loading the models")),
            part(PartState::Off, None),
        ));
        assert_eq!(daemon_rows(&app)[0], "    Starting  loading the models");
    }

    #[test]
    fn the_status_tab_reads_running_with_a_reachable_daemon() {
        let mut app = status_tab();
        app.polled_daemon(answering(
            part(PartState::On, None),
            part(PartState::Off, None),
        ));
        app.polled_health(reachable(false, None));
        assert_eq!(
            daemon_rows(&app),
            [
                "    Running   pid 4242, v0.1.0",
                "    State     idle",
                "    dictation off",
            ]
        );
    }

    #[test]
    fn the_status_tab_s_state_row_reads_speaking_while_an_agent_speaks() {
        let mut app = status_tab();
        app.polled_daemon(answering(
            part(PartState::On, None),
            part(PartState::Off, None),
        ));
        let status::Health::Reachable(mut info) = reachable(false, None) else {
            unreachable!()
        };
        info.state = "speaking".into();
        app.polled_health(status::Health::Reachable(info));
        assert_eq!(daemon_rows(&app)[1], "    State     speaking");
    }

    /// What the daemon says of each part is what the tab says: say's row
    /// only once it has failed, listen's always.
    #[test]
    fn the_status_tab_reads_each_part_as_the_daemon_has_it() {
        let mut app = status_tab();
        app.polled_health(status::Health::Held);
        let held = "port 8642 is held by another service; stop it first";
        app.polled_daemon(answering(
            part(PartState::Failed, Some(held)),
            part(PartState::Failed, Some("dictation panicked: boom")),
        ));
        assert_eq!(
            daemon_rows(&app),
            [
                "    Running   pid 4242, v0.1.0",
                "    speech    failed: port 8642 is held by another service; stop it first",
                "    dictation failed: dictation panicked: boom",
            ]
        );

        // On, with `/health` not answering yet.
        app.polled_health(status::Health::Unreachable);
        app.polled_daemon(answering(
            part(PartState::On, None),
            part(PartState::On, None),
        ));
        assert_eq!(
            daemon_rows(&app),
            ["    Running   pid 4242, v0.1.0", "    dictation on"]
        );

        // listen waiting for a grant: on, as saved, and which it waits for.
        app.polled_daemon(answering(
            part(PartState::On, None),
            part(PartState::Waiting, Some("waiting for Accessibility")),
        ));
        assert_eq!(
            daemon_rows(&app)[1],
            "    dictation on, waiting for Accessibility; `callbox dictation on` asks for it"
        );

        // A `callbox run dictation` developer run, with no say.
        app.polled_daemon(answering(
            part(PartState::Off, None),
            part(PartState::On, None),
        ));
        assert_eq!(
            daemon_rows(&app),
            ["    Running   pid 4242, v0.1.0", "    dictation on"]
        );
    }

    /// The You tab, the daemon answering with listen on.
    fn listen_tab_with_listen_on() -> App {
        let mut app = listen_tab();
        let listen = PartStatus {
            state: PartState::On,
            recogniser: Some("Core ML".into()),
            key: Some("right-command".into()),
            recording: Some(false),
            dictations: Some(3),
            ..PartStatus::default()
        };
        app.polled_daemon(answering(part(PartState::Off, None), listen));
        app
    }

    #[test]
    fn the_listen_tab_lists_what_the_daemon_says_of_listen() {
        let app = listen_tab_with_listen_on();
        let rows = trimmed(&app, 100, 30);
        let daemon = row_with(&rows, "Daemon");
        assert_eq!(
            rows[daemon..daemon + 6],
            [
                "  Daemon      on",
                "              recogniser  Core ML",
                "              key         right-command",
                "              now         idle",
                "              dictations  3",
                "  Config      ~/.config/callbox/config.toml",
            ]
        );

        // The next gathering of listen's files keeps what the daemon said.
        let mut app = listen_tab_with_listen_on();
        app.polled_listen(listen::tui::status::Status {
            daemon: None,
            config_file: "~/.config/callbox/config.toml".into(),
            vocabulary_file: "~/.config/callbox/vocabulary.txt".into(),
            terms: 2,
            models: vec![("Core ML", true)],
        });
        row_with(&trimmed(&app, 100, 30), "recogniser  Core ML");

        // listen off, with callbox running.
        app.polled_daemon(answering(
            part(PartState::Off, None),
            part(PartState::Off, None),
        ));
        let rows = trimmed(&app, 100, 30);
        let daemon = row_with(&rows, "Daemon");
        assert_eq!(
            rows[daemon..daemon + 2],
            [
                "  Daemon      off",
                "  Config      ~/.config/callbox/config.toml"
            ]
        );

        // listen failed: why, in the row.
        app.polled_daemon(answering(
            part(PartState::On, None),
            part(PartState::Failed, Some("dictation panicked: boom")),
        ));
        row_with(
            &trimmed(&app, 100, 30),
            "  Daemon      failed: dictation panicked: boom",
        );

        // No daemon answering.
        app.polled_daemon(None);
        row_with(&trimmed(&app, 100, 30), "  Daemon      not running");
    }

    /// Nothing on the Status tab is chosen or opened: no row carries the
    /// cursor, and the hints name only the ways out.
    #[test]
    fn the_status_tab_shows_no_cursor_and_hints_only_the_ways_out() {
        let mut app = status_tab();
        app.polled_health(reachable(false, None));
        assert_eq!(hints(&app), "↑ to tabs · Esc to close");
        let rows = screen(&app, 100, 30);
        assert!(!rows.iter().any(|r| r.contains(CURSOR)), "{rows:#?}");
        for key in [Key::Down, Key::Enter] {
            app.update(key);
            assert_eq!(hints(&app), "↑ to tabs · Esc to close", "{key:?}");
        }
        app.update(Key::Up);
        assert_eq!(
            hints(&app),
            "←/→/Tab to switch · ↓ to return · Esc to close"
        );
    }

    #[test]
    fn the_status_tab_lists_connected_agents_with_their_project_and_voice() {
        let mut app = status_tab();
        app.polled_health(status::Health::Reachable(status::Info {
            pid: 1,
            version: "1".into(),
            state: "idle".into(),
            muted: false,
            unmute_in_secs: None,
            unmute_at: None,
            quiet_hours: false,
            agents: vec![
                status::AgentRow {
                    name: "claude-code".into(),
                    project: Some("~/code/psst".into()),
                    voice: "michael".into(),
                },
                status::AgentRow {
                    name: "codex".into(),
                    project: None,
                    voice: "charles".into(),
                },
            ],
        }));
        let rows = screen(&app, 100, 30);
        assert!(
            !rows.iter().any(|r| r.contains("none connected")),
            "{rows:#?}"
        );
        let claude = &rows[row_with(&rows, "claude-code")];
        assert!(claude.contains("Michael"), "{claude:?}");
        assert!(claude.contains("~/code/psst"), "{claude:?}");
        let codex = &rows[row_with(&rows, "codex")];
        assert!(codex.contains("Charles"), "{codex:?}");
    }

    /// The Status tab over the vocabulary file `text`.
    fn status_tab_with_vocabulary(text: &str) -> (App, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("vocabulary.txt");
        std::fs::write(&file, text).unwrap();
        let mut app = status_tab();
        app.vocabulary = say::vocabulary::Vocabulary::open(Some(file));
        (app, dir)
    }

    /// A term that does not say how it is pronounced changes nothing in
    /// speech, so it is not counted.
    #[test]
    fn the_status_tab_counts_the_vocabulary_s_pronunciations() {
        let (app, _dir) =
            status_tab_with_vocabulary("Claude Code\nmise: meez\nnginx: /ˌɛnʤɪnˈɛks/\n");
        row_with(&screen(&app, 100, 30), "Vocabulary  2 pronunciations");
        let (app, _dir) = status_tab_with_vocabulary("Codex\nmise: meez\n");
        let rows = trimmed(&app, 100, 30);
        assert_eq!(
            rows[row_with(&rows, "Vocabulary")],
            "    Vocabulary  1 pronunciation"
        );
    }

    /// What `tracing` printed while `f` ran, at info.
    fn logged(f: impl FnOnce()) -> String {
        use std::sync::{Arc, Mutex};
        struct Sink(Arc<Mutex<Vec<u8>>>);
        impl std::io::Write for Sink {
            fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(buf);
                Ok(buf.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let out = Arc::new(Mutex::new(Vec::new()));
        let writer = out.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_writer(move || Sink(writer.clone()))
            .with_max_level(tracing::Level::INFO)
            .finish();
        tracing::subscriber::with_default(subscriber, f);
        String::from_utf8(out.lock().unwrap().clone()).unwrap()
    }

    #[test]
    fn drawing_the_status_tab_logs_nothing() {
        let (app, _dir) = status_tab_with_vocabulary("Claude Code\nmise: meez\n");
        let log = logged(|| {
            screen(&app, 100, 30);
        });
        assert_eq!(log, "", "a log line would land on the screen");
    }

    #[test]
    fn the_status_tab_shows_cached_models_as_present() {
        let dir = tempfile::tempdir().unwrap();
        // Every file of English's pack.
        for model in say::models::pack(say::language::Language::English) {
            let path = dir.path().join(model.file.as_ref());
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, b"x").unwrap();
        }
        let mut app = status_tab();
        app.cache_dir = Some(dir.path().to_path_buf());
        let rows = screen(&app, 100, 30);
        let english = &rows[row_with(&rows, "Pocket TTS, English")];
        assert!(english.contains("present"), "{english:?}");
        let voice = &rows[row_with(&rows, "Voice (Charles)")];
        assert!(voice.contains("missing"), "{voice:?}");
        let french = &rows[row_with(&rows, "Pocket TTS, French")];
        assert!(french.contains("fetched when first spoken"), "{french:?}");
    }

    #[test]
    fn the_title_is_bold_and_coloured_only_when_asked() {
        let draw_with = |logo| {
            let mut terminal = Terminal::new(TestBackend::new(60, 20)).unwrap();
            terminal
                .draw(|frame| draw(frame, &app(), "~/.config/callbox/config.toml", &logo))
                .unwrap();
            terminal.backend().buffer().clone()
        };
        let coloured = draw_with(logo::State::stub(true));
        assert_eq!(coloured[(0, 0)].symbol(), "c");
        assert!(
            matches!(coloured[(0, 0)].fg, Color::Rgb(..)),
            "coloured title"
        );
        assert_ne!(coloured[(0, 0)].fg, coloured[(4, 0)].fg, "a gradient");
        assert!(coloured[(0, 0)].modifier.contains(Modifier::BOLD));

        let plain = draw_with(logo::State::stub(false));
        assert_eq!(plain[(0, 0)].fg, Color::Reset, "plain title");
        assert!(plain[(0, 0)].modifier.contains(Modifier::BOLD));
    }

    #[test]
    fn muted_shows_beside_the_title_on_every_tab() {
        for mut app in [app(), status_tab()] {
            app.polled_health(reachable(true, None));
            let rows = trimmed(&app, 100, 30);
            assert!(rows[0].starts_with("callbox  "), "{:?}", rows[0]);
            assert!(
                rows[0].ends_with("Muted  ~/.config/callbox/config.toml"),
                "{:?}",
                rows[0]
            );
            assert_eq!(cell(&app, "Muted  ~/.config", "Muted").fg, Color::Yellow);
        }
    }

    #[test]
    fn a_timed_mute_shows_the_time_left_beside_the_title() {
        let mut app = app();
        app.polled_health(reachable(true, Some(1500)));
        let rows = trimmed(&app, 100, 30);
        assert!(rows[0].contains("Muted, 25 min left"), "{:?}", rows[0]);
    }

    #[test]
    fn a_mute_until_a_time_shows_the_time_beside_the_title_and_in_the_state_row() {
        let mut app = status_tab();
        let mut health = reachable(true, Some(1500));
        if let status::Health::Reachable(info) = &mut health {
            info.unmute_at = Some(1_793_163_600);
        }
        app.polled_health(health);
        let rows = trimmed(&app, 100, 30);
        assert!(rows[0].contains("Muted until "), "{:?}", rows[0]);
        assert!(!rows[0].contains("left"), "{:?}", rows[0]);
        row_with(&rows, "idle, muted until ");
    }

    #[test]
    fn the_title_shows_no_mute_note_unmuted_or_with_the_daemon_down() {
        let rows = trimmed(&app(), 100, 30);
        assert!(!rows[0].contains("Muted"), "{:?}", rows[0]);
        let mut app = app();
        app.polled_health(reachable(false, None));
        let rows = trimmed(&app, 100, 30);
        assert!(!rows[0].contains("Muted"), "{:?}", rows[0]);
    }

    #[test]
    fn the_status_tab_s_state_row_folds_in_the_mute_and_its_time_left() {
        let mut app = status_tab();
        app.polled_daemon(answering(
            part(PartState::On, None),
            part(PartState::Off, None),
        ));
        app.polled_health(reachable(true, Some(45)));
        assert_eq!(daemon_rows(&app)[1], "    State     idle, muted, 45s left");
    }

    #[test]
    fn the_status_tab_lays_out_at_a_narrow_width_without_panicking() {
        let mut app = status_tab();
        app.polled_health(reachable(true, Some(1500)));
        let rows = screen(&app, 40, 30);
        row_with(&rows, "Daemon");
        row_with(&rows, "Models");
    }

    fn day_total(day: &str, replies: u64) -> store::DayTotal {
        store::DayTotal {
            day: day.into(),
            replies,
            played_ms: 1_000,
        }
    }

    fn agent_total(agent: &str, replies: u64, played_ms: u64, share: f64) -> store::AgentTotal {
        store::AgentTotal {
            agent: agent.into(),
            replies,
            played_ms,
            share,
        }
    }

    /// Two agents, a couple of heatmap days, and non-zero totals all
    /// round: enough for every part of the Stats tab to have something
    /// to show.
    fn stats_data() -> stats::Data {
        stats::Data {
            today: "2026-09-25".into(),
            first_record_day: Some("2026-08-01".into()),
            heatmap: vec![day_total("2026-09-20", 8), day_total("2026-09-24", 3)],
            totals: store::Totals {
                replies: 30,
                characters: 12_400,
                listening_ms: 15 * 60_000,
            },
            streaks: store::Streaks {
                active_days: 12,
                longest: 5,
                current: 2,
                most_active_day: Some(("2026-09-20".into(), 8)),
            },
            agents: vec![
                agent_total("claude", 20, 10 * 60_000, 2.0 / 3.0),
                agent_total("codex", 10, 5 * 60_000, 1.0 / 3.0),
            ],
            agent_days: vec![
                store::AgentDay {
                    agent: "claude".into(),
                    day: "2026-09-24".into(),
                    played_ms: 60_000,
                },
                store::AgentDay {
                    agent: "codex".into(),
                    day: "2026-09-24".into(),
                    played_ms: 30_000,
                },
            ],
        }
    }

    /// The Agents tab's app, moved onto the Stats tab with `data`
    /// already polled.
    fn stats_app(data: stats::Data) -> App {
        let mut app = App::new(Settings::default(), None, None);
        app.tab = Tab::Stats;
        app.polled_stats(data);
        app
    }

    #[test]
    fn tab_reaches_stats_after_status() {
        let mut app = app();
        while app.tab != Tab::Status {
            app.update(Key::Tab);
        }
        app.update(Key::Tab);
        assert_eq!(app.tab, Tab::Stats);
        let rows = screen(&app, 100, 30);
        row_with(&rows, "Overview");
        row_with(&rows, "All time");
    }

    #[test]
    fn the_stats_tab_shows_the_empty_state_without_any_data() {
        let app = stats_app(stats::Data::default());
        let rows = screen(&app, 100, 30);
        let rows: Vec<&str> = rows.iter().map(|r| r.trim()).collect();
        assert!(
            rows.contains(&"Nothing yet: let an agent speak."),
            "{rows:#?}"
        );
        assert!(!rows.iter().any(|r| r.contains("Replies")), "{rows:#?}");
    }

    /// The left column holds what the selected range does, the right
    /// what every day ever recorded does.
    #[test]
    fn the_overview_sub_tab_shows_the_heatmap_then_the_figures() {
        let app = stats_app(stats_data());
        let rows = trimmed(&app, 100, 40);
        for text in ["Mon", "Wed", "Fri"] {
            row_with(&rows, text);
        }
        let legend = row_with(&rows, "Less");
        assert!(rows[legend].ends_with("More"), "{:?}", rows[legend]);
        assert_eq!(
            rows[legend + 1..legend + 7],
            [
                "",
                "  Replies          30            Active days      12/56",
                "  Listening        15m           Most active day  20 Sep (8 replies)",
                "  Characters       12.4k         Longest streak   5 days",
                "  Chattiest agent  claude (67%)  Current streak   2 days",
                "",
            ]
        );
    }

    #[test]
    fn the_most_active_day_counts_one_reply_as_one() {
        let mut data = stats_data();
        data.streaks.most_active_day = Some(("2026-09-20".into(), 1));
        let rows = trimmed(&stats_app(data), 100, 40);
        let row = &rows[row_with(&rows, "Most active day")];
        assert!(
            row.ends_with("Most active day  20 Sep (1 reply)"),
            "{row:?}"
        );
    }

    #[test]
    fn the_overview_columns_never_run_together() {
        for agent in ["a", "claude", "an-agent-with-a-very-long-name"] {
            let mut data = stats_data();
            data.agents[0].agent = agent.into();
            let rows = screen(&stats_app(data), 100, 40);
            let row = &rows[row_with(&rows, "Chattiest agent")];
            assert!(row.contains("%)  Current streak"), "{row:?}");
        }
    }

    /// A day is filled by its replies: the busiest in the deepest shade,
    /// one with 3 of its 8 two shades down.
    #[test]
    fn the_heatmap_fills_a_day_by_its_replies() {
        let buffer = drawn(&stats_app(stats_data()), 100, 40);
        let filled: Vec<Color> = buffer
            .content()
            .iter()
            .filter(|cell| cell.symbol() == "■")
            .map(|cell| cell.fg)
            .collect();
        let shades = logo::colours(4, 0.0);
        assert_eq!(filled.len(), 2, "one cell a day with replies");
        assert!(filled.contains(&shades[3]), "8 replies, the most");
        assert!(filled.contains(&shades[1]), "3 replies");
    }

    #[test]
    fn the_heatmap_marks_an_empty_day_as_a_dim_dot() {
        let app = stats_app(stats_data());
        let rows = screen(&app, 100, 40);
        let wed = &rows[row_with(&rows, "Wed")];
        assert!(wed.contains('·'), "an empty day is a dim dot: {wed:?}");
        assert!(
            modifiers_of(&app, "·").contains(Modifier::DIM),
            "the dot itself is dim"
        );
    }

    #[test]
    fn r_cycles_the_range_and_highlights_the_current_one() {
        let mut app = stats_app(stats_data());
        assert_eq!(app.stats_range, stats::Range::AllTime);
        let rows = trimmed(&app, 100, 40);
        row_with(&rows, "All time");
        app.update(Key::Range);
        assert_eq!(app.stats_range, stats::Range::Last7);
        let rows = trimmed(&app, 100, 40);
        row_with(&rows, "Last 7 days");
        app.update(Key::Range);
        assert_eq!(app.stats_range, stats::Range::Last30);
        app.update(Key::Range);
        assert_eq!(app.stats_range, stats::Range::AllTime, "wraps");
    }

    #[test]
    fn up_from_stats_content_reaches_the_sub_tab_row_then_the_main_tabs() {
        let mut app = stats_app(stats_data());
        assert_eq!(app.focus, Focus::List);
        app.update(Key::Up);
        assert_eq!(app.focus, Focus::SubTabs);
        assert_eq!(hints(&app), "←/→ to switch · ↓ to return · Esc to close");
        app.update(Key::Up);
        assert_eq!(app.focus, Focus::Tabs);
        app.update(Key::Down);
        assert_eq!((app.focus, app.tab), (Focus::List, Tab::Stats));
    }

    #[test]
    fn left_right_on_the_sub_tab_row_switches_overview_and_agents() {
        let mut app = pressed(stats_app(stats_data()), &[Key::Up]);
        assert_eq!(app.focus, Focus::SubTabs);
        assert_eq!(app.stats_tab, stats::Tab::Overview);
        app.update(Key::Right);
        assert_eq!(app.stats_tab, stats::Tab::Agents);
        let rows = screen(&app, 100, 40);
        row_with(&rows, "■ claude");
        app.update(Key::Left);
        assert_eq!(app.stats_tab, stats::Tab::Overview);
    }

    #[test]
    fn the_sub_tab_row_is_lit_and_filled_only_with_focus() {
        let mut app = stats_app(stats_data());
        let tab = |app: &App| cell(app, "Overview  Agents", "Overview");
        assert_eq!(tab(&app).fg, Color::LightBlue, "lit");
        assert_eq!(tab(&app).bg, Color::Reset, "not filled");
        app.update(Key::Up);
        assert!(filled(&tab(&app)), "filled with focus");
    }

    #[test]
    fn the_agents_sub_tab_shows_the_chart_legend_and_cards() {
        let mut app = stats_app(stats_data());
        app.stats_tab = stats::Tab::Agents;
        let rows = trimmed(&app, 100, 40);
        let legend = row_with(&rows, "■ claude  ■ codex");
        let names = row_with(&rows, "claude (67%)");
        assert_eq!(names, legend + 2, "the cards follow the legend");
        assert!(
            rows[names].contains("codex (33%)"),
            "side by side: {rows:#?}"
        );
        let figures = &rows[names + 1];
        assert!(
            figures.contains("Replies 20 · Listening 10m"),
            "{figures:?}"
        );
        assert!(figures.contains("Replies 10 · Listening 5m"), "{figures:?}");
    }

    /// Under 60 columns the cards stack, each its two lines and a blank.
    #[test]
    fn an_agent_s_card_is_two_lines_and_a_blank() {
        let mut app = stats_app(stats_data());
        app.stats_tab = stats::Tab::Agents;
        let rows = trimmed(&app, 50, 40);
        let claude = row_with(&rows, "claude (67%)");
        assert_eq!(
            rows[claude..claude + 6],
            [
                "  claude (67%)",
                "    Replies 20 · Listening 10m",
                "",
                "  codex (33%)",
                "    Replies 10 · Listening 5m",
                "",
            ]
        );
    }

    #[test]
    fn agents_with_no_data_reads_as_no_agents_yet() {
        let data = stats::Data {
            first_record_day: Some("2026-09-01".into()),
            today: "2026-09-25".into(),
            ..stats::Data::default()
        };
        let mut app = stats_app(data);
        app.stats_tab = stats::Tab::Agents;
        let rows = screen(&app, 100, 40);
        row_with(&rows, "No agents yet.");
    }

    #[test]
    fn scrolling_the_agents_sub_tab_shows_the_range_hint_once_more_exist_than_fit() {
        let agents: Vec<_> = (0..6)
            .map(|i| agent_total(&format!("agent{i}"), 1, 60_000, 1.0 / 6.0))
            .collect();
        let data = stats::Data {
            agents,
            ..stats_data()
        };
        let mut app = stats_app(data);
        app.stats_tab = stats::Tab::Agents;
        let rows = screen(&app, 40, 30);
        row_with(&rows, "of 6 agents");
        row_with(&rows, "to scroll");
        assert_eq!(
            hints(&app),
            "r to cycle dates · ↑/↓ to scroll · ↑ to sub-tabs · Esc to close"
        );
        app.update(Key::Down);
        assert_eq!(app.stats_scroll, 1);
        assert_eq!(
            hints(&app),
            "r to cycle dates · ↑/↓ to scroll · Esc to close",
            "no longer at the top"
        );
        app.update(Key::Up);
        assert_eq!(app.stats_scroll, 0);
    }

    #[test]
    fn the_stats_tab_lays_out_narrow_and_wide_without_panicking() {
        for (width, height) in [(1, 1), (2, 2), (20, 5), (40, 8), (200, 40)] {
            for data in [stats::Data::default(), stats_data()] {
                for sub in [stats::Tab::Overview, stats::Tab::Agents] {
                    let mut app = stats_app(data.clone());
                    app.stats_tab = sub;
                    screen(&app, width, height);
                }
            }
        }
    }

    fn agents_tab() -> App {
        let mut app = app();
        while app.tab != Tab::PerAgent {
            app.update(Key::Tab);
        }
        app
    }

    fn named(name: &str, overrides: Overrides) -> Agent {
        Agent {
            name: name.into(),
            connected: false,
            overrides,
        }
    }

    fn connected(names: &[&str]) -> status::Health {
        status::Health::Reachable(status::Info {
            pid: 1,
            version: "1".into(),
            state: "idle".into(),
            muted: false,
            unmute_in_secs: None,
            unmute_at: None,
            quiet_hours: false,
            agents: names
                .iter()
                .map(|&name| status::AgentRow {
                    name: name.into(),
                    project: None,
                    voice: "charles".into(),
                })
                .collect(),
        })
    }

    #[test]
    fn with_no_agents_the_tab_shows_a_placeholder() {
        let rows = trimmed(&agents_tab(), 100, 20);
        row_with(&rows, "agents appear here once they connect");
        assert!(!rows.iter().any(|r| r.contains("Voice")));
    }

    #[test]
    fn the_agents_tab_lists_connected_and_named_dim_when_not_connected() {
        let mut app = agents_tab();
        app.set_named_agents(vec![named("zed", Overrides::default())]);
        app.polled_health(connected(&["codex"]));
        let rows = trimmed(&app, 100, 20);
        assert_eq!(
            rows[3..5],
            ["  > codex", "    zed"],
            "sorted, the cursor on the first: {rows:#?}"
        );
        assert!(
            !modifiers_of(&app, "codex").contains(Modifier::DIM),
            "connected"
        );
        assert!(
            modifiers_of(&app, "zed").contains(Modifier::DIM),
            "not connected"
        );
    }

    #[test]
    fn drilling_into_an_agent_shows_the_breadcrumb_and_its_rows() {
        let mut app = agents_tab();
        app.set_named_agents(vec![named("codex", michael())]);
        app.update(Key::Enter);
        let rows = trimmed(&app, 100, 20);
        assert!(
            rows.iter().any(|r| r.contains("Agents › codex")),
            "{rows:#?}"
        );
        row_with(&rows, "Michael");
        assert!(!rows.iter().any(|r| r.contains("Volume")), "the voice only");
        assert_eq!(
            hints(&app),
            "Enter/Space to change · ↑ to tabs · p to play · ⌫ to reset · Esc to go back"
        );
    }

    #[test]
    fn the_agent_picker_names_it_and_marks_the_default() {
        let mut app = agents_tab();
        app.set_named_agents(vec![named("codex", Overrides::default())]);
        app.update(Key::Enter);
        app.update(Key::Enter); // open the voice picker
        let rows = trimmed(&app, 100, 40);
        row_with(&rows, "Voice for codex");
        let default = &rows[row_with(&rows, "Charles")];
        assert!(default.contains("default"), "{default:?}");
    }

    #[test]
    fn the_empty_agent_list_hints_no_enter() {
        assert_eq!(hints(&agents_tab()), "↑ to tabs · Esc to close");
    }

    #[test]
    fn a_non_empty_agent_list_hints_enter_to_open() {
        let mut app = agents_tab();
        app.set_named_agents(vec![named("codex", Overrides::default())]);
        assert_eq!(
            hints(&app),
            "Enter/Space to open · ↑ to tabs · Esc to close"
        );
    }
}
