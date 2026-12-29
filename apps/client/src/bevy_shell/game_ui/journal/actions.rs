use super::*;
use oteryn_client_ui::quest_log::{self, QuestLogQuery, QuestSort};

#[derive(Default)]
pub(super) struct Values {
    pub search: String,
}
pub(super) fn values(fields: &Query<(Entity, &Field, &EditableText)>) -> Values {
    let mut values = Values::default();
    for (_, field, text) in fields {
        match field {
            Field::Search => values.search = text.value().to_string(),
        }
    }
    values
}
pub(super) fn perform(
    owner: &mut HostOwner,
    state: &mut State,
    action: Action,
    values: &Values,
) -> bool {
    if owner.generation() != action.key.generation
        || state.key != Some(action.key)
        || owner.modal_active()
    {
        return false;
    }
    let Some(play) = &owner.play else {
        return false;
    };
    let link = &play.link;
    let quest = link.quest_panel();
    let book = link.spellbook_state();
    let catalogue = link.spell_catalog_panel();
    let visible = match action.key.tab {
        Tab::Quests => quest.open,
        Tab::Spells => book.open || catalogue.open || catalogue.archive_open,
    };
    if !visible {
        return false;
    }
    state.validation_error = None;
    // A spell of an earlier page stays in the list while the next one arrives.
    let archived = &state.archive;
    let listed = |id| {
        archived.lists(id)
            || book
                .visible_entries()
                .any(|(_, entry)| entry.spell.cast_index == id)
            || !book.selected
                && catalogue
                    .visible_spells()
                    .any(|spell| spell.cast_index == id)
    };
    let selected_spell = state.selected_spell.filter(|id| listed(*id));
    match action.kind {
        Kind::Quests => {
            open_quests(owner);
            return true;
        }
        Kind::Spells => {
            open_spells(owner);
            return true;
        }
        Kind::Close => {
            link.quest_set_open(false);
            link.spellbook_set_open(false);
            return true;
        }
        Kind::Quest(id) => {
            if let Some(query) = quest_log::quest_row_query(&quest, &[id], 0) {
                return link.quest_request(&query);
            }
            return false;
        }
        Kind::Mission(quest, mission) => return link.quest_select_mission(quest, mission),
        Kind::Spell(id) => {
            let listed = listed(id);
            return archive::select(link, &book, state, id, listed);
        }
        Kind::Track => {
            return link
                .quest_toggle_displayed_tracking(state.displayed_quest, state.displayed_mission);
        }

        Kind::Cast => {
            if action.key.tab != Tab::Spells {
                return false;
            }
            let Some(id) = selected_spell.and_then(std::num::NonZeroU32::new) else {
                return false;
            };
            link.request_combat(crate::combat_input::CombatCommand::Cast(id));
            return true;
        }
        Kind::Assign(slot) => {
            return selected_spell.is_some_and(|id| link.assign_spell_slot(slot, Some(id)));
        }
        Kind::Previous | Kind::Next => {
            let next = matches!(action.kind, Kind::Next);
            let Some((shown, pages)) = state.displayed_quest_page else {
                return false;
            };
            if action.key.tab != Tab::Quests || state.quest_page.min(pages - 1) != shown {
                return false;
            }
            let last = model::visible_quests(&quest, state.hide_completed)
                .count()
                .div_ceil(model::QUEST_PAGE_SIZE)
                .saturating_sub(1);
            let target = if next {
                shown.saturating_add(1)
            } else {
                shown.saturating_sub(1)
            };
            state.quest_page = target.min(last);
            return true;
        }
        _ => {}
    }
    if action.key.tab == Tab::Quests {
        match action.kind {
            Kind::ClearTracker | Kind::CleanTracker => {
                return link.quest_clean_tracker(matches!(action.kind, Kind::CleanTracker));
            }
            Kind::Pin | Kind::HideQuest => {
                if !link.quest_toggle_mark(state.displayed_quest, matches!(action.kind, Kind::Pin))
                {
                    return false;
                }
                state.quest_page = 0;
                state.displayed_quest_page = None;
            }
            Kind::ShowHidden => {
                link.quest_toggle_hidden_filter();
                state.quest_page = 0;
                state.displayed_quest_page = None;
            }
            Kind::Completed => {
                state.hide_completed = !state.hide_completed;
                state.quest_page = 0;
                state.displayed_quest_page = None;
            }
            Kind::Refresh => return link.quest_request(&QuestLogQuery::ListOnly),
            Kind::Search | Kind::Sort => {
                if values.search.len() > 512 || values.search.contains('\0') {
                    state.validation_error = Some(ValidationError::SearchTooLong);
                    return false;
                }
                let sort = if matches!(action.kind, Kind::Sort) {
                    QuestSort::from_selection(
                        ((quest.list_sort.selection() + 1) % quest_log::QUEST_SORT_LABELS.len())
                            as isize,
                    )
                } else {
                    quest.list_sort
                };
                if quest.list_search != values.search || quest.list_sort != sort {
                    state.displayed_quest_page = None;
                }
                link.quest_list_options(&values.search, sort);
                state.quest_page = 0;
            }
            _ => return false,
        }
        return true;
    }
    archive::filter(
        link,
        (&book, &catalogue),
        state,
        action.kind,
        &values.search,
    )
}

#[cfg(test)]
#[path = "mission_tracking_tests.rs"]
mod mission_tracking_tests;

#[cfg(test)]
#[path = "quest_test_session.rs"]
mod quest_test_session;
