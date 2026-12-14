use oteryn_client::{
    combat_input::{CombatCommand, CombatReport},
    play::{FeatureForm, PlayLink, Stepper, SubmissionStamp, play_channel, run_session},
};
use oteryn_client_runtime::raw_feature::{FeatureCommand, GatedCommandResult};
use oteryn_client_ui::training::Intent;
use oteryn_session::{
    CommandStatus, ExchangeProgress, LogoutResult, SessionError, SessionEvent, StepDirection,
    StepOutcome,
};
use std::time::Duration;

type TestResult = Result<(), Box<dyn std::error::Error + Send + Sync>>;

// TrainingResult fields in wire order: disposition, character revision, pool, charges.
const BEFORE_DISCONNECT: &[u8] = &[8, 1, 16, 3, 24, 0, 32, 1];
// P15_BURN_REPLAY_BYTES from the PostgreSQL lost-final-charge socket case.
const AFTER_BURN: &[u8] = &[8, 2, 16, 4, 24, 0, 32, 0];

struct StatusPeer {
    reply: &'static [u8],
    release: tokio::sync::oneshot::Receiver<()>,
}

impl Stepper for StatusPeer {
    fn feature_selected(&self, capability: u32) -> bool {
        capability == 54
    }

    async fn feature_exchange(
        &mut self,
        command: &FeatureCommand,
        _: Option<SubmissionStamp>,
        progress: &ExchangeProgress,
    ) -> Result<GatedCommandResult, SessionError> {
        assert_eq!((command.capability, command.kind), (54, 67));
        assert_eq!(command.payload, [8, 2]);
        assert!(progress.fixture_first_write(command.kind, 1));
        (&mut self.release)
            .await
            .map_err(|_| SessionError::SessionUnusable)?;
        Ok(GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: CommandStatus::Accepted,
            payload: self.reply.to_vec(),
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

async fn wait_until(condition: impl Fn() -> bool) -> TestResult {
    tokio::time::timeout(Duration::from_secs(5), async {
        while !condition() {
            tokio::task::yield_now().await;
        }
    })
    .await?;
    Ok(())
}

async fn replay_status(
    reply: &'static [u8],
    form: FeatureForm,
) -> Result<PlayLink, Box<dyn std::error::Error + Send + Sync>> {
    let (link, commands, outbox) = play_channel();
    let (release, wait) = tokio::sync::oneshot::channel();
    let worker = tokio::spawn(run_session(
        StatusPeer {
            reply,
            release: wait,
        },
        commands,
        outbox,
    ));
    wait_until(|| link.training_panel().selected).await?;
    link.training_open();
    link.training_request(Intent::Status);
    assert!(link.feature_form_view(form).pending);
    link.feature_form_submit(form, 3, Vec::new());
    release.send(()).map_err(|_| "status peer disconnected")?;
    wait_until(|| !link.training_panel().pending).await?;
    worker.abort();
    assert!(worker.await.is_err_and(|err| err.is_cancelled()));
    Ok(link)
}

#[test]
fn reconnect_burn_status_reports_stop_and_disables_exercise_controls() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> TestResult {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            runtime.block_on(async {
                let (link, _, _) = play_channel();
                let form = FeatureForm::all()
                    .iter()
                    .copied()
                    .find(|form| form.title(&link) == "Training")
                    .ok_or("training form")?;
                let old = replay_status(BEFORE_DISCONNECT, form).await?;
                assert_eq!(old.training_panel().charges, Some(1));
                drop(old);

                let resumed = replay_status(AFTER_BURN, form).await?;
                let panel = resumed.training_panel();
                assert_eq!(panel.charges, Some(0));
                assert_eq!(panel.feedback, "Exercise training stopped or settled");
                let view = resumed.feature_form_view(form);
                assert!(view.text.contains("Remaining charges: 0"));
                assert!(view.buttons.contains(&"Status"));
                assert!(
                    view.fields[1].is_empty(),
                    "reconnect starts with no weapon handle"
                );
                assert!(
                    !view.buttons.contains(&"Stop"),
                    "Stop must be unavailable on a settled run"
                );
                Ok(())
            })
        })?
        .join()
        .map_err(|_| "client expiry test thread failed")?
}
