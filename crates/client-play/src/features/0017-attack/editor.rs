//! What the menus of the battle lists change: a new name, one more list, and a list that is
//! cleared or closed (`BattleListInstance` of game_battle/battle.lua).
use super::preferences::{
    BattleListPreferences, MAX_NAME_CHARS, has_default_name, next_edit, validate_lists,
};
use crate::play::{
    PlayLink,
    mailbox::{Mailbox, lock},
};

enum Change {
    Name(String),
    Add,
    Remove,
    Clear,
}

impl PlayLink {
    /// Asks for a new name of the active list.
    pub fn battle_list_name_edit(&self) {
        lock(&self.mailbox).battle_lists.naming = true;
    }
    /// The name to start from while the player names the active list. A list without a name of
    /// its own starts from nothing.
    pub fn battle_list_naming(&self) -> Option<String> {
        let mailbox = lock(&self.mailbox);
        let lists = &mailbox.battle_lists;
        if !lists.naming {
            return None;
        }
        let list = lists.preferences.get(lists.active)?;
        Some(if has_default_name(lists.active, &list.name) {
            String::new()
        } else {
            list.name.clone()
        })
    }
    /// Ends the question for a name. Without an answer the list keeps its name; an empty one
    /// gives the list its first name back.
    pub fn battle_list_named(&self, answer: Option<&str>) {
        let mut mailbox = lock(&self.mailbox);
        if std::mem::take(&mut mailbox.battle_lists.naming)
            && let Some(name) = answer
        {
            change(&mut mailbox, Change::Name(name.to_owned()));
        }
    }
    /// Adds a list and makes it the active one.
    pub fn battle_list_add(&self) {
        change(&mut lock(&self.mailbox), Change::Add);
    }
    pub fn battle_list_clear(&self, index: usize) {
        self.battle_list_change(index, Change::Clear);
    }
    pub fn battle_list_remove(&self, index: usize) {
        self.battle_list_change(index, Change::Remove);
    }
    fn battle_list_change(&self, index: usize, wanted: Change) {
        if self.battle_select_list(index) {
            change(&mut lock(&self.mailbox), wanted);
        }
    }
    /// The battle lists the session holds now.
    #[cfg(any(test, feature = "test-support"))]
    pub fn battle_list_preferences(&self) -> Vec<BattleListPreferences> {
        lock(&self.mailbox).battle_lists.preferences.clone()
    }
}

/// A list as the player gets it from the menu.
fn fresh() -> BattleListPreferences {
    BattleListPreferences {
        name: tr!("Battle List").into(),
        ..Default::default()
    }
}

fn change(mailbox: &mut Mailbox, wanted: Change) {
    let state = &mut mailbox.battle_lists;
    let mut candidate = state.preferences.clone();
    let mut selected = state.active.min(candidate.len().saturating_sub(1));
    let mut closed = None;
    match wanted {
        Change::Name(name) => {
            let Some(list) = candidate.get_mut(selected) else {
                return;
            };
            let name: String = name
                .trim()
                .chars()
                .filter(|letter| !letter.is_control())
                .take(MAX_NAME_CHARS)
                .collect();
            list.name = if name.is_empty() { fresh().name } else { name };
        }
        Change::Add if candidate.len() < 4 => {
            candidate.push(fresh());
            selected = candidate.len() - 1;
        }
        Change::Add => {
            mailbox.battle.feedback = Some(tr!("At most four battle lists"));
            return;
        }
        Change::Remove if candidate.len() > 1 => {
            candidate.remove(selected);
            closed = Some(selected);
            selected = selected.min(candidate.len() - 1);
        }
        Change::Remove => {
            mailbox.battle.feedback = Some(tr!("Keep at least one battle list"));
            return;
        }
        // The first list has no such entry in its menu.
        Change::Clear if selected > 0 => candidate[selected] = fresh(),
        Change::Clear => return,
    }
    if validate_lists(&candidate) {
        state.preferences = candidate;
        state.closed.extend(closed);
        state.active = selected;
        state.dirty = true;
        state.edit = next_edit();
        // The lists themselves show what has changed.
        mailbox.battle.feedback = None;
    }
}
