//! The Stats tab's pure model. `mod.rs` reads the daily rollups through
//! `say::store` off the UI thread and hands the raw results here as a
//! `Data`; this turns them into what the Overview and Agents sub-tabs
//! show, and `view.rs` renders that. No terminal and no I/O, and no
//! `ratatui` types either, so every number and word here is tested
//! without a screen: `view.rs` assigns each agent its colour, from
//! `logo::colours`, when it draws the chart, legend and cards.

use say::store::{self, AgentDay, AgentTotal, DayTotal, Streaks, Totals};
use std::collections::HashMap;

/// How many weeks back the heatmap ever looks, whatever the selected
/// range: a year, Monday-aligned. `pub(crate)` so `mod.rs` knows how
/// far back to query for it.
pub(crate) const HEATMAP_WEEKS: i64 = 53;

/// Which sub-tab the Stats tab shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    Overview,
    Agents,
}

impl Tab {
    pub fn label(self) -> &'static str {
        match self {
            Tab::Overview => "Overview",
            Tab::Agents => "Agents",
        }
    }

    /// The other sub-tab: there are only two, so ←/→ both flip it.
    pub fn toggle(self) -> Tab {
        match self {
            Tab::Overview => Tab::Agents,
            Tab::Agents => Tab::Overview,
        }
    }
}

/// The range the figures cover; `r` cycles it. The heatmap and the
/// all-time streaks are unaffected: they always look back as far as
/// they can, not just over the selected range.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Range {
    #[default]
    AllTime,
    Last7,
    Last30,
}

impl Range {
    pub const ALL: [Range; 3] = [Range::AllTime, Range::Last7, Range::Last30];

    pub fn label(self) -> &'static str {
        match self {
            Range::AllTime => "All time",
            Range::Last7 => "Last 7 days",
            Range::Last30 => "Last 30 days",
        }
    }

    /// The next range in the cycle, wrapping.
    pub fn next(self) -> Range {
        let i = Range::ALL.iter().position(|&r| r == self).unwrap_or(0);
        Range::ALL[(i + 1) % Range::ALL.len()]
    }

    /// The first day (`YYYY-MM-DD`, inclusive) this range covers, ending
    /// on `today`.
    pub fn since(self, today: &str) -> String {
        match self {
            Range::AllTime => store::EPOCH_DAY.to_string(),
            Range::Last7 => say::db::shift_day(today, -6),
            Range::Last30 => say::db::shift_day(today, -29),
        }
    }
}

/// Every query result the Stats tab's two sub-tabs are built from,
/// fetched off the UI thread and handed to `App::polled_stats`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Data {
    /// The local day this was fetched as of.
    pub today: String,
    /// The earliest day a reply was recorded; `None` with nothing yet,
    /// which is the tab's empty state.
    pub first_record_day: Option<String>,
    /// Replies per day, oldest first: the heatmap's own year, unaffected
    /// by the selected range.
    pub heatmap: Vec<DayTotal>,
    /// Reply totals over the selected range.
    pub totals: Totals,
    /// All-time streaks, unaffected by the selected range.
    pub streaks: Streaks,
    /// Each agent's replies and listening time over the selected range.
    pub agents: Vec<AgentTotal>,
    /// Each agent's listening time per day over the selected range.
    pub agent_days: Vec<AgentDay>,
}

impl Data {
    /// Nothing at all recorded yet, in any range: the Stats tab's empty
    /// state, "Nothing yet: let an agent speak."
    pub fn is_empty(&self) -> bool {
        self.first_record_day.is_none()
    }
}

/// One heatmap week, Monday to Sunday.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Week {
    /// The Monday this week starts on, `YYYY-MM-DD`.
    pub start: String,
    /// Replies Monday through Sunday. `None` for a day that has not
    /// happened yet (the tail of the last week); `Some(0)` for a past
    /// day with nothing recorded, shown as a dim dot.
    pub days: [Option<u64>; 7],
}

