use super::{Dependencies, TestResult, debug, prepare_current_session};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::durability::{DurabilityError, IssuedSemanticPass};
use crate::foundation::{ExactActorRef, GameSessionId};
use crate::gameplay_transport::WorldSpatialObservation;
use crate::gameplay_transport::actor_spell::SpellCastOutcome;
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::{
    ActivityScopeProjection, AdmissionRefusal, AdmittedSession, FirstEntryOutcome,
    FreshAdmissionAttempt, FreshAdmissionAuthority, IDLE_LIVENESS, serve_admitted,
};
use crate::gameplay_transport::session_ingress::{
    CommandAction, SessionCommandStream, SessionCommands,
};
use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
use oteryn_protocol_oteryn::boss_encounter::CAPABILITY_BOSS_ENCOUNTER_V1;
use oteryn_protocol_oteryn::chat::{
    CAPABILITY_CHAT_V1, COMMAND_TYPE_CHAT_INTENT, ChatDisposition, ChatIntent, ChatIntentResult,
    ChatLine, ChatRoomSet, ChatSpeechMode, STATE_DOMAIN_CHAT, decode_chat_intent_result,
    decode_chat_line, encode_chat_intent,
};
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, MessageType, decode_command_result, decode_state_delta,
    decode_wire_envelope, encode_client_command, encode_command_result,
};
use std::cell::RefCell;
use std::time::Duration;
use tokio::io::AsyncWriteExt;

struct SpeechProbe<'a, A> {
    owner: &'a A,
    held: RefCell<Option<IssuedSemanticPass>>,
    commands: SessionCommands,
}

impl<A: FreshAdmissionAuthority> FreshAdmissionAuthority for SpeechProbe<'_, A> {
    async fn admit(
        &self,
        _: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        Err(AdmissionRefusal::Rejected)
    }

    fn session_commands(&self) -> Option<&SessionCommands> {
        Some(&self.commands)
    }

    async fn observe(&self, actor: ExactActorRef) -> Option<WorldSpatialObservation> {
        self.owner.observe(actor).await
    }

    async fn activity_scope_snapshot(
        &self,
        admitted: AdmittedSession,
    ) -> Result<ActivityScopeProjection, ()> {
        self.owner.activity_scope_snapshot(admitted).await
    }

    async fn activity_transfer_input(
        &self,
        admitted: AdmittedSession,
    ) -> Result<(), DurabilityError> {
        self.owner.activity_transfer_input(admitted).await
    }

    async fn chat_admit(&self, actor: ExactActorRef, session: GameSessionId) -> ChatRoomSet {
        self.owner.chat_admit(actor, session).await
    }

    async fn chat_intent_completion(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        intent: ChatIntent,
    ) -> Option<(ChatIntentResult, Option<SpellCastOutcome>)> {
        // Keep the slot busy until the real command router reaches the speech owner.
        let held = self.held.borrow_mut().take()?;
        held.run(|_, _| Box::pin(async { Ok(()) })).await.ok()?;
        self.owner
            .chat_intent_completion(actor, session, command_id, intent)
            .await
    }

    async fn chat_next_bound(
        &self,
        admitted: AdmittedSession,
        remaining: &mut usize,
    ) -> Option<ChatLine> {
        self.owner.chat_next_bound(admitted, remaining).await
    }
}

#[test]
fn s18_speech_reuses_same_session_proof_when_activity_guard_is_unavailable() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(128 << 20)
        .spawn(move || {
            crate::bestiary_postgres_harness::runtime()
                .map_err(|error| error.to_string())?
                .block_on(async {
                    let harness = super::Harness::create_with_admission_seed(
                        admin,
                        "s18_speech",
                        true,
                        false,
                    )
                    .await?;
                    let result = speech(&harness).await;
                    harness.cleanup().await?;
                    result
                })
                .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "S18 speech test thread panicked")?
        .map_err(Into::into)
}

