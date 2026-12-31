use super::*;

impl HostOwner {
    pub fn open_graphics(&mut self) {
        if self.phase == Phase::Closed {
            return;
        }
        if self.modal_active() {
            return;
        }
        self.begin_options_draft();
    }

    /// The entry header can open Options while its account form or character picker is on screen.
    pub fn open_entry_options(&mut self) {
        if self.phase != Phase::Closed
            && !self.settings.open
            && (self.login.visible
                || self.selection.pending().is_some()
                || self.selection.topology_pending().is_some())
        {
            self.begin_options_draft();
        }
    }

    fn begin_options_draft(&mut self) {
        self.reset_input();
        self.settings.open = true;
        // What an earlier change said is no answer to this window.
        if self.settings.feedback == oteryn_client_ui::localization::tr("Applied and saved") {
            self.settings.feedback.clear();
        }
        self.draft = Some(Draft {
            scope: self.scope,
            values: self.settings.preferences.clone(),
            baseline: self.settings.preferences.clone(),
            edited: false,
        });
    }
    /// Global's ShowOptionsHotkeys: the options window, opened on its hotkey page.
    pub fn show_hotkey_options(&mut self) {
        self.open_graphics();
        if self.draft.is_some() {
            self.hotkey_options += 1;
        }
    }
    pub fn edit(&mut self, edit: impl FnOnce(&mut GraphicsDraft)) {
        let Some(mut graphics) = self.preferences_draft().map(GraphicsDraft::from) else {
            return;
        };
        edit(&mut graphics);
        self.edit_preferences(|values| {
            values.graphics.fullscreen = graphics.fullscreen;
            values.graphics.vsync = graphics.vsync;
            values.graphics.integer_scaling = graphics.integer_scaling;
        });
    }
    pub fn preferences_draft(&self) -> Option<&ReferencePreferences> {
        self.draft.as_ref().map(|draft| &draft.values)
    }
    pub fn edit_preferences(&mut self, edit: impl FnOnce(&mut ReferencePreferences)) {
        if let Some(draft) = &mut self.draft {
            edit(&mut draft.values);
            draft.edited = true;
            self.settings.feedback.clear();
        }
    }
    /// Whether an edit waits that may take effect at once. Leaving the remembered sign-in needs
    /// Apply or OK, and the other edits wait with it.
    pub fn edits_ready(&self) -> bool {
        let before = self.settings.preferences.miscellaneous;
        self.draft.as_ref().is_some_and(|draft| {
            let after = draft.values.miscellaneous;
            draft.edited
                && !(before.stay_logged_in && !after.stay_logged_in)
                && !(before.remember_device && !after.remember_device)
        }) && self.forget_intent.is_none()
            && !self.settings.preference_transfer_pending()
    }
    /// `setOption` of OTClient's `client_options/options.lua`: an edit takes effect at once. The
    /// message of the edit stays, with the error if the options could not be saved.
    pub fn apply_edits(&mut self) {
        let Some(draft) = self.draft.as_mut().filter(|draft| draft.edited) else {
            return;
        };
        draft.edited = false;
        let note = std::mem::take(&mut self.settings.feedback);
        self.apply(false);
        if note.is_empty() {
            return;
        }
        let saved = self.settings.preference_save_pending()
            || self.settings.feedback == oteryn_client_ui::localization::tr("Applied and saved");
        self.settings.feedback = if saved {
            note
        } else {
            format!("{note}. {}", self.settings.feedback)
        };
    }
    pub fn cancel(&mut self) {
        self.reset_input();
        self.draft = None;
        self.settings.open = false;
    }
    pub fn apply(&mut self, close: bool) {
        if self.forget_intent.is_some() {
            return;
        }
        if self.settings.preference_transfer_pending() {
            self.settings.feedback =
                "Wait for the options transfer to finish before applying edits.".into();
            return;
        }
        // The player plays on beside the open options: a hotkey may have changed a preference.
        if self.draft.as_ref().is_some_and(|draft| {
            draft.baseline != self.settings.preferences && draft.values.validate().is_ok()
        }) {
            self.rebase_transferred_preferences();
        }
        let Some(draft) = self.draft.take() else {
            return;
        };
        if draft.scope != self.scope || self.phase == Phase::Closed {
            self.settings.open = false;
            return;
        }
        // The retained owner alone validates, saves and installs preferences. Invalid edits
        // remain in the transient draft; a disk failure still accepts the live values.
        let before = self.settings.preferences.miscellaneous;
        let after = draft.values.miscellaneous;
        let forget = before.stay_logged_in && !after.stay_logged_in
            || before.remember_device && !after.remember_device;
        if forget && draft.values.validate().is_ok() {
            self.forget_for_options(draft, close);
            return;
        }
        self.apply_draft(draft, close);
    }

