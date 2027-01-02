use super::settings_actions::PreferenceSaveCompletion;
use super::*;

impl SettingsState {
    pub fn use_background_preferences(&mut self) {
        self.background_preferences = true;
    }

    pub fn preference_transfer_pending(&self) -> bool {
        self.store.as_ref().is_some_and(PreferenceStore::replacing)
    }

    #[cfg(bevy_shell)]
    pub fn preference_save_pending(&self) -> bool {
        self.store.as_ref().is_some_and(PreferenceStore::saving) || self.session_save.is_some()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn active_preference_write_finished(&self) -> bool {
        self.store
            .as_ref()
            .is_none_or(PreferenceStore::background_write_finished)
    }

    #[cfg(bevy_shell)]
    pub fn poll_background_save(&mut self) -> PreferenceSaveCompletion {
        let mut completion = PreferenceSaveCompletion::default();
        let mut failure = None;
        let mut saved = false;
        let loading = self.store.as_ref().is_some_and(PreferenceStore::loading);
        let mut load_failed = false;
        let mut unchanged = false;
        let replacing = self.preference_transfer_pending();
        if let Some(results) = self
            .store
            .as_mut()
            .and_then(PreferenceStore::poll_background_save)
        {
            if let Some(mut restored) = results
                .iter()
                .rev()
                .find_map(|result| result.as_ref().ok()?.as_ref())
                .cloned()
            {
                completion.replaced = true;
                if loading {
                    restored.miscellaneous = self.preferences.miscellaneous;
                    if let Some(engine) = self.preferences.miscellaneous.startup_engine {
                        restored.graphics.engine = engine;
                    }
                    self.accept_replaced(restored);
                } else if let Err(error) = self.accept_transferred(restored) {
                    failure = Some(io::Error::other(error));
                }
            }
            // The load is the first result; the saves queued behind it follow.
            load_failed = loading && results.first().is_some_and(Result::is_err);
            unchanged = replacing && !completion.replaced;
            if load_failed && !completion.replaced {
                let mut defaults = self.preferences.clone();
                defaults.keep_presentation(&ReferencePreferences::default());
                if let Some(engine) = defaults.miscellaneous.startup_engine {
                    defaults.graphics.engine = engine;
                }
                // The unreadable file stays as it is, so the choice holds for this session.
                if self.character.is_some()
                    && let Some(value) = self.picked_reconnect.take()
                {
                    defaults.game_window.auto_reconnect = value;
                }
                if let Some(store) = self.store.as_mut() {
                    store.show_while_loading(defaults.clone());
                }
                self.accept_replaced(defaults);
            }
            failure = failure.or_else(|| results.into_iter().find_map(Result::err));
            saved = self.session_save.is_none() && self.feedback == "Saving preferences…";
            if loading {
                self.take_picked_reconnect();
            }
        }
        self.outgoing_stores.retain_mut(|store| {
            if let Some(results) = store.poll_background_save() {
                let error = results.into_iter().find_map(Result::err);
                failure = failure.take().or(error);
            }
            store.saving()
        });
        if !self.store.as_ref().is_some_and(PreferenceStore::saving)
            && let Some(result) = self
                .session_save
                .as_mut()
                .and_then(bevy_tasks::futures::check_ready)
        {
            self.session_save = None;
            match result {
                Err(error) => failure = failure.or_else(|| Some(io::Error::other(error))),
                Ok(()) if self.feedback == "Saving preferences…" => saved = true,
                Ok(()) => {}
            }
        }
        if saved {
            self.feedback = tr!("Applied and saved").into();
        }
        if let Some(error) = failure {
            let message = if load_failed {
                lfmt!(
                    "Could not load these options; defaults are in use: {error}",
                    error = error
                )
            } else if unchanged {
                lfmt!("The options were not changed: {error}", error = error)
            } else {
                lfmt!(
                    "Applied for this session; could not save: {error}",
                    error = error
                )
            };
            self.feedback.clone_from(&message);
            completion.error = Some(message);
        }
        completion
    }

    pub fn local_preference_writes_pending(&self) -> bool {
        self.preference_save_pending() || self.outgoing_stores.iter().any(PreferenceStore::saving)
    }
}

/// Access for the writer tests in `store/background.rs`.
#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
impl SettingsState {
    pub(crate) fn store_for_test(&mut self) -> Option<&mut PreferenceStore> {
        self.store.as_mut()
    }

    pub(crate) fn persist_for_test(
        &mut self,
        preferences: &ReferencePreferences,
    ) -> Result<(), String> {
        self.persist_preferences(preferences)
    }
}
