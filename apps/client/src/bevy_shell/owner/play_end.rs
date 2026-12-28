use super::*;

impl HostOwner {
    pub(in crate::bevy_shell) fn finish_play(&mut self, end: PlayEnd) {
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
            && self.settings.preferences.miscellaneous.stay_logged_in
            && self
                .last_auto_return
                .is_none_or(|t| t.elapsed().as_secs() >= 60);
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
            PlayEnd::LoggedOut if confirm => "Offline training confirmed. Logged out.".into(),
            PlayEnd::LoggedOut => "Logged out. Choose a character after signing in again.".into(),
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
        let batch = if matches!(end, PlayEnd::LoggedOut) {
            self.play
                .as_ref()
                .map(|play| play.link.take_training_logout_batch())
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        self.leave(&message);
        if reconnect
            && self.entry.as_mut().is_some_and(|entry| {
                entry.set_session_options(self.settings.preferences.miscellaneous);
                !entry.is_entering() && entry.reconnect_last()
            })
        {
            self.last_auto_return = Some(std::time::Instant::now());
            self.phase = Phase::Entering;
            self.login.show();
            self.status = "Utracono połączenie. Ponawiam połączenie z grą…".into();
            self.login.form.start_reconnect(self.status.clone());
            return;
        }
        if matches!(end, PlayEnd::LoggedOut)
            && self.entry.as_mut().is_some_and(|entry| {
                entry.set_session_options(self.settings.preferences.miscellaneous);
                entry.is_entering()
                    || (!batch.is_empty() && entry.start_statue_batch(batch))
                    || entry.request_picker()
            })
        {
            self.phase = Phase::Entering;
        } else if !self.login.visible {
            self.login.show();
        }
    }
}

#[cfg(test)]
pub(crate) fn offline_training_logout_status(
    link: crate::play::PlayLink,
) -> Result<String, String> {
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
