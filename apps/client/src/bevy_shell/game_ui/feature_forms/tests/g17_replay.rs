use super::{TestResult, click, fixture, has_text};
use crate::{
    bevy_shell::{
        owner::HostOwner,
        ui::{Control, toolbar::open_toolbar},
    },
    combat_input::{CombatCommand, CombatReport},
    play::{Stepper, run_session},
};
use oteryn_protocol_oteryn::daily_reward;
use oteryn_session::{
    CommandStatus, LogoutResult, SessionError, SessionEvent, StepDirection, StepOutcome,
};
use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

struct CapturedReturner {
    results: std::collections::VecDeque<(u32, Vec<u8>, oteryn_session::GatedCommandResult)>,
    consumed: Arc<AtomicUsize>,
}

impl Stepper for CapturedReturner {
    fn daily_reward_selected(&self) -> bool {
        true
    }

    async fn feature(
        &mut self,
        command: &oteryn_client_runtime::raw_feature::FeatureCommand,
    ) -> Result<oteryn_session::GatedCommandResult, SessionError> {
        let (kind, payload, result) = self
            .results
            .pop_front()
            .ok_or(SessionError::SessionUnusable)?;
        assert_eq!((command.capability, command.kind), (182, kind));
        assert_eq!(command.payload, payload);
        self.consumed.fetch_add(1, Ordering::SeqCst);
        Ok(result)
    }

    async fn serve(&mut self, duration: Duration) -> Result<(), SessionError> {
        tokio::time::sleep(duration).await;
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

#[tokio::test]
#[ignore = "requires fresh G17 live captures from node boot"]
async fn e2e_g17_returner_live_replay() -> TestResult {
    use daily_reward::returner::{CLAIM, QUERY, Reply};
    use oteryn_protocol_oteryn::{
        Direction, MessageType, decode_command_result, decode_wire_envelope,
    };
    use sha2::{Digest, Sha256};

    let root = std::path::PathBuf::from(
        std::env::var_os("NODE_BOOT_G17_CAPTURE_DIR")
            .ok_or("missing live G17 capture directory")?,
    );
    let session = std::env::var("NODE_BOOT_G17_CAPTURE_SESSION")?;
    let expected_binding = std::env::var("NODE_BOOT_G17_CAPTURE_BINDING")?;
    let mut binding = Sha256::new().chain_update(session.as_bytes());
    let mut read = |name: &str| -> Result<_, Box<dyn std::error::Error>> {
        let bytes = std::fs::read(root.join(name))?;
        binding.update(Sha256::digest(&bytes));
        let frame = decode_wire_envelope(&bytes)?;
        frame.validate(Direction::ServerToClient, true)?;
        assert_eq!(frame.message_type(), MessageType::CommandResult);
        let result = decode_command_result(frame.payload())?;
        assert_eq!(result.status, CommandStatus::Accepted);
        Ok((
            frame.connection_generation(),
            oteryn_session::GatedCommandResult {
                command_id: result.command_id,
                status: result.status,
                server_sequence: frame.server_sequence(),
                payload: result.payload.to_vec(),
            },
        ))
    };
    let (generation, query) = read("query.frame")?;
    let (refresh_generation, refresh) = read("refresh.frame")?;
    assert_eq!(generation, refresh_generation);
    assert_eq!(query.payload, refresh.payload);
    let (claim_generation, claim) = read("claim.frame")?;
    assert_eq!(generation, claim_generation);
    let digest = binding.finalize();
    assert_eq!(expected_binding.len(), digest.len() * 2);
    for (byte, digits) in digest
        .iter()
        .zip(expected_binding.as_bytes().chunks_exact(2))
    {
        assert_eq!(*byte, u8::from_str_radix(std::str::from_utf8(digits)?, 16)?);
    }
    // The live journey issues a bogus claim between the two queries.
    assert_eq!(query.command_id.checked_add(2), Some(refresh.command_id));
    assert_eq!(refresh.command_id.checked_add(1), Some(claim.command_id));
    assert!(
        query.server_sequence < refresh.server_sequence
            && refresh.server_sequence < claim.server_sequence
    );
    let offer = Reply::decode(&query.payload)?;
    assert_eq!(offer.state, 1);
    let id = offer.id.ok_or("missing live offer identity")?;
    let mut exact_claim = vec![8, 1, 18, 16];
    exact_claim.extend_from_slice(&id);
    assert_eq!(claim.payload, exact_claim);

    let (mut app, commands, outbox) = fixture()?;
    let consumed = Arc::new(AtomicUsize::new(0));
    let task = tokio::spawn(run_session(
        CapturedReturner {
            results: [
                (QUERY, Vec::new(), query),
                (QUERY, Vec::new(), refresh),
                (CLAIM, id.to_vec(), claim),
            ]
            .into(),
            consumed: Arc::clone(&consumed),
        },
        commands,
        outbox,
    ));
    let result: Result<TestResult, _> = tokio::time::timeout(Duration::from_secs(3), async {
        const AVAILABLE: &str =
            "Welcome back!\nClaim one health potion for your Inbox.\nReturner reward available";
        const CLAIMED: &str = "Welcome back!\nClaim one health potion for your Inbox.\nClaimed";
        loop {
            let owner = app.world().non_send::<HostOwner>();
            let panel = owner.play.as_ref().ok_or("play")?.link.daily_reward_panel();
            if panel.returner_notified == Some(id) {
                break;
            }
            tokio::task::yield_now().await;
        }
        assert!(!has_text(&mut app, "Welcome-back reward"));
        assert!(open_toolbar(
            &mut app.world_mut().non_send_mut::<HostOwner>(),
            Control::Shortcut("returner"),
        ));
        loop {
            app.update();
            if consumed.load(Ordering::SeqCst) == 2 && has_text(&mut app, AVAILABLE) {
                break;
            }
            tokio::task::yield_now().await;
        }
        assert!(has_text(&mut app, "Welcome-back reward"));
        assert!(has_text(&mut app, "Claim gift"));
        assert!(!has_text(&mut app, CLAIMED));
        click(&mut app, Some(1))?;
        loop {
            app.update();
            if has_text(&mut app, CLAIMED) {
                break;
            }
            tokio::task::yield_now().await;
        }
        assert!(!has_text(&mut app, AVAILABLE));
        assert_eq!(consumed.load(Ordering::SeqCst), 3);
        Ok(())
    })
    .await;
    task.abort();
    result?
}
