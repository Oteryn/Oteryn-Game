use super::*;

impl HostOwner {
    pub fn finish_play(&mut self, end: PlayEnd) {
        self.automation_mark(match end {
            PlayEnd::LoggedOut => crate::automation::trace::Milestone::LoggedOut,
            _ => crate::automation::trace::Milestone::SessionEnded,
        });
        let report = self
            .play
            .as_ref()
            .and_then(|play| play.link.terminal_report());
        let reconnect = matches!(
            end,
            PlayEnd::Ended(oteryn_platform_client::native_login::PublicClass::SessionUnavailable)
        ) && report
            .as_ref()
            .is_some_and(|r| r.transport_lost && r.switch.is_none() && !r.training)
            && self.settings.preferences.miscellaneous.stay_logged_in;
        let confirm = self
            .settings
            .preferences
            .game_window
            .offline_training_messages
            && self.play.as_ref().is_some_and(|play| {
                report.as_ref().map_or_else(
                    || play.link.offline_training_confirmed(),
                    |report| report.training,
                )
            });
        let mut message = match end {
            PlayEnd::LoggedOut if confirm => tr!("Offline training confirmed. Logged out.").into(),
            PlayEnd::LoggedOut => {
                tr!("Logged out. Choose a character after signing in again.").into()
            }
            PlayEnd::LogoutUnconfirmed => {
                tr!("The connection closed before logout was confirmed.").into()
            }
            PlayEnd::Ended(class) => error_text(crate::GameplayEntryError::Rejected(class)),
        };
        if let Some(diagnostic) = report.and_then(|report| report.diagnostic) {
            let code = diagnostic.code;
            let diagnostic = if let Some(trace) = diagnostic.trace {
                let trace: String = trace.iter().map(|byte| format!("{byte:02x}")).collect();
                lfmt!(
                    "Server error {code}. Connection trace {trace}.",
                    code = code,
                    trace = trace
                )
            } else {
                lfmt!("Server error {code}.", code = code)
            };
            append_play_advice(&mut message, &diagnostic);
        }
        if let Some(play) = &self.play {
            append_play_advice(&mut message, &play.link.terminal_outcomes());
        }
        // The countdown replaces the message above; what may have happened stays told until the
        // player is back in the game, and there once more.
        let uncertain = self
            .play
            .as_ref()
            .filter(|_| reconnect)
            .map(|play| play.link.outcome_advice())
            .unwrap_or_default();
        let batch = if matches!(end, PlayEnd::LoggedOut) {
            self.play
                .as_ref()
                .map(|play| play.link.take_training_logout_batch())
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        self.leave(&message);
        if reconnect && self.entry.as_ref().is_some_and(Reentry::can_reconnect) {
            let now = std::time::Instant::now();
            self.reconnect.connection_lost(now);
            self.phase = Phase::Entering;
            self.arrival_advice = uncertain;
            self.login.show();
            self.login.form.start_reconnect(self.status.clone());
            self.poll_reconnect(now);
            return;
        }
        // The character list opens at once, as in the reference client; its button leads to the
        // other Worlds.
        self.selection.return_to = self.entry.as_ref().and_then(Reentry::last_topology);
        if matches!(end, PlayEnd::LoggedOut)
            && self.entry.as_mut().is_some_and(|entry| {
                entry.set_session_options(self.settings.preferences.miscellaneous);
                entry.is_entering()
                    || (!batch.is_empty() && entry.start_statue_batch(batch))
                    || entry.request_picker()
            })
        {
            self.phase = Phase::Entering;
            // Until the list opens, and while a browser sign-in is open, the login window tells
            // what the client waits for and offers Cancel.
            self.login.show();
            self.login.form.start_reconnect(self.status.clone());
            return;
        }
        if !self.login.visible {
            self.login.show();
        }
        // The reference client shows its character list after any end of the game. Here only a
        // sign-in that this run still holds can open it; the list is an ordinary entry, so its
        // Cancel forgets the sign-in as always.
        let options = self.settings.preferences.miscellaneous;
        if returns_to_characters(end)
            && options.stay_logged_in
            && self.entry.as_mut().is_some_and(|entry| {
                entry.set_session_options(options);
                entry.return_to_characters()
            })
        {
            self.phase = Phase::Entering;
            self.login.form.start_reconnect(self.status.clone());
        }
    }

    /// Shows the countdown to the next automatic reconnect and starts it when it is due.
    pub fn poll_reconnect(&mut self, now: std::time::Instant) {
        let mut message = match self.reconnect.poll(now) {
            reconnect::Step::Idle => return,
            reconnect::Step::Wait(seconds) => {
                lfmt!("Connection lost. Trying to reconnect in {}s.", seconds)
            }
            reconnect::Step::Expired => {
                self.finish_admission(Err(reconnect_refused()), None);
                return;
            }
            reconnect::Step::Attempt => {
                // Every attempt is a fresh entry; Reentry keeps only the two public ids. The
                // player can switch the option off during the wait.
                let options = self.settings.preferences.miscellaneous;
                let started = options.stay_logged_in
                    && self.entry.as_mut().is_some_and(|entry| {
                        entry.set_session_options(options);
                        entry.reconnect_last()
                    });
                if !started {
                    self.finish_admission(Err(reconnect_refused()), None);
                    return;
                }
                tr!("Connection lost. Reconnecting…").into()
            }
        };
        append_play_advice(&mut message, &self.arrival_advice);
        self.status.clone_from(&message);
        self.login.form.feedback(message);
    }

    /// Books the next automatic reconnect after a failed one. `false` leaves the failure to the
    /// ordinary refusal: no reconnect is running, the reason is final or its time is up.
    pub(super) fn retry_reconnect(
        &mut self,
        error: &crate::GameplayEntryError,
        now: std::time::Instant,
    ) -> bool {
        if !self.reconnect.attempt_failed(error, now) {
            return false;
        }
        crate::native_entry::report_stage("reconnect", error);
        self.poll_reconnect(now);
        true
    }

    /// Ends the automatic reconnect for good. Between attempts no entry reports the end, so the
    /// login form shows here what a cancelled attempt shows.
    pub(super) fn cancel_reconnect(&mut self) {
        let waiting = self.reconnect.waiting();
        self.reconnect.stop();
        if waiting {
            self.phase = Phase::Offline;
            self.login.form.finish(Err(reconnect_refused()));
            let mut message = lfmt!("Offline — {}", self.login.form.message());
            append_play_advice(&mut message, &std::mem::take(&mut self.arrival_advice));
            self.status = message;
            self.login.form.feedback(self.status.clone());
        }
    }
}

/// Whether another character can still enter: not after a refused sign-in or an old client.
fn returns_to_characters(end: PlayEnd) -> bool {
    use oteryn_platform_client::native_login::PublicClass;
    match end {
        PlayEnd::LoggedOut => false,
        PlayEnd::LogoutUnconfirmed => true,
        PlayEnd::Ended(class) => matches!(
            class,
            PublicClass::SessionUnavailable
                | PublicClass::TemporarilyUnavailable
                | PublicClass::CharacterAlreadyActive
        ),
    }
}

fn reconnect_refused() -> crate::GameplayEntryError {
    crate::GameplayEntryError::Rejected(
        oteryn_platform_client::native_login::PublicClass::SessionUnavailable,
    )
}

#[cfg(any(test, feature = "test-support"))]
pub fn offline_training_logout_status(link: crate::play::PlayLink) -> Result<String, String> {
    let mut owner = HostOwner::new(None).map_err(|e| e.to_string())?;
    owner
        .settings
        .preferences
        .game_window
        .offline_training_messages = true;
    owner.play = Some(ActivePlay {
        link,
        view: crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])
            .map_err(|e| e.to_string())?,
    });
    owner.poll([800, 600]);
    Ok(std::mem::take(&mut owner.status))
}
