use super::*;

impl HostOwner {
    fn show_training_confirmation(&self) -> bool {
        self.settings
            .preferences
            .game_window
            .offline_training_messages
            && self
                .play
                .as_ref()
                .is_some_and(|play| play.link.offline_training_confirmed())
    }
    pub(super) fn finish_play(&mut self, end: PlayEnd) {
        let message = match end {
            PlayEnd::LoggedOut if self.show_training_confirmation() => {
                "Offline training confirmed. Logged out.".into()
            }
            PlayEnd::LoggedOut => "Logged out. Choose a character after signing in again.".into(),
            PlayEnd::Ended(class) => error_text(crate::GameplayEntryError::Rejected(class)),
            PlayEnd::ProtocolError(error) => {
                let message = error_text(crate::GameplayEntryError::Rejected(
                    oteryn_platform_client::native_login::PublicClass::SessionUnavailable,
                ));
                format!("{message} {error}")
            }
        };
        self.leave(&message);
        if matches!(end, PlayEnd::LoggedOut)
            && self.entry.as_mut().is_some_and(|entry| {
                entry.set_session_options(self.settings.preferences.miscellaneous);
                entry.is_entering() || entry.request_picker()
            })
        {
            self.phase = Phase::Entering;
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::combat_input::{CombatCommand, CombatReport};
    use crate::play::{Stepper, play_channel, run_session};
    use oteryn_session::{LogoutResult, SessionError, SessionEvent, StepDirection, StepOutcome};
    use std::time::Duration;

    struct IdleError(Option<[u8; 16]>);

    impl Stepper for IdleError {
        async fn serve(&mut self, _: Duration) -> Result<(), SessionError> {
            Err(SessionError::ServerProtocolError {
                code: 42,
                connection_trace: self.0,
            })
        }

        async fn step(&mut self, _: StepDirection) -> Result<StepOutcome, SessionError> {
            Err(SessionError::SessionUnusable)
        }

        fn drain(&mut self) -> Vec<SessionEvent> {
            Vec::new()
        }

        async fn combat(&mut self, _: CombatCommand) -> Result<CombatReport, SessionError> {
            Err(SessionError::SessionUnusable)
        }

        async fn logout(&mut self) -> Result<Option<LogoutResult>, SessionError> {
            Err(SessionError::SessionUnusable)
        }
    }

    #[test]
    fn idle_protocol_error_keeps_the_generic_login_text_and_adds_the_diagnostic()
    -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(|| {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_time()
                    .build()?;
                let generic = error_text(crate::GameplayEntryError::Rejected(
                    oteryn_platform_client::native_login::PublicClass::SessionUnavailable,
                ));
                for (trace, diagnostic) in [
                    (
                        Some([0xab; 16]),
                        "E0042 (trace abababababababababababababababab)",
                    ),
                    (None, "E0042"),
                ] {
                    let mut owner = HostOwner::new(None).map_err(|error| error.to_string())?;
                    let (link, commands, outbox) = play_channel();
                    owner.play = Some(ActivePlay {
                        link,
                        view: PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?,
                    });
                    owner.phase = Phase::Playing;
                    runtime.block_on(async {
                        tokio::time::timeout(
                            Duration::from_secs(3),
                            run_session(IdleError(trace), commands, outbox),
                        )
                        .await
                    })?;
                    owner.poll([800, 600]);
                    assert!(matches!(owner.phase, Phase::Offline));
                    assert_eq!(owner.status, format!("Offline — {generic} {diagnostic}"));
                }
                Ok(())
            })?
            .join()
            .map_err(|_| "idle protocol error test thread failed")?
    }
}