/// The Overview sub-tab, built once from `Data`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Overview {
    pub weeks: Vec<Week>,
    /// The busiest day's replies in `weeks`, for the heatmap's shading.
    pub heatmap_max: u64,
    pub replies: u64,
    /// Characters spoken.
    pub characters: u64,
    pub listening_ms: u64,
    /// `(agent, share of listening time)`.
    pub chattiest_agent: Option<(String, f64)>,
    pub active_days: u64,
    pub days_since_first: u64,
    /// `(day, replies)`.
    pub most_active_day: Option<(String, u64)>,
    pub longest_streak: u64,
    pub current_streak: u64,
}

/// The Overview sub-tab for `data`.
pub fn overview(data: &Data) -> Overview {
    let days_since_first = data
        .first_record_day
        .as_ref()
        .map(|first| (say::db::ordinal(&data.today) - say::db::ordinal(first) + 1).max(1) as u64)
        .unwrap_or(0);
    let chattiest_agent = data
        .agents
        .iter()
        .filter(|a| a.played_ms > 0)
        .max_by_key(|a| a.played_ms)
        .map(|a| (a.agent.clone(), a.share));
    Overview {
        weeks: heatmap_weeks(&data.heatmap, &data.today),
        heatmap_max: data.heatmap.iter().map(|d| d.replies).max().unwrap_or(0),
        replies: data.totals.replies,
        characters: data.totals.characters,
        listening_ms: data.totals.listening_ms,
        chattiest_agent,
        active_days: data.streaks.active_days,
        days_since_first,
        most_active_day: data.streaks.most_active_day.clone(),
        longest_streak: data.streaks.longest,
        current_streak: data.streaks.current,
    }
}

/// Monday-aligned weeks covering the `HEATMAP_WEEKS` before and
/// including the week `today` falls in, each day's replies from `days`
/// (sparse: a day with nothing does not appear in it).
fn heatmap_weeks(days: &[DayTotal], today: &str) -> Vec<Week> {
    let by_day: HashMap<&str, u64> = days.iter().map(|d| (d.day.as_str(), d.replies)).collect();
    let this_monday = monday_on_or_before(today);
    let first_monday = say::db::shift_day(&this_monday, -7 * (HEATMAP_WEEKS - 1));
    (0..HEATMAP_WEEKS)
        .map(|week| {
            let start = say::db::shift_day(&first_monday, week * 7);
            let days = std::array::from_fn(|i| {
                let day = say::db::shift_day(&start, i as i64);
                (day.as_str() <= today).then(|| by_day.get(day.as_str()).copied().unwrap_or(0))
            });
            Week { start, days }
        })
        .collect()
}

/// `day`'s Monday-based weekday: Monday 0 through Sunday 6.
fn weekday(day: &str) -> i64 {
    // 1970-01-01 (ordinal 0) was a Thursday, weekday 3.
    (say::db::ordinal(day) + 3).rem_euclid(7)
}

/// The Monday on or before `day`.
fn monday_on_or_before(day: &str) -> String {
    say::db::shift_day(day, -weekday(day))
}

/// Which of 4 non-empty shades `replies` falls into (1..=4); 0 for no
/// data or no activity at all, given `max` the busiest day's replies in
/// the heatmap.
pub fn heatmap_shade(replies: u64, max: u64) -> usize {
    if replies == 0 || max == 0 {
        return 0;
    }
    let step = max.div_ceil(4);
    (((replies - 1) / step) + 1).min(4) as usize
}

/// One agent's listening time per day, for the Agents sub-tab's chart.
/// Its colour is `view.rs`'s to assign, from `logo::colours`, by this
/// agent's position among `AgentsView::summaries`.
#[derive(Debug, Clone, PartialEq)]
pub struct AgentSeries {
    pub agent: String,
    /// `(day offset from the series' first day, minutes listened that
    /// day)`.
    pub points: Vec<(f64, f64)>,
}