    pub(super) fn apply_draft(&mut self, draft: Draft, close: bool) {
        // The live values may differ from the draft after an accepted apply (startup engine,
        // impact records), so only a refusal keeps the draft.
        if !self.settings.accept(draft.values.clone()) {
            self.draft = Some(draft);
            return;
        }
        if close {
            self.settings.open = false;
        } else {
            // The window stays open and says how the save went.
            let said = std::mem::take(&mut self.settings.feedback);
            self.begin_options_draft();
            self.settings.feedback = said;
        }
    }
    pub(super) fn rebase_transferred_preferences(&mut self) {
        if let Some(draft) = &mut self.draft {
            let mut restored = self.settings.preferences.clone();
            if draft.values.miscellaneous != draft.baseline.miscellaneous {
                restored.miscellaneous = draft.values.miscellaneous;
            }
            match restored.rebase_edits(&draft.baseline, &draft.values) {
                Ok(()) => {
                    draft.baseline = self.settings.preferences.clone();
                    draft.values = restored;
                }
                Err(error) => {
                    self.settings.feedback =
                        format!("Could not carry draft edits across the transfer: {error}");
                    draft.baseline = self.settings.preferences.clone();
                    draft.values = self.settings.preferences.clone();
                }
            }
        }
    }
}

#[cfg(test)]
#[test]
fn restore_carries_only_edited_draft_fields_forward() -> Result<(), Box<dyn std::error::Error>> {
    use std::time::{Duration, Instant};

    bevy_tasks::IoTaskPool::get_or_init(|| {
        bevy_tasks::TaskPoolBuilder::new().num_threads(1).build()
    });
    let fixture = tempfile::tempdir()?;
    let path = fixture.path().join("preferences.json");
    let saved = ReferencePreferences {
        audio_device: "From backup".into(),
        ..Default::default()
    };
    crate::play::PreferenceStore::export_to(&saved, &path.with_extension("backup.json"))?;
    let mut owner = HostOwner::new(Some(path.clone()))?;
    owner.settings.use_background_preferences();
    owner.open_graphics();
    owner.settings.restore_backup()?;
    owner.edit_preferences(|draft| draft.graphics.fullscreen = true);
    owner.apply(false);
    assert!(
        owner
            .preferences_draft()
            .ok_or("draft")?
            .graphics
            .fullscreen
    );
    let deadline = Instant::now() + Duration::from_secs(3);
    while owner.settings.preference_save_pending() && Instant::now() < deadline {
        owner.poll([800, 600]);
        std::thread::yield_now();
    }
    assert!(!owner.settings.preference_save_pending());
    assert_eq!(
        owner.preferences_draft().ok_or("draft")?.audio_device,
        saved.audio_device
    );
    owner.apply(false);
    while owner.settings.preference_save_pending() && Instant::now() < deadline {
        owner.poll([800, 600]);
        std::thread::yield_now();
    }
    let actual = crate::play::PreferenceStore::read_transfer(&path)?;
    assert!(actual.graphics.fullscreen);
    assert_eq!(actual.audio_device, saved.audio_device);
    Ok(())
}

#[test]
fn entry_header_can_apply_options_and_return_to_the_same_account_form()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let mut owner = HostOwner::new(Some(dir.path().join("preferences.json")))?;
    owner.request_login();
    owner.open_graphics();
    assert!(owner.preferences_draft().is_none());
    owner.open_entry_options();
    assert!(owner.preferences_draft().is_some() && owner.login.visible);
    owner.apply(false);
    assert!(owner.preferences_draft().is_some());
    owner.cancel();
    assert!(owner.preferences_draft().is_none() && owner.login.visible);
    Ok(())
}
