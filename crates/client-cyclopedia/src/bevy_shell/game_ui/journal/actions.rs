use super::*;
use oteryn_client_ui::quest_log::{self, QuestLogQuery};

#[derive(Default)]
pub struct Values {
    pub search: String,
}
pub fn values(fields: &Query<(Entity, &Field, &EditableText)>) -> Values {
    let mut values = Values::default();
    for (_, field, text) in fields {
        match field {
            Field::Search => values.search = text.value().to_string(),
        }
    }
    values
}
pub fn perform(owner: &mut HostOwner, state: &mut State, action: Action, values: &Values) -> bool {
    if owner.generation() != action.key.generation
        || state.key != Some(action.key)
        || owner.input_locked()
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
            }
            Kind::QuestTracker => {
                if link.quest_tracker_visible() {
                    link.quest_close_tracker();
                } else {
                    link.open_quest_tracker();
                }
            }
            Kind::ShowHidden => {
                link.quest_toggle_hidden_filter();
            }
            Kind::Completed => {
                state.hide_completed = !state.hide_completed;
            }
            Kind::Refresh => return link.quest_request(&QuestLogQuery::ListOnly),
            Kind::Search | Kind::SortBy(_) => {
                if values.search.len() > 512 || values.search.contains('\0') {
                    state.validation_error = Some(ValidationError::SearchTooLong);
                    return false;
                }
                let sort = if let Kind::SortBy(sort) = action.kind {
                    sort
                } else {
                    quest.list_sort
                };
                link.quest_list_options(&values.search, sort);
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
