use super::*;
use crate::play::feature_0287_actor_spell_catalog::view::{
    SPELLBOOK_GROUPS, SPELLBOOK_VOCATIONS, SpellbookFilter,
};
use oteryn_client_ui::quest_log::{self, QuestLogQuery, QuestSort};

#[derive(Default)]
pub(super) struct Values {
    pub search: String,
    pub minimum: String,
    pub maximum: String,
}
pub(super) fn values(fields: &Query<(Entity, &Field, &EditableText)>) -> Values {
    let mut values = Values::default();
    for (_, field, text) in fields {
        let target = match field {
            Field::Search => &mut values.search,
            Field::Minimum => &mut values.minimum,
            Field::Maximum => &mut values.maximum,
        };
        *target = text.value().to_string();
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
    let displayed_spell = |id| {
        book.visible_entries()
            .any(|(_, entry)| entry.spell.cast_index == id)
    };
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
            if book.selected {
                if !displayed_spell(id) {
                    return false;
                }
            } else if !link.spell_catalog_select(id) {
                return false;
            }
            state.selected_spell = Some(id);
            return true;
        }
        Kind::LearnedOnly => {
            return action.key.tab == Tab::Spells && link.spellbook_toggle_learned_only();
        }
        Kind::Track => {
            return link
                .quest_toggle_displayed_tracking(state.displayed_quest, state.displayed_mission);
        }

        Kind::Cast => {
            if action.key.tab != Tab::Spells {
                return false;
            }
            let id = if book.selected {
                state
                    .selected_spell
                    .or_else(|| {
                        book.visible_entries()
                            .next()
                            .map(|(_, entry)| entry.spell.cast_index)
                    })
                    .filter(|id| displayed_spell(*id))
            } else {
                catalogue.selected_spell().map(|spell| spell.cast_index)
            };
            let Some(id) = id.and_then(std::num::NonZeroU32::new) else {
                return false;
            };
            link.request_combat(crate::combat_input::CombatCommand::Cast(id));
            return true;
        }
        Kind::Assign(slot) => {
            let id = if book.selected {
                state.selected_spell.filter(|id| displayed_spell(*id))
            } else {
                catalogue.selected_spell().map(|spell| spell.cast_index)
            };
            return id.is_some_and(|id| link.assign_spell_slot(slot, Some(id)));
        }
        Kind::Previous | Kind::Next => {
            let next = matches!(action.kind, Kind::Next);
            if action.key.tab == Tab::Quests {
                let Some((shown, pages)) = state.displayed_quest_page else {
                    return false;
                };
                if state.quest_page.min(pages - 1) != shown {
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
            if book.selected {
                return state.displayed_spellbook_page.as_ref().is_some_and(
                    |(filter, page, total)| link.spellbook_page(filter, *page, *total, next),
                );
            }
            return state
                .displayed_catalogue
                .as_ref()
                .is_some_and(|displayed| link.spell_catalog_page(displayed, next));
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
    let own_vocation = if matches!(action.kind, Kind::MyVocation) {
        let panel = link.cyclopedia_character_panel();
        if !panel.selected || !panel.extensions.vocation {
            state.validation_error = Some(ValidationError::VocationUnavailable);
            return false;
        }
        let Some(id) = panel.own_vocation_id else {
            link.cyclopedia_character_request(
                oteryn_client_ui::cyclopedia_character::Intent::OwnVocation,
            );
            return false;
        };
        Some(id)
    } else {
        None
    };
    if !book.selected {
        if !matches!(
            action.kind,
            Kind::Search
                | Kind::Refresh
                | Kind::MyVocation
                | Kind::Vocation
                | Kind::Group
                | Kind::Premium
        ) {
            return false;
        }
        let mut vocation = catalogue.vocation.clone();
        let mut group = catalogue.group;
        let mut learned = catalogue.learned_only;
        if let Some(id) = own_vocation {
            let Some(name) = id.checked_sub(1).and_then(|index| {
                oteryn_client_ui::spell_catalog::VOCATIONS.get(usize::from(index))
            }) else {
                return false;
            };
            vocation = (vocation.as_deref() != Some(*name)).then(|| (*name).to_owned());
        } else if matches!(action.kind, Kind::Vocation) {
            let choices = oteryn_client_ui::spell_catalog::VOCATIONS;
            vocation = match vocation
                .as_deref()
                .and_then(|v| choices.iter().position(|c| *c == v))
            {
                Some(index) => choices.get(index + 1).map(|v| (*v).to_owned()),
                None => Some(choices[0].to_owned()),
            };
        } else if matches!(action.kind, Kind::Group) {
            let mut groups: Vec<_> = catalogue
                .catalog
                .entries()
                .iter()
                .flat_map(|entry| entry.cooldown_groups.iter().copied())
                .collect();
            groups.sort_unstable();
            groups.dedup();
            group = match group.and_then(|g| groups.iter().position(|candidate| *candidate == g)) {
                Some(index) => groups.get(index + 1).copied(),
                None => groups.first().copied(),
            };
        } else if matches!(action.kind, Kind::Premium) {
            learned = !learned;
        }
        return link.spell_catalog_search(
            &values.search,
            &values.maximum,
            &group.map(|g| g.to_string()).unwrap_or_default(),
            learned,
            vocation.as_deref().unwrap_or(""),
        );
    }
    let Some(minimum) = number(&values.minimum) else {
        state.validation_error = Some(ValidationError::MinimumLevel);
        return false;
    };
    let Some(maximum) = number(&values.maximum) else {
        state.validation_error = Some(ValidationError::MaximumLevel);
        return false;
    };
    let mut filter = SpellbookFilter {
        search: values.search.clone(),
        min_level: minimum,
        max_level: maximum,
        ..book.filter
    };
    match action.kind {
        Kind::Castable => {
            let Some(level) = link.spellbook_actor_level() else {
                state.validation_error = Some(ValidationError::ActorLevelUnavailable);
                return false;
            };
            filter.min_level = 0;
            filter.max_level = if book.filter.max_level == level {
                0
            } else {
                level
            };
        }
        Kind::MyVocation => {
            let Some(vocation) = own_vocation else {
                return false;
            };
            filter.vocation = if filter.vocation == vocation {
                0
            } else {
                vocation
            };
        }
        Kind::Vocation => {
            filter.vocation = ((usize::from(filter.vocation) + 1) % SPELLBOOK_VOCATIONS.len()) as u8
        }
        Kind::Premium => filter.premium = (filter.premium + 1) % 3,
        Kind::Group => {
            filter.group = ((usize::from(filter.group) + 1) % SPELLBOOK_GROUPS.len()) as u8
        }
        Kind::Search | Kind::Refresh => {}
        _ => return false,
    }
    if !filter.valid() {
        state.validation_error = Some(ValidationError::InvalidSpellFilter);
        return false;
    }
    link.spellbook_request(filter, 0)
}
fn number(value: &str) -> Option<u32> {
    if value.trim().is_empty() {
        Some(0)
    } else {
        value.trim().parse().ok()
    }
}

#[cfg(test)]
#[path = "mission_tracking_tests.rs"]
mod mission_tracking_tests;

#[cfg(test)]
#[path = "quest_test_session.rs"]
mod quest_test_session;
