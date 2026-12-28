use super::*;
use crate::play::feature_0287_actor_spell_catalog::view::SpellbookState;
use oteryn_client_ui::quest_log::{self, QuestPanel};
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Row {
    pub id: RowId,
    pub label: String,
    pub selected: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RowId {
    Quest(u32),
    Mission(u32, u32),
    Spell(u32),
}
pub(super) struct Projection {
    pub rows: Vec<Row>,
    pub missions: Vec<Row>,
    pub detail: String,
    pub tracker: String,
    pub status: String,
    pub selected_spell: Option<u32>,
    pub quest_page: Option<(usize, usize)>,
}
fn page_caption() -> &'static str {
    if labels::polish() {
        "zaklęć · Strona"
    } else {
        "matching spells · Page"
    }
}
pub(super) fn project(
    tab: Tab,
    quest: &QuestPanel,
    book: &SpellbookState,
    catalogue: &oteryn_client_ui::spell_catalog::Panel,
    selected: Option<u32>,
    quest_page: usize,
) -> Projection {
    if tab == Tab::Quests {
        return quests(quest, quest_page, false);
    }
    if !book.selected {
        return catalogue_rows(catalogue);
    }
    let mut entries = book.visible_entries();
    let current = selected
        .and_then(|id| {
            entries
                .clone()
                .find(|(_, entry)| entry.spell.cast_index == id)
        })
        .or_else(|| entries.next());
    let selected_spell = current.map(|(_, entry)| entry.spell.cast_index);
    let rows = book
        .visible_entries()
        .map(|(_, entry)| Row {
            id: RowId::Spell(entry.spell.cast_index),
            label: format!("{}\n{}", entry.spell.name, entry.spell.words),
            selected: Some(entry.spell.cast_index) == selected_spell,
        })
        .collect();
    let status = if book.pending.is_some() {
        labels::caption("Loading spells; the last confirmed page is retained.").into()
    } else if !book.feedback.is_empty() {
        labels::caption(&book.feedback).to_owned()
    } else {
        book.page.as_ref().map_or_else(
            || labels::caption("No spellbook page received.").into(),
            |page| {
                if book.learned_only && labels::polish() {
                    return format!(
                        "Poznane na stronie: {} · Strona {} / {}",
                        book.visible_entries().count(),
                        page.page + 1,
                        usize::from(page.total).div_ceil(32).max(1)
                    );
                }
                if book.learned_only {
                    return book.learned_page_caption(page);
                }
                format!(
                    "{} {} {} / {}",
                    page.total,
                    page_caption(),
                    page.page + 1,
                    usize::from(page.total).div_ceil(32).max(1)
                )
            },
        )
    };
    Projection {
        rows,
        missions: Vec::new(),
        detail: labels::spell_detail(book, current, &status),
        tracker: String::new(),
        status,
        selected_spell,
        quest_page: None,
    }
}
pub(super) const QUEST_PAGE_SIZE: usize = 32;

pub(super) fn visible_quests(
    panel: &QuestPanel,
    hide_completed: bool,
) -> impl Iterator<Item = &quest_log::QuestListEntry> {
    quest_log::quest_rows(panel)
        .into_iter()
        .filter(move |entry| !hide_completed || !entry.completed)
}

pub(super) fn quests(panel: &QuestPanel, page: usize, hide_completed: bool) -> Projection {
    let visible: Vec<_> = visible_quests(panel, hide_completed).collect();
    let pages = visible.len().div_ceil(QUEST_PAGE_SIZE).max(1);
    let page = page.min(pages - 1);
    let line = panel.journal_line();
    let rows = visible
        .iter()
        .skip(page * QUEST_PAGE_SIZE)
        .take(QUEST_PAGE_SIZE)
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
            selected: line.is_some_and(|line| line.quest_index == entry.quest_index),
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
                    selected: panel.mission == Some(mission.mission_index),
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
    } else if panel.pending_query.is_some() || panel.pending_missions.is_some() {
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
    } else if labels::polish() {
        let completed = panel.state.list.iter().filter(|q| q.completed).count();
        let hidden = panel
            .state
            .list
            .iter()
            .filter(|q| panel.hidden.contains(&q.quest_index))
            .count();
        format!(
            "Zadania: {}   •   Ukończone: {completed}   •   Ukryte: {hidden}   •   Śledzone: {}   •   Strona {} / {pages}",
            visible.len(),
            panel.state.log.tracked.len(),
            page + 1
        )
    } else {
        let tracked = if panel.state.mission_tracking {
            format!("{} missions tracked", panel.state.log.tracked.len())
        } else {
            format!("{} tracked / 10", panel.state.log.tracked.len())
        };
        format!(
            "{} quests · {} completed · {} hidden · {} · Page {} / {}",
            visible.len(),
            panel.state.list.iter().filter(|q| q.completed).count(),
            panel
                .state
                .list
                .iter()
                .filter(|q| panel.hidden.contains(&q.quest_index))
                .count(),
            tracked,
            page + 1,
            pages
        )
    };
    Projection {
        rows,
        missions,
        detail,
        tracker: labels::tracker_text(panel),
        status,
        selected_spell: None,
        quest_page: Some((page, pages)),
    }
}
fn catalogue_rows(panel: &oteryn_client_ui::spell_catalog::Panel) -> Projection {
    let selected = panel.selected_spell();
    let selected_spell = selected.map(|entry| entry.cast_index);
    let count = panel.visible_spells().count();
    let rows = panel
        .visible_spells()
        .skip(panel.page * 16)
        .take(16)
        .map(|entry| Row {
            id: RowId::Spell(entry.cast_index),
            label: format!("{}\n{}", entry.name, entry.words),
            selected: Some(entry.cast_index) == selected_spell,
        })
        .collect();
    let detail = selected.map_or_else(
        || oteryn_client_ui::spell_catalog::panel_text(panel),
        |entry| {
            let mut text = if labels::polish() {
                format!(
                    "{}\n{}\n\nPoziom: {}\nMana: {}{}\nDusza: {}\nPoznane: {}\nDostępne teraz: {}",
                    entry.name,
                    entry.words,
                    entry.level,
                    entry.mana,
                    if entry.mana_percent { "%" } else { "" },
                    entry.soul,
                    labels::yes_no(entry.learned),
                    labels::yes_no(entry.available)
                )
            } else {
                format!(
                    "{}\n{}\n\nLevel: {}\nMana: {}{}\nSoul: {}\nLearned: {}\nAvailable now: {}",
                    entry.name,
                    entry.words,
                    entry.level,
                    entry.mana,
                    if entry.mana_percent { "%" } else { "" },
                    entry.soul,
                    entry.learned,
                    entry.available
                )
            };
            if let Some(info) = panel.info.get(&entry.cast_index) {
                text.push_str(&labels::spell_info(info));
            }
            text
        },
    );
    let status = if !panel.selected {
        labels::caption("Spell catalogue unavailable in this session.").into()
    } else if panel.filter_error {
        labels::caption("Check search and maximum level.").into()
    } else {
        format!(
            "{} {} {} / {}",
            count,
            page_caption(),
            panel.page + 1,
            count.div_ceil(16).max(1)
        )
    };
    Projection {
        rows,
        missions: Vec::new(),
        detail,
        tracker: String::new(),
        status,
        selected_spell,
        quest_page: None,
    }
}
