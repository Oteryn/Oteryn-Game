use super::*;
use oteryn_client_ui::quest_log::{self, QuestPanel};
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub id: RowId,
    pub label: String,
    pub completed: bool,
    pub selected: bool,
    pub pinned: bool,
    pub hidden: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowId {
    Quest(u32),
    Mission(u32, u32),
}
#[derive(Default)]
pub struct Projection {
    pub rows: Vec<Row>,
    pub missions: Vec<Row>,
    pub detail: String,
    pub tracker: String,
    pub status: String,
    /// The name over the missions.
    pub title: String,
    pub completed: usize,
    pub hidden: usize,
    /// Whether the tracker shows the chosen mission, or the chosen quest where the server tracks
    /// whole quests.
    pub tracked: bool,
}
/// What the check box beside the mission says. It turns at the click, before the server answers.
fn tracked(panel: &QuestPanel, line: &quest_log::QuestLine) -> bool {
    if !panel.state.mission_tracking {
        return (panel.state.log.tracked.iter()).any(|other| other.quest_index == line.quest_index);
    }
    let Some(mission_index) = panel.mission else {
        return false;
    };
    let pair = quest_log::TrackedMission {
        quest_index: line.quest_index,
        mission_index,
    };
    panel.wishes.get(&pair).copied().unwrap_or_else(|| {
        !panel.mission_removals.contains(&pair)
            && panel.confirmed_missions().any(|other| other == pair)
    })
}
fn visible_quests(
    panel: &QuestPanel,
    hide_completed: bool,
) -> impl Iterator<Item = &quest_log::QuestListEntry> {
    quest_log::quest_rows(panel)
        .into_iter()
        .filter(move |entry| !hide_completed || !entry.completed)
}

pub fn quests(panel: &QuestPanel, hide_completed: bool) -> Projection {
    let visible: Vec<_> = visible_quests(panel, hide_completed).collect();
    let line = panel.journal_line();
    let rows = visible
        .iter()
        .map(|entry| Row {
            id: RowId::Quest(entry.quest_index),
            label: format!(
                "{}{}",
                panel.title(entry.quest_index),
                if entry.completed {
                    labels::caption(" (completed)")
                } else {
                    ""
                }
            ),
            completed: entry.completed,
            selected: line.is_some_and(|line| line.quest_index == entry.quest_index),
            pinned: panel.pinned.contains(&entry.quest_index),
            hidden: panel.hidden.contains(&entry.quest_index),
        })
        .collect();
    let missions = line
        .map(|line| {
            line.missions
                .iter()
                .map(|mission| Row {
                    id: RowId::Mission(line.quest_index, mission.mission_index),
                    label: format!(
                        "{}{}{}",
                        mission.name,
                        if mission.done {
                            labels::caption(" (completed)")
                        } else {
                            ""
                        },
                        if panel.mission_removals.contains(&quest_log::TrackedMission {
                            quest_index: line.quest_index,
                            mission_index: mission.mission_index,
                        }) {
                            labels::caption(" (marked for removal)")
                        } else if panel.state.mission_tracking
                            && panel.confirmed_missions().any(|pair| {
                                pair.quest_index == line.quest_index
                                    && pair.mission_index == mission.mission_index
                            })
                        {
                            labels::caption(" (tracked)")
                        } else {
                            ""
                        }
                    ),
                    completed: mission.done,
                    selected: panel.mission == Some(mission.mission_index),
                    pinned: false,
                    hidden: false,
                })
                .collect()
        })
        .unwrap_or_default();
    let detail = if !panel.state.selected {
        labels::caption("Quest log unavailable in this session.").into()
    } else if let Some(line) = line {
        line.missions
            .iter()
            .find(|mission| Some(mission.mission_index) == panel.mission)
            .map_or_else(
                || {
                    format!(
                        "{}{}\n{}",
                        panel.title(line.quest_index),
                        if line.completed {
                            labels::caption(" (completed)")
                        } else {
                            ""
                        },
                        labels::caption("Select a mission to read its journal entry.")
                    )
                },
                |mission| format!("{}\n\n{}", mission.name, mission.text),
            )
    } else {
        labels::caption("Select a quest to read its missions.").into()
    };
    let status = if panel.request_busy || panel.state.refusal.is_some() {
        quest_log::panel_text(panel)
            .lines()
            .nth(1)
            .unwrap_or("Quest request refused; refresh the list.")
            .to_owned()
    } else if panel.pending_query.is_some()
        || panel.pending_missions.is_some()
        || !panel.wishes.is_empty()
    {
        labels::caption("Waiting for server confirmation…").into()
    } else if let Some(cap) = panel
        .tracker
        .mission_cap()
        .filter(|_| !panel.mission_removals.is_empty())
    {
        let remaining = panel
            .confirmed_missions()
            .count()
            .saturating_sub(panel.mission_removals.len());
        let excess = remaining.saturating_sub(cap);
        if excess == 0 {
            labels::caption("Applying staged removals…").into()
        } else {
            let plural = if excess == 1 { "" } else { "s" };
            if labels::polish() {
                format!("Liczba misji do usunięcia: {excess}. Limit: {cap}.")
            } else {
                format!("Untrack {excess} more mission{plural} to keep {cap}.")
            }
        }
    } else {
        String::new()
    };
    Projection {
        rows,
        missions,
        detail,
        tracker: labels::tracker_text(panel),
        status,
        title: line.map_or_else(
            || labels::caption("No quest line selected").into(),
            |line| panel.title(line.quest_index),
        ),
        completed: panel.state.list.iter().filter(|q| q.completed).count(),
        hidden: (panel.state.list.iter())
            .filter(|q| panel.hidden.contains(&q.quest_index))
            .count(),
        tracked: line.is_some_and(|line| tracked(panel, line)),
    }
}
