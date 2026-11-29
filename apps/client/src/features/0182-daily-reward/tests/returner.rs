use super::*;
use crate::{combat_input::PlayCommand, play::mailbox::lock};
#[test]
fn returner_real_caller_requires_server_offer_and_confirms_claim() -> Result<(), Error> {
    use daily_reward::returner::{CLAIM, QUERY, Reply};
    let (link, mut incoming, outbox) = play_channel();
    outbox.daily_reward_initialize(true);
    lock(&link.mailbox).daily_reward.wall = Some(daily_reward::DailyRewardWall {
        lane_day: 30,
        streak: 10000,
        jokers: 3,
        claimed: false,
        claim_enabled: true,
    });
    link.returner_reward_request(true);
    assert!(incoming.try_recv().is_err());
    link.returner_reward_request(false);
    assert!(
        matches!(incoming.try_recv(),Ok(PlayCommand::Feature(c)) if c.capability==182 && c.kind==QUERY && c.payload.is_empty())
    );
    let id = [0, 0, 0, 0, 0, 0, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 1];
    outbox.daily_reward_returner_result(
        QUERY,
        &oteryn_session::GatedCommandResult {
            command_id: 1,
            status: CommandStatus::Accepted,
            server_sequence: 1,
            payload: Reply {
                state: 1,
                id: Some(id),
            }
            .encode()?,
        },
    );
    assert!(
        link.daily_reward_panel()
            .returner
            .notification()
            .contains("available")
    );
    link.returner_reward_request(true);
    assert!(
        matches!(incoming.try_recv(),Ok(PlayCommand::Feature(c)) if c.kind==CLAIM && c.payload==id)
    );
    assert!(
        !link
            .daily_reward_panel()
            .returner
            .notification()
            .contains("Claimed")
    );
    outbox.daily_reward_returner_result(
        CLAIM,
        &oteryn_session::GatedCommandResult {
            command_id: 2,
            status: CommandStatus::Accepted,
            server_sequence: 2,
            payload: daily_reward::DailyRewardResult {
                disposition: 1,
                transaction_id: Some(id),
            }
            .encode()
            .map_err(|_| "result")?,
        },
    );
    assert!(
        link.daily_reward_panel()
            .returner
            .notification()
            .contains("Claimed")
    );
    assert!(
        !link.daily_reward_panel().wall.ok_or("daily wall")?.claimed,
        "returner claim must not consume the ordinary daily claim"
    );
    link.returner_reward_request(true);
    assert!(incoming.try_recv().is_err());
    Ok(())
}

#[tokio::test]
async fn play_entry_queries_returner_entitlement_without_opening_daily_wall() -> Result<(), Error> {
    let id = [0, 0, 0, 0, 0, 0, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 2];
    let (link, incoming, outbox) = play_channel();
    let peer = Peer {
        commands: Arc::new(Mutex::new(vec![])),
        claimed: false,
        returner_offer: Some(id),
        activity_scope: None,
    };
    let task = tokio::spawn(run_session(peer, incoming, outbox));
    tokio::time::timeout(Duration::from_secs(2), async {
        while link
            .daily_reward_panel()
            .returner
            .offer
            .as_ref()
            .map(|o| o.id)
            != Some(id)
        {
            tokio::task::yield_now().await;
        }
    })
    .await?;
    let panel = link.daily_reward_panel();
    assert!(!panel.open);
    assert_eq!(panel.returner_notified, Some(id));
    drop(link);
    tokio::time::timeout(Duration::from_secs(2), task).await??;
    Ok(())
}

#[tokio::test]
async fn review_recovered_play_entry_queries_returner_after_scope_presentation() -> Result<(), Error>
{
    use oteryn_session::activity_scope::{
        ActivityScope, ActivityScopeSnapshot, encode_activity_scope,
    };
    let id = |value| {
        let mut id = [value; 16];
        id[6] = 0x70;
        id[8] = 0x80;
        id
    };
    let session = id(3);
    let offer = id(6);
    let scope = encode_activity_scope(&ActivityScopeSnapshot {
        handoff: id(1),
        source_session: id(2),
        session,
        scope: ActivityScope::Channel {
            world: id(4),
            channel: id(5),
        },
        scope_generation: 1,
        connection_generation: 1,
        lease_generation: 1,
        selection: vec![117, 182],
        requires_ack: false,
    })
    .map_err(|_| "invalid recovery receipt")?;
    let (link, incoming, outbox) = play_channel();
    let mut task = tokio::spawn(run_session(
        Peer {
            commands: Arc::new(Mutex::new(vec![])),
            claimed: false,
            returner_offer: Some(offer),
            activity_scope: Some(scope),
        },
        incoming,
        outbox,
    ));
    tokio::time::timeout(Duration::from_secs(2), async {
        while !crate::play::mailbox::lock(&link.mailbox).scope_pending {
            tokio::task::yield_now().await;
        }
    })
    .await?;
    link.scope_presented(session);
    tokio::time::timeout(Duration::from_secs(2), async {
        while link.daily_reward_panel().returner_notified != Some(offer) {
            tokio::task::yield_now().await;
        }
    })
    .await?;
    drop(link);
    match tokio::time::timeout(Duration::from_secs(2), &mut task).await {
        Ok(result) => result?,
        Err(_) => {
            task.abort();
            return Err("Returner session shutdown timed out".into());
        }
    }
    Ok(())
}

struct CapturedReturner {
    results: std::collections::VecDeque<(u32, Vec<u8>, oteryn_session::GatedCommandResult)>,
    consumed: Arc<std::sync::atomic::AtomicUsize>,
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
        self.consumed
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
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
async fn e2e_g17_returner_live_replay() -> Result<(), Error> {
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
    let mut read = |name: &str| -> Result<_, Error> {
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
    assert_eq!(format!("{:x}", binding.finalize()), expected_binding);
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

    let (link, commands, outbox) = play_channel();
    let form = crate::play::FeatureForm::all()
        .iter()
        .copied()
        .find(|form| form.title(&link) == "Welcome-back reward")
        .ok_or("native returner form missing")?;
    let consumed = Arc::new(std::sync::atomic::AtomicUsize::new(0));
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
    let result = tokio::time::timeout(Duration::from_secs(3), async {
        while link.daily_reward_panel().returner_notified != Some(id) {
            tokio::task::yield_now().await;
        }
        link.open_returner_reward();
        while link.feature_form_view(form).pending {
            tokio::task::yield_now().await;
        }
        let view = link.feature_form_view(form);
        assert!(view.open);
        assert!(view.text.ends_with("\nReturner reward available"));
        assert_eq!(view.buttons.get(1), Some(&"Claim gift"));
        link.feature_form_submit(form, 1, vec![]);
        while !link.feature_form_view(form).text.ends_with("\nClaimed") {
            tokio::task::yield_now().await;
        }
        assert!(!link.feature_form_view(form).pending);
        assert_eq!(consumed.load(std::sync::atomic::Ordering::SeqCst), 3);
    })
    .await;
    task.abort();
    result?;
    Ok(())
}
