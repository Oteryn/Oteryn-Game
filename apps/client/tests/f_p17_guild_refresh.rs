use std::{collections::VecDeque, time::Duration};

use oteryn_client::{
    combat_input::{CombatCommand, CombatReport},
    play::{FeatureForm, PlayLink, Stepper, play_channel, run_session},
};
use oteryn_client_ui::exiva_settings::ExivaPanel;
use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
use oteryn_session::{
    CommandStatus, GatedCommandResult, LogoutResult, SessionError, SessionEvent, StepDirection,
    StepOutcome,
};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

struct Replay(VecDeque<(&'static [u8], CommandStatus, &'static [u8])>);

impl Stepper for Replay {
    fn exiva_selected(&self) -> bool {
        true
    }

    async fn exiva(&mut self, request: &[u8]) -> Result<GatedCommandResult, SessionError> {
        let (expected_request, status, reply) =
            self.0.pop_front().ok_or(SessionError::SessionUnusable)?;
        assert_eq!(request, expected_request);
        let sequence = 6 - self.0.len() as u64;
        Ok(GatedCommandResult {
            command_id: sequence,
            status,
            server_sequence: sequence,
            payload: reply.to_vec(),
        })
    }

    async fn serve(&mut self, _: Duration) -> Result<(), SessionError> {
        tokio::task::yield_now().await;
        Ok(())
    }

    fn drain(&mut self) -> Vec<SessionEvent> {
        Vec::new()
    }

    async fn step(&mut self, _: StepDirection) -> Result<StepOutcome, SessionError> {
        Err(SessionError::SessionUnusable)
    }

    async fn combat(&mut self, _: CombatCommand) -> Result<CombatReport, SessionError> {
        Err(SessionError::SessionUnusable)
    }

    async fn logout(&mut self) -> Result<Option<LogoutResult>, SessionError> {
        Err(SessionError::SessionUnusable)
    }
}

async fn wait_for(link: &PlayLink, ready: impl Fn(&ExivaPanel) -> bool) -> TestResult<ExivaPanel> {
    Ok(tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let panel = link.exiva_panel();
            if ready(&panel) {
                return panel;
            }
            tokio::task::yield_now().await;
        }
    })
    .await?)
}

#[test]
fn exiva_guild_permission_edit_stays_saved_when_refresh_is_refused() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            oteryn_client_runtime::ClientRuntime::new()?.block_on(async {
                // Command 170 reply payloads: list, no guild list, committed edit, refused list, retried list.
                let peer = Replay(VecDeque::from([
                    (&[5][..], CommandStatus::Accepted, &[2, 26, 0][..]),
                    (&[7][..], CommandStatus::Rejected, &[0][..]),
                    (&[0, 30][..], CommandStatus::Accepted, &[1][..]),
                    (&[5][..], CommandStatus::Rejected, &[0][..]),
                    (&[5][..], CommandStatus::Accepted, &[2, 30, 0][..]),
                    (&[7][..], CommandStatus::Rejected, &[0][..]),
                ]));
                let (link, commands, outbox) = play_channel();
                let task = tokio::spawn(run_session(peer, commands, outbox));
                wait_for(&link, |panel| panel.selected).await?;
                let form = FeatureForm::all()
                    .iter()
                    .copied()
                    .find(|form| link.feature_form_view(*form).title == "Exiva permissions")
                    .ok_or("Exiva permissions form")?;

                assert!(link.exiva_input(&[NormalizedInputEvent::Key {
                    code: KeyCode::new(8)?,
                    state: ButtonState::Pressed,
                    modifiers: Modifiers::one(Modifier::Control),
                    repeat: false,
                }]));
                let panel = wait_for(&link, |panel| !panel.pending && panel.list.is_some()).await?;
                assert_eq!(panel.list.ok_or("initial list")?.modes, 26);
                let view = link.feature_form_view(form);
                assert_eq!(
                    view.buttons,
                    &[
                        "Refresh",
                        "Add name",
                        "Remove selected",
                        "Apply",
                        "Allow guild",
                        "Remove guild"
                    ]
                );
                assert!(view.text.contains("[ ] Allow own guild"));
                link.feature_form_submit(form, 3, vec![String::new(), String::new(), "30".into()]);

                let panel = wait_for(&link, |panel| !panel.pending).await?;
                assert!(panel.list.is_none());
                assert_eq!(panel.error, Some("Exiva settings saved; refresh the list"));
                let view = link.feature_form_view(form);
                assert_eq!(view.buttons, &["Refresh"]);
                assert!(view.text.contains("Exiva settings saved; refresh the list"));

                link.feature_form_submit(form, 0, Vec::new());
                let panel = wait_for(&link, |panel| !panel.pending && panel.list.is_some()).await?;
                assert_eq!(panel.list.ok_or("retried list")?.modes, 30);
                assert_eq!(panel.error, None);
                assert!(
                    link.feature_form_view(form)
                        .text
                        .contains("[x] Allow own guild")
                );
                task.abort();
                Ok(())
            })?
        })?
        .join()
        .map_err(|_| "Exiva client test thread panicked")?
}