/// One agent's card in the Agents sub-tab.
#[derive(Debug, Clone, PartialEq)]
pub struct AgentSummary {
    pub agent: String,
    pub share: f64,
    pub replies: u64,
    pub listening_ms: u64,
}

/// The Agents sub-tab, built once from `Data`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AgentsView {
    pub series: Vec<AgentSeries>,
    /// By listening time, busiest first.
    pub summaries: Vec<AgentSummary>,
}

/// The Agents sub-tab for `data`.
pub fn agents_view(data: &Data) -> AgentsView {
    let mut by_listening = data.agents.clone();
    by_listening.sort_by(|a, b| {
        b.played_ms
            .cmp(&a.played_ms)
            .then_with(|| a.agent.cmp(&b.agent))
    });
    let summaries = by_listening
        .iter()
        .map(|a| AgentSummary {
            agent: a.agent.clone(),
            share: a.share,
            replies: a.replies,
            listening_ms: a.played_ms,
        })
        .collect();

    let first_day = data.agent_days.iter().map(|d| d.day.as_str()).min();
    let series = by_listening
        .iter()
        .map(|a| {
            let points = data
                .agent_days
                .iter()
                .filter(|d| d.agent == a.agent)
                .map(|d| {
                    let x = first_day
                        .map(|f| say::db::ordinal(&d.day) - say::db::ordinal(f))
                        .unwrap_or(0) as f64;
                    (x, d.played_ms as f64 / 60_000.0)
                })
                .collect();
            AgentSeries {
                agent: a.agent.clone(),
                points,
            }
        })
        .collect();

    AgentsView { series, summaries }
}

/// A count as Claude Code shows one: as-is under 1,000, then `12.4k`,
/// then `1.2m`.
pub fn format_count(n: u64) -> String {
    if n < 1_000 {
        n.to_string()
    } else if n < 1_000_000 {
        format!("{:.1}k", n as f64 / 1_000.0)
    } else {
        format!("{:.1}m", n as f64 / 1_000_000.0)
    }
}

/// A duration as `<h>h <mm>m` past an hour, `<m>m` past a minute, else
/// `<s>s`.
pub fn format_duration(ms: u64) -> String {
    let total_secs = ms / 1000;
    let h = total_secs / 3600;
    let m = (total_secs % 3600) / 60;
    if h > 0 {
        format!("{h}h {m:02}m")
    } else if m > 0 {
        format!("{m}m")
    } else {
        format!("{total_secs}s")
    }
}

