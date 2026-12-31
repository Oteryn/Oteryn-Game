use super::*;

#[cfg(all(test, target_os = "linux"))]
mod linux_tests;

enum ForgetAction {
    CancelLogin,
    CancelPicker(u64),
    SignOut,
    Options(Box<Draft>, bool),
}

pub struct PendingIntent {
    worker: std::thread::JoinHandle<Result<(), String>>,
    action: ForgetAction,
    scope: Scope,
    config: Option<crate::NativeLoginConfig>,
}

impl HostOwner {
    pub fn cancel_login(&mut self) {
        if self.phase == Phase::Closed {
            return;
        }
        if let Some(entry) = &mut self.entry {
            entry.cancel_browser_delivery();
        }
        // The wait before an automatic reconnect cancels like the attempt itself.
        if self.reconnect.waiting() || self.entry.as_ref().is_some_and(Reentry::can_cancel_entry) {
            self.queue_forget(ForgetAction::CancelLogin);
        } else {
            self.cancel_login_ui();
        }
    }

    fn cancel_login_ui(&mut self) {
        self.login.cancel_save();
        self.selection.cancel();
        self.services.cancel();
        if let Some(entry) = &mut self.entry {
            entry.cancel_entry();
        }
    }

    pub fn cancel_picker(&mut self, id: u64) {
        if self.selection.preview_active()
            || self
                .selection
                .pending()
                .is_some_and(|request| request.id == id && request.training_only())
        {
            self.selection
                .respond(id, crate::character_selection::SelectionAction::Cancel);
        } else {
            self.queue_forget(ForgetAction::CancelPicker(id));
        }
    }

    pub fn sign_out_device(&mut self) {
        if self.play.is_none() && self.forget_intent.is_none() {
            self.login.cancel_save();
            self.configure_offline_forget();
            self.queue_forget(ForgetAction::SignOut);
        }
    }

    pub(super) fn forget_for_options(&mut self, draft: Draft, close: bool) {
        self.configure_offline_forget();
        self.queue_forget(ForgetAction::Options(Box::new(draft), close));
    }

    /// The edits accepted with a device opt-out wait for its writer. When the character leaves or
    /// the client closes first, they go to that character's options now.
    pub(super) fn keep_waiting_edits(&mut self) {
        let Some(PendingIntent {
            action: ForgetAction::Options(draft, _),
            ..
        }) = &self.forget_intent
        else {
            return;
        };
        if draft.scope != self.scope {
            return;
        }
        let mut values = self.settings.preferences.clone();
        if values.rebase_edits(&draft.baseline, &draft.values).is_err() {
            return;
        }
        // The opt-out itself is recorded by the writer.
        values.miscellaneous = crate::play::MiscellaneousPreferences {
            remember_device: values.miscellaneous.remember_device,
            stay_logged_in: values.miscellaneous.stay_logged_in,
            ..draft.values.miscellaneous
        };
        self.settings.accept(values);
    }

    fn configure_offline_forget(&mut self) {
        if self.phase == Phase::Offline
            && let Ok(config) = self.login.form.settings.config()
            && let Some(entry) = &mut self.entry
        {
            entry.configure(config);
        }
    }

    fn queue_forget(&mut self, action: ForgetAction) {
        self.cancel_reconnect();
        if self.forget_intent.is_some() {
            return;
        }
        let config = self
            .entry
            .as_ref()
            .and_then(Reentry::config_for_forget)
            .cloned();
        let retire_receipts =
            crate::play::feature_0195_weapon_proficiency::protocol::receipt::device_receipt_retirement();
        if config.is_none() && self.preferences_path.is_none() {
            retire_receipts();
            self.settings.finish_device_opt_out();
            self.apply_forget(action);
            return;
        }
        let record_opt_out = self.settings.record_device_opt_out();
        let worker_config = config.clone();
        let picker = matches!(action, ForgetAction::CancelPicker(_));
        match std::thread::Builder::new()
            .name("device-forget".into())
            .spawn(move || {
                if let Some(config) = worker_config {
                    if picker {
                        config.record_picker_opt_out(retire_receipts)?;
                    } else {
                        config
                            .device_sessions
                            .block_remembered()
                            .map_err(|error| error.to_string())?;
                        retire_receipts();
                    }
                    record_opt_out()
                } else {
                    record_opt_out()?;
                    retire_receipts();
                    Ok(())
                }
            }) {
            Ok(worker) => {
                self.selection.pause_responses(true);
                self.forget_intent = Some(PendingIntent {
                    worker,
                    action,
                    config,
                    scope: self.scope,
                })
            }
            Err(error) => self.forget_failed(action, error.to_string()),
        }
    }

