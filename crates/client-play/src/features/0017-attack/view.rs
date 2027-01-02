#[path = "editor.rs"]
mod editor;
#[path = "metadata.rs"]
mod metadata;
use crate::play::{PlayLink, mailbox::lock};
#[path = "preferences.rs"]
mod preferences;
#[cfg(any(test, feature = "test-support", bevy_shell))]
pub use preferences::BattleSort;
#[cfg(bevy_shell)]
pub use preferences::health;
pub(crate) use preferences::next_edit;
pub use preferences::{
    BattleListPreferences, BattleListsState, GuildFilter, default_lists, has_default_name,
    validate_lists,
};
#[cfg(bevy_shell)]
impl crate::play::PlayView {
    /// The place in Tibia's strip of guild emblems of the one beside this player, from 1.
    pub fn guild_emblem(&self, entity: oteryn_session::EntityRef) -> Option<u8> {
        oteryn_client_ui::guild_emblem::emblem_of(&self.guild_emblems, entity)
            .map(|emblem| emblem as u8)
    }
}
impl PlayLink {
    pub fn battle_panel(&self) -> oteryn_client_ui::battle::BattlePanel {
        let mut panel = lock(&self.mailbox).battle.clone();
        panel.combat = panel.shown();
        panel
    }

    /// Whether the server itself names this target; a click that waits for its answer does not.
    #[cfg(any(bevy_shell, test, feature = "test-support"))]
    pub fn attack_confirmed(&self, target: oteryn_session::EntityRef) -> bool {
        lock(&self.mailbox)
            .battle
            .combat
            .is_some_and(|combat| combat.target == Some(target))
    }

    /// A native list edit wins once; otherwise the saved settings drive the list windows.
    pub fn sync_battle_lists(
        &self,
        saved: &mut Vec<BattleListPreferences>,
        saved_edit: u64,
    ) -> Option<u64> {
        let mut active = lock(&self.mailbox).battle_lists.active;
        self.sync_battle_list_state(saved, &mut active, saved_edit)
    }
    pub fn battle_select_list(&self, active: usize) -> bool {
        lock(&self.mailbox).battle_lists.select(active)
    }
    pub fn active_battle_list(&self) -> usize {
        lock(&self.mailbox).battle_lists.active
    }
    /// The lists that were closed since the last call, in that order, once the saved settings
    /// hold the lists that are left.
    #[cfg(bevy_shell)]
    pub fn take_closed_battle_lists(&self) -> Vec<usize> {
        let mut mailbox = lock(&self.mailbox);
        let lists = &mut mailbox.battle_lists;
        if lists.dirty {
            Vec::new()
        } else {
            std::mem::take(&mut lists.closed)
        }
    }
    pub fn sync_battle_list_state(
        &self,
        saved: &mut Vec<BattleListPreferences>,
        active: &mut usize,
        saved_edit: u64,
    ) -> Option<u64> {
        let mut mailbox = lock(&self.mailbox);
        let lists = &mut mailbox.battle_lists;
        if lists.dirty && lists.edit > saved_edit {
            saved.clone_from(&lists.preferences);
            *active = lists.active;
            lists.dirty = false;
            Some(lists.edit)
        } else {
            if lists.dirty {
                // The saved settings win, so no list was closed.
                lists.closed.clear();
            }
            lists.dirty = false;
            lists.preferences.clone_from(saved);
            lists.active = (*active).min(saved.len().saturating_sub(1));
            None
        }
    }
}
