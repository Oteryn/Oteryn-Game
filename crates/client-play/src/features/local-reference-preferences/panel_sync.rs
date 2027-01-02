use super::*;

impl SettingsState {
    pub fn sync_stash_preferences(&mut self, link: &crate::play::PlayLink) {
        let mut prefs = std::borrow::Cow::Borrowed(&self.preferences);
        if let Some(edit) = link.sync_stash_preferences(&mut prefs, self.stash_preferences_edit) {
            self.apply(prefs.into_owned());
            self.stash_preferences_edit = edit;
        }
    }

    pub fn sync_archive_bindings(&mut self, link: &crate::play::PlayLink) {
        if link.has_archive_bindings(&self.preferences.archive_bindings, self.archive_edit) {
            return;
        }
        let mut saved = self.preferences.archive_bindings.clone();
        if let Some(edit) = link.sync_archive_bindings(&mut saved, self.archive_edit) {
            let mut preferences = self.preferences.clone();
            preferences.archive_bindings = saved;
            self.apply(preferences);
            self.archive_edit = edit;
        }
    }

    pub fn sync_spellbook_filter(&mut self, link: &crate::play::PlayLink) {
        let mut saved = self.preferences.spellbook_filter.clone();
        if let Some(edit) = link.sync_spellbook_filter(&mut saved, self.spellbook_edit) {
            let mut preferences = self.preferences.clone();
            preferences.spellbook_filter = saved;
            self.apply(preferences);
            self.spellbook_edit = edit;
        }
    }

    pub fn sync_skills_layout(&mut self, link: &crate::play::PlayLink) {
        let mut saved = self.preferences.skills_layout.clone();
        if let Some(edit) = link.sync_skills_layout(&mut saved, self.skills_edit) {
            let mut preferences = self.preferences.clone();
            preferences.skills_layout = saved;
            self.apply(preferences);
            self.skills_edit = edit;
        }
    }

    pub fn sync_battle_lists(&mut self, link: &crate::play::PlayLink) {
        let mut lists = self.preferences.battle_lists.clone();
        let mut active = self.preferences.active_battle_list;
        if let Some(edit) = link.sync_battle_list_state(&mut lists, &mut active, self.battle_edit) {
            let mut preferences = self.preferences.clone();
            preferences.battle_lists = lists;
            preferences.active_battle_list = active;
            self.apply(preferences);
            self.battle_edit = edit;
        }
    }
}