/// The months' short names, January first.
pub(crate) const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// `day` (`YYYY-MM-DD`) as `<day> <month>`, such as `12 Sep`.
pub fn short_date(day: &str) -> String {
    let parts: Vec<&str> = day.splitn(3, '-').collect();
    let [_, m, d] = parts[..] else {
        return day.to_string();
    };
    let month = m.parse::<usize>().ok().and_then(|m| MONTHS.get(m - 1));
    match (month, d.trim_start_matches('0')) {
        (Some(month), day) => format!("{day} {month}"),
        _ => day.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day_total(day: &str, replies: u64) -> DayTotal {
        DayTotal {
            day: day.to_string(),
            replies,
            played_ms: 1_000,
        }
    }

    fn agent_total(agent: &str, replies: u64, played_ms: u64, share: f64) -> AgentTotal {
        AgentTotal {
            agent: agent.to_string(),
            replies,
            played_ms,
            share,
        }
    }

    #[test]
    fn range_cycles_and_wraps() {
        assert_eq!(Range::AllTime.next(), Range::Last7);
        assert_eq!(Range::Last7.next(), Range::Last30);
        assert_eq!(Range::Last30.next(), Range::AllTime);
    }

    #[test]
    fn range_since_covers_the_right_span_ending_on_today() {
        assert_eq!(Range::AllTime.since("2026-09-25"), store::EPOCH_DAY);
        assert_eq!(
            Range::Last7.since("2026-09-25"),
            "2026-09-19",
            "7 inclusive"
        );
        assert_eq!(Range::Last30.since("2026-09-25"), "2026-08-27");
    }

    #[test]
    fn tab_toggles_between_the_two_sub_tabs() {
        assert_eq!(Tab::Overview.toggle(), Tab::Agents);
        assert_eq!(Tab::Agents.toggle(), Tab::Overview);
    }

    #[test]
    fn data_is_empty_only_without_a_first_record() {
        assert!(Data::default().is_empty());
        let data = Data {
            first_record_day: Some("2026-01-01".into()),
            ..Data::default()
        };
        assert!(!data.is_empty());
    }

    #[test]
    fn format_count_matches_claude_code_s_style() {
        assert_eq!(format_count(0), "0");
        assert_eq!(format_count(999), "999");
        assert_eq!(format_count(1_000), "1.0k");
        assert_eq!(format_count(12_400), "12.4k");
        assert_eq!(format_count(999_999), "1000.0k");
        assert_eq!(format_count(1_000_000), "1.0m");
        assert_eq!(format_count(2_300_000), "2.3m");
    }

    #[test]
    fn format_duration_is_hours_minutes_then_seconds() {
        assert_eq!(format_duration(0), "0s");
        assert_eq!(format_duration(45_000), "45s");
        assert_eq!(format_duration(5 * 60_000), "5m");
        assert_eq!(format_duration(2 * 3_600_000 + 5 * 60_000), "2h 05m");
        assert_eq!(format_duration(3_600_000), "1h 00m");
    }

    #[test]
    fn short_date_reads_day_then_month() {
        assert_eq!(short_date("2026-09-12"), "12 Sep");
        assert_eq!(short_date("2026-01-01"), "1 Jan");
    }

    #[test]
    fn heatmap_shade_splits_into_four_even_quarters() {
        assert_eq!(heatmap_shade(0, 10), 0, "no replies");
        assert_eq!(heatmap_shade(5, 0), 0, "nothing recorded at all");
        assert_eq!(heatmap_shade(1, 10), 1);
        assert_eq!(heatmap_shade(3, 10), 1);
        assert_eq!(heatmap_shade(4, 10), 2);
        assert_eq!(heatmap_shade(7, 10), 3);
        assert_eq!(heatmap_shade(10, 10), 4, "the busiest day");
    }

    #[test]
    fn weekday_matches_the_known_epoch_thursday() {
        assert_eq!(weekday("1970-01-01"), 3, "Thursday");
        assert_eq!(weekday("1970-01-05"), 0, "the following Monday");
        assert_eq!(monday_on_or_before("1970-01-05"), "1970-01-05");
        assert_eq!(monday_on_or_before("1970-01-07"), "1970-01-05");
    }

    #[test]
    fn heatmap_weeks_is_monday_aligned_with_53_weeks_ending_on_today() {
        let weeks = heatmap_weeks(&[], "1970-01-07");
        assert_eq!(weeks.len(), HEATMAP_WEEKS as usize);
        assert_eq!(weekday(&weeks.last().unwrap().start), 0, "starts on Monday");
        assert_eq!(weeks.last().unwrap().start, "1970-01-05");
        // A week later than today: the last two days have not happened.
        assert_eq!(
            weeks.last().unwrap().days[0],
            Some(0),
            "Monday: nothing yet"
        );
        assert_eq!(weeks.last().unwrap().days[2], Some(0), "Wednesday: today");
        assert_eq!(weeks.last().unwrap().days[3], None, "Thursday: the future");
    }

    #[test]
    fn heatmap_weeks_reads_back_the_replies_a_day_had() {
        let days = [day_total("1970-01-05", 40), day_total("1970-01-08", 12)];
        let weeks = heatmap_weeks(&days, "1970-01-08");
        let last = weeks.last().unwrap();
        assert_eq!(last.days[0], Some(40), "Monday");
        assert_eq!(last.days[3], Some(12), "Thursday");
        assert_eq!(last.days[1], Some(0), "Tuesday: nothing recorded");
    }

    fn base_data() -> Data {
        Data {
            today: "2026-09-25".into(),
            first_record_day: Some("2026-08-01".into()),
            heatmap: vec![day_total("2026-09-20", 8)],
            totals: Totals {
                replies: 6,
                characters: 900,
                listening_ms: 3 * 60_000,
            },
            streaks: Streaks {
                active_days: 12,
                longest: 5,
                current: 2,
                most_active_day: Some(("2026-09-20".into(), 8)),
            },
            agents: vec![
                agent_total("claude", 4, 2 * 60_000, 2.0 / 3.0),
                agent_total("codex", 2, 60_000, 1.0 / 3.0),
            ],
            agent_days: vec![],
        }
    }

    #[test]
    fn overview_carries_the_range_s_totals_and_the_all_time_streaks() {
        let overview = overview(&base_data());
        assert_eq!(overview.replies, 6);
        assert_eq!(overview.characters, 900);
        assert_eq!(overview.listening_ms, 3 * 60_000);
        assert_eq!(overview.active_days, 12);
        assert_eq!(overview.longest_streak, 5);
        assert_eq!(overview.current_streak, 2);
        assert_eq!(overview.most_active_day, Some(("2026-09-20".into(), 8)));
        assert_eq!(overview.days_since_first, 56, "1 Aug to 25 Sep, inclusive");
        assert_eq!(overview.chattiest_agent, Some(("claude".into(), 2.0 / 3.0)));
        assert_eq!(overview.heatmap_max, 8, "the busiest day's replies");
    }

    #[test]
    fn overview_days_since_first_is_at_least_one_on_the_first_day() {
        let data = Data {
            first_record_day: Some("2026-09-25".into()),
            today: "2026-09-25".into(),
            ..Data::default()
        };
        assert_eq!(overview(&data).days_since_first, 1);
    }

    #[test]
    fn overview_without_any_agent_listened_to_has_no_chattiest() {
        let data = Data {
            agents: vec![agent_total("claude", 0, 0, 0.0)],
            ..base_data()
        };
        assert_eq!(overview(&data).chattiest_agent, None);
    }

    #[test]
    fn agents_view_sorts_by_listening_time() {
        let data = Data {
            agent_days: vec![
                AgentDay {
                    agent: "claude".into(),
                    day: "2026-09-01".into(),
                    played_ms: 30_000,
                },
                AgentDay {
                    agent: "claude".into(),
                    day: "2026-09-02".into(),
                    played_ms: 60_000,
                },
                AgentDay {
                    agent: "codex".into(),
                    day: "2026-09-02".into(),
                    played_ms: 15_000,
                },
            ],
            ..base_data()
        };
        let view = agents_view(&data);
        assert_eq!(
            view.summaries
                .iter()
                .map(|s| s.agent.as_str())
                .collect::<Vec<_>>(),
            ["claude", "codex"],
            "busiest first"
        );
        assert_eq!(
            view.summaries[0],
            AgentSummary {
                agent: "claude".into(),
                share: 2.0 / 3.0,
                replies: 4,
                listening_ms: 2 * 60_000,
            }
        );

        let claude = view.series.iter().find(|s| s.agent == "claude").unwrap();
        assert_eq!(claude.points, vec![(0.0, 0.5), (1.0, 1.0)]);
        let codex = view.series.iter().find(|s| s.agent == "codex").unwrap();
        assert_eq!(codex.points, vec![(1.0, 0.25)], "day 2, 15s in minutes");
    }

    #[test]
    fn agents_view_with_one_agent_is_its_own_card() {
        let data = Data {
            agents: vec![agent_total("claude", 1, 1_000, 1.0)],
            ..Data::default()
        };
        let view = agents_view(&data);
        assert_eq!(view.summaries.len(), 1);
    }

    #[test]
    fn agents_view_with_no_agents_is_empty() {
        let view = agents_view(&Data::default());
        assert_eq!(view, AgentsView::default());
    }
}