    fn forget_failed(&mut self, action: ForgetAction, error: String) {
        // The login window hid itself on Cancel; the failure has to be seen.
        if matches!(action, ForgetAction::CancelLogin) {
            self.login.show();
        }
        if let ForgetAction::Options(draft, _) = action {
            // A draft of an ended scope has no dialog to return to.
            if draft.scope == self.scope {
                self.draft = Some(*draft);
            } else if self.draft.is_none() {
                self.settings.open = false;
            }
        }
        let message = lfmt!("Could not record device sign-out: {}", error);
        self.settings.feedback.clone_from(&message);
        self.login.form.feedback(message);
    }

    pub(super) fn forget_worker_running(&self) -> bool {
        self.forget_intent
            .as_ref()
            .is_some_and(|intent| !intent.worker.is_finished())
    }

    pub(super) fn finish_forget_intent(&mut self) {
        if let Some(intent) = self.forget_intent.take() {
            let result = intent
                .worker
                .join()
                .unwrap_or_else(|_| Err("Device writer stopped".into()));
            self.selection.pause_responses(false);
            if let Err(error) = result {
                self.forget_failed(intent.action, error);
                return;
            }

            self.settings.finish_device_opt_out();
            let current = if let Some(forgotten) = intent.config {
                let current = self
                    .entry
                    .as_ref()
                    .and_then(Reentry::config_for_forget)
                    .is_some_and(|config| {
                        std::sync::Arc::ptr_eq(&config.device_sessions, &forgotten.device_sessions)
                    });
                if let Some(entry) = &mut self.entry {
                    entry.set_session_options(self.settings.preferences.miscellaneous);
                    self.device_sign_out = Some(entry.finish_recorded_forget(forgotten));
                }
                current
            } else {
                true
            };
            if current && self.scope == intent.scope {
                self.apply_forget(intent.action);
            } else if let ForgetAction::Options(draft, _) = intent.action {
                self.keep_opted_out_values(*draft);
            }
        }
    }

    /// The session ended while the opt-out was written: the accepted edits still apply.
    fn keep_opted_out_values(&mut self, draft: Draft) {
        if self.phase == Phase::Closed {
            return;
        }
        let mut edited = draft.values;
        edited.miscellaneous.remember_device = false;
        let mut values = self.settings.preferences.clone();
        if edited.miscellaneous != draft.baseline.miscellaneous {
            values.miscellaneous = edited.miscellaneous;
        }
        // Only the session options belong to every character's file.
        if draft.scope.character != self.scope.character
            || values.rebase_edits(&draft.baseline, &edited).is_ok()
        {
            self.settings.accept(values);
        }
    }

    fn apply_forget(&mut self, action: ForgetAction) {
        if self.phase == Phase::Closed {
            return;
        }
        match action {
            ForgetAction::CancelLogin => self.cancel_login_ui(),
            ForgetAction::CancelPicker(id) => {
                self.selection
                    .respond(id, crate::character_selection::SelectionAction::Cancel);
                #[cfg(target_os = "linux")]
                if let Some(entry) = &mut self.entry {
                    entry.cancel_after_sign_out();
                }
            }
            ForgetAction::SignOut => {
                if let Some(entry) = &mut self.entry {
                    entry.cancel_after_sign_out();
                }
                self.selection.cancel();
                self.services.cancel();
                self.login.form.feedback(if self.device_sign_out.is_some() {
                    tr!("Signing out this device…").into()
                } else {
                    tr!("Remember-device is off. Correct the connection settings to also forget this device on the Platform.").into()
                });
            }
            ForgetAction::Options(mut draft, close) => {
                if let Some(entry) = &mut self.entry {
                    entry.cancel_after_sign_out();
                }
                if let Some(play) = &mut self.play {
                    play.view.logout(&play.link);
                }
                draft.values.miscellaneous.remember_device = false;
                self.apply_draft(*draft, close);
            }
        }
    }
    pub(super) fn poll_device_sign_out(&mut self) {
        if self
            .forget_intent
            .as_ref()
            .is_some_and(|intent| intent.worker.is_finished())
        {
            self.finish_forget_intent();
        }
        if let Some(result) = self.device_sign_out.as_ref().and_then(|receiver| {
            (*receiver.borrow()).or_else(|| {
                receiver
                    .has_changed()
                    .is_err()
                    .then(|| receiver.borrow().unwrap_or(false))
            })
        }) {
            self.device_sign_out = None;
            self.login.form.feedback(if result {
                "Signed out; this device is no longer remembered.".into()
            } else {
                "Could not finish signing out this device. Try signing out again.".into()
            });
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
impl HostOwner {
    pub fn test_configure_proficiency_forget(
        &mut self,
        folder: &std::path::Path,
    ) -> Result<(), String> {
        let config = Reentry::device_test_config(folder.into(), "https://localhost:1")
            .map_err(|error| error.to_string())?;
        assert!(self.entry.as_mut().ok_or("entry")?.configure(config));
        Ok(())
    }

    pub fn test_finish_proficiency_forget(&mut self) {
        assert!(self.forget_intent.is_some());
        self.finish_forget_intent();
    }
}

#[cfg(test)]
mod tests;