async fn speech(harness: &super::Harness) -> TestResult {
    prepare_current_session(harness).await?;
    let seal = harness.recovery.seal_current().map_err(debug)?;
    let authority = harness
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let deps = Dependencies::new()?;
    let owner = deps.owner(harness, &authority);
    deps.initialize(&owner).await;
    owner
        .runtime
        .lock()
        .await
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let store = FreshAdmissionStore::from_root(harness.root.clone());
    admitted.item_fence = crate::gameplay_transport::item_fence_of(
        store.current_session(admitted.game_session_id).await?,
    );
    assert!(admitted.item_fence.is_some());
    let capabilities = [CAPABILITY_CHAT_V1, CAPABILITY_BOSS_ENCOUNTER_V1];
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &capabilities)
            .ok_or("S18 capability selection")?;
    assert_eq!(
        admitted.continuity.selected_capabilities.as_slice(),
        capabilities
    );
    admitted.continuity.house_input_pending = Some(false);
    let commands = SessionCommands::default();
    // Join with the real ingress history for a fourth command.
    {
        let generation = admitted.continuity.connection_generation;
        let mut stream = SessionCommandStream::open(Some(&commands), &admitted).ok_or("ingress")?;
        for id in 1..=3 {
            assert!(matches!(
                stream.begin(id, generation, id - 1, false),
                Ok(CommandAction::Execute)
            ));
            let receipt = encode_command_result(generation, id, id, CommandStatus::Accepted, &[])?;
            stream.terminalize(id, &receipt).ok_or("prior receipt")?;
        }
        admitted.continuity.next_command_id = stream.next_command_id();
        admitted.continuity.server_sequence = 3;
    }
    let probe = SpeechProbe {
        owner: &owner,
        held: RefCell::new(None),
        commands,
    };
    let probe = &probe;
    let (mut server, client) = tokio::io::duplex(1 << 20);
    let serving = async {
        serve_admitted(&mut server, admitted, probe, IDLE_LIVENESS).await;
        drop(server);
    };
    let driving = async move {
        let mut client = client;
        loop {
            let frame = read_frame(&mut client).await?;
            if decode_wire_envelope(&frame)?.message_type() == MessageType::SnapshotCommit {
                break;
            }
        }
        let crate::durability::CheckoutOutcome::Acquired(pass) =
            harness.root.checkout_semantic_pass().checkout_outcome()
        else {
            return Err("could not reserve the holder before the speech command".into());
        };
        *probe.held.borrow_mut() = Some(pass);
        let payload = encode_chat_intent(&ChatIntent::Say {
            mode: ChatSpeechMode::Say,
            text: "s18-say-line".into(),
        })
        .map_err(debug)?;
        let command = encode_client_command(
            admitted.continuity.connection_generation,
            &ClientCommandValue {
                command_id: 4,
                command_type: COMMAND_TYPE_CHAT_INTENT,
                payload: &payload,
            },
        )?;
        write_frame(&mut client, &command).await?;
        loop {
            let frame = read_frame(&mut client).await?;
            let envelope = decode_wire_envelope(&frame)?;
            if envelope.message_type() == MessageType::CommandResult {
                let result = decode_command_result(envelope.payload())?;
                let disposition = decode_chat_intent_result(result.payload).map(|r| r.disposition);
                if (result.command_id, result.status, disposition)
                    != (4, CommandStatus::Accepted, Ok(ChatDisposition::Ok))
                {
                    return Err(format!(
                        "S18 command {}: {:?} / {disposition:?}",
                        result.command_id, result.status
                    )
                    .into());
                }
                break;
            }
        }
        loop {
            let frame = read_frame(&mut client).await?;
            let envelope = decode_wire_envelope(&frame)?;
            if envelope.message_type() == MessageType::StateDelta {
                let delta = decode_state_delta(envelope.payload())?;
                if delta.domain_id == STATE_DOMAIN_CHAT {
                    let line = decode_chat_line(delta.payload).map_err(debug)?;
                    assert!(
                        matches!(line, ChatLine::Local { mode: ChatSpeechMode::Say, text, .. } if text == "s18-say-line")
                    );
                    break;
                }
            }
        }
        client.shutdown().await?;
        Ok(())
    };
    let (_, result): (_, TestResult) = tokio::time::timeout(Duration::from_secs(30), async {
        tokio::join!(serving, driving)
    })
    .await?;
    result?;
    eprintln!(
        "POSTGRES_CASE_EXECUTED s18_speech_reuses_same_session_proof_when_activity_guard_is_unavailable command=4 status=Accepted disposition=Ok echo=s18-say-line"
    );
    Ok(())
}
