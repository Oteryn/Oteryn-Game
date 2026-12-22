use super::party_membership_fixtures::{Step, read_live_frame, roundtrip};
use super::party_skull_fixtures::icon_snapshot_revision;
use crate::bestiary_postgres_harness::{Harness, TestResult, debug};
use crate::durability::DurabilityError;
use crate::foundation::{ExactActorRef, MessageType, decode_wire_envelope};
use crate::gameplay_transport::{
    ComposedFreshAdmission,
    capabilities::SelectedCapabilities,
    connection::{
        AdmissionRefusal, AdmittedSession, ConnectionEnd, FreshAdmissionAttempt,
        FreshAdmissionAuthority, IDLE_LIVENESS, LivenessPolicy, serve_admitted,
    },
    tcp_tls::{read_frame, write_frame},
    world_spatial::{ChannelEntities, WorldSpatialObservation},
};
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus,
    chat::{self, ChatDisposition, ChatIntent, ChatSpeechMode},
    decode_command_result, encode_client_command,
    party::*,
    party_skull::{CAPABILITY_PARTY_SKULL_V1, PartyIcon},
    world_spatial_entities::{
        DeltaSidecar, EntityFields, EntityRef, decode_world_spatial_entities_delta_with_sidecar,
    },
};
use std::time::Duration;
use tokio::io::{AsyncWriteExt, DuplexStream};

const CAPABILITIES: [u32; 3] = [6, CAPABILITY_PARTY_V1, CAPABILITY_PARTY_SKULL_V1];

// Exercise the real visibility and shield readers while isolating the held-lane
// probe check from main's separate staff refresh, which has its own DB deadline.
struct ShieldObserver<'a, 'owner, 'store, 'runtime>(
    &'a ComposedFreshAdmission<'owner, 'store, 'runtime>,
);

impl FreshAdmissionAuthority for ShieldObserver<'_, '_, '_, '_> {
    async fn admit(
        &self,
        attempt: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        self.0.admit(attempt).await
    }

    async fn background_operation<F: std::future::Future>(&self, future: F) -> F::Output {
        self.0.background_operation(future).await
    }

    async fn observe(&self, actor: ExactActorRef) -> Option<WorldSpatialObservation> {
        self.0.observe(actor).await
    }

    async fn observe_visible_entities(&self, actor: ExactActorRef) -> Option<ChannelEntities> {
        self.0.observe_visible_entities(actor).await
    }

    fn party_icon_updates(
        &self,
        admitted: AdmittedSession,
    ) -> Option<tokio::sync::watch::Receiver<()>> {
        self.0.party_icon_updates(admitted)
    }

    async fn observe_party_icons(
        &self,
        admitted: AdmittedSession,
    ) -> Result<Vec<PartyIcon>, DurabilityError> {
        self.0.observe_party_icons(admitted).await
    }

    async fn observe_party_icons_for_push(
        &self,
        admitted: AdmittedSession,
    ) -> Result<Vec<PartyIcon>, DurabilityError> {
        self.0.observe_party_icons_for_push(admitted).await
    }
}

pub(super) async fn leadership_refreshes_invitee_and_remote_successor(
    harness: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut [AdmittedSession],
    targets: &[EntityRef],
    [old_character, new_character]: [[u8; 16]; 2],
) -> TestResult {
    let [old, new, invitee] = admitted else {
        return Err("leader, successor and pending invitee required".into());
    };
    let accepted = roundtrip(owner, new, &[Step::Query, Step::Accept]).await?;
    assert_eq!(accepted[0].invitations.len(), 1);
    assert_eq!(accepted[1].disposition, PartyDisposition::Ok);

    // Another Channel owns an independent subscription map and database socket.
    // Its successor subscription never sees the writer's local fanout.
    let remote = crate::gameplay_transport::party_skull::PartyIconUpdates::default();
    let mut successor = remote
        .subscribe(new_character)
        .ok_or("remote successor subscription")?;
    let mut listener = sqlx::postgres::PgListener::connect_with(&harness.pool).await?;
    listener
        .listen(&crate::durability::world_party::ingress::party_icon_topic(
            *old.world_id.as_bytes(),
        ))
        .await?;

    let mut observing = *invitee;
    observing.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &CAPABILITIES)
            .ok_or("invitee party shield offer")?;
    let generation = observing.continuity.connection_generation;
    let (mut server, mut client) = tokio::io::duplex(64 << 10);
    let serving = async move { serve_admitted(&mut server, observing, owner, IDLE_LIVENESS).await };
    let driving = async move {
        icon_snapshot_revision(&mut client, generation).await?;
        wait_shields(&mut client, generation, targets, [1, 11, 0]).await?;
        tokio::time::timeout(Duration::from_secs(4), async {
            let _foreground = harness.root.foreground_demand()?;
            let passed = roundtrip(owner, old, &[Step::Query, Step::Pass(new_character)]).await?;
            assert_eq!(passed[1].disposition, PartyDisposition::Ok);
            let remote_wake = async {
                assert!(remote.receive(&mut listener).await?);
                successor.changed().await?;
                Ok::<(), Box<dyn std::error::Error>>(())
            };
            tokio::try_join!(
                wait_shields(&mut client, generation, targets, [11, 1, 0]),
                remote_wake,
            )?;
            Ok::<(), Box<dyn std::error::Error>>(())
        })
        .await
        .map_err(|_| "pending invitee shield and remote successor wake must follow the committed transfer")??;
        client.shutdown().await?;
        Ok::<(), Box<dyn std::error::Error>>(())
    };
    let (end, result) = tokio::time::timeout(Duration::from_secs(30), async {
        tokio::join!(Box::pin(serving), driving)
    })
    .await?;
    result?;
    let ConnectionEnd::AdmittedThenDisconnected(ended) = end else {
        return Err(format!("invitee connection: {end:?}").into());
    };
    let original = invitee.continuity.selected_capabilities;
    invitee.continuity = ended.continuity;
    invitee.continuity.selected_capabilities = original;

    let returned = roundtrip(owner, new, &[Step::Query, Step::Pass(old_character)]).await?;
    assert_eq!(returned[1].disposition, PartyDisposition::Ok);
    Ok(())
}

pub(super) async fn check(
    harness: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut [AdmittedSession],
    targets: &[EntityRef],
    successor: [u8; 16],
) -> TestResult {
    let [old, new, other] = admitted else {
        return Err("three live party members required".into());
    };
    assert_eq!(targets.len(), 3);
    let selected = SelectedCapabilities::select(owner.offered_capabilities(), &CAPABILITIES)
        .filter(|selected| selected.contains(CAPABILITY_PARTY_SKULL_V1))
        .ok_or("party shield offer")?;
    let observing = |mut session: AdmittedSession| {
        session.continuity.selected_capabilities = selected;
        session
    };
    let [old_session, mut new_session, other_session] =
        [observing(*old), observing(*new), observing(*other)];
    let chat_capabilities = [
        6,
        chat::CAPABILITY_CHAT_V1,
        CAPABILITY_PARTY_V1,
        CAPABILITY_PARTY_SKULL_V1,
    ];
    new_session.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &chat_capabilities)
            .filter(|selected| selected.as_slice() == chat_capabilities)
            .ok_or("party shield and chat offer")?;
    let (old_server, mut old_client) = tokio::io::duplex(64 << 10);
    let (new_server, mut new_client) = tokio::io::duplex(64 << 10);
    let (mut other_server, mut other_client) = tokio::io::duplex(64 << 10);
    let observer = ShieldObserver(owner);
    let policy = LivenessPolicy {
        interval: Duration::from_millis(750),
        missed_limit: 10,
    };
    let generation = |session: AdmittedSession| session.continuity.connection_generation;
    let serving = |mut stream, session| async move {
        serve_admitted(&mut stream, session, owner, policy).await
    };
    let driving = async move {
        tokio::try_join!(
            icon_snapshot_revision(&mut old_client, generation(old_session)),
            icon_snapshot_revision(&mut new_client, generation(new_session)),
            icon_snapshot_revision(&mut other_client, generation(other_session)),
        )?;
        let initial = [4, 3, 3];
        tokio::try_join!(
            wait_shields(&mut old_client, generation(old_session), targets, initial),
            wait_shields(&mut new_client, generation(new_session), targets, initial),
            wait_shields(
                &mut other_client,
                generation(other_session),
                targets,
                initial
            ),
        )?;
        // A successful initial background read clears any prior foreground window.
        // Hold the new foreground demand through the assertion so a periodic
        // visibility read cannot be the source of the transferred shields.
        tokio::time::timeout(Duration::from_secs(4), async {
            let _foreground = harness.root.foreground_demand()?;
            let command_id = old_session.continuity.next_command_id;
            let old_generation = generation(old_session);
            let roster = send_party(&mut old_client, old_generation, command_id, None).await?;
            assert_eq!(roster.members.len(), 3);
            let handle = crate::gameplay_transport::party_command::party_member_handle(old_session, successor)
                .ok_or("successor handle")?;
            assert!(roster.members.iter().any(|member| member.handle == handle && !member.leader));
            let result = send_party(
                &mut old_client,
                old_generation,
                command_id + 1,
                Some(PartyIntent::PassLeadership(handle)),
            ).await?;
            assert_eq!(result.disposition, PartyDisposition::Ok);
            let transferred = [3, 4, 3];
            tokio::try_join!(
                wait_shields(&mut old_client, old_generation, targets, transferred),
                wait_shields(&mut new_client, generation(new_session), targets, transferred),
                wait_shields(&mut other_client, generation(other_session), targets, transferred),
            )?;
            for (offset, text, shields) in [
                (0, "/sharedxp on", [7, 8, 7]),
                (1, "/sharedxp off", transferred),
            ] {
                let payload = chat::encode_chat_intent(&ChatIntent::Say {
                    mode: ChatSpeechMode::Say,
                    text: text.into(),
                })
                .map_err(debug)?;
                let receipt = send_live_command(
                    &mut new_client,
                    generation(new_session),
                    new_session.continuity.next_command_id + offset,
                    chat::COMMAND_TYPE_CHAT_INTENT,
                    &payload,
                    |payload| chat::decode_chat_intent_result(payload).map_err(|error| debug(error).into()),
                )
                .await?;
                assert_eq!(receipt.disposition, ChatDisposition::Ok);
                assert_eq!(receipt.wait_seconds, 0);
                tokio::try_join!(
                    wait_shields(&mut old_client, old_generation, targets, shields),
                    wait_shields(&mut new_client, generation(new_session), targets, shields),
                    wait_shields(&mut other_client, generation(other_session), targets, shields),
                )?;
            }
            Ok::<(), Box<dyn std::error::Error>>(())
        })
        .await
        .map_err(|_| "all three members must receive the committed leadership and shared-XP shields before a background turn")??;

        // Read a probe before taking the lane, then keep it held across another
        // visibility tick and probe. A stalled read prevents the second probe.
        read_probe(&mut other_client, generation(other_session)).await?;
        let lane = owner
            .spell_lane
            .acquire()
            .await
            .map_err(|_| "fixture spell lane is parked")?;
        tokio::time::timeout(Duration::from_secs(3), async {
            read_probe(&mut other_client, generation(other_session)).await?;
            read_probe(&mut other_client, generation(other_session)).await
        })
        .await
        .map_err(|_| "liveness probe must arrive while the spell lane is held")??;
        drop(lane);
        old_client.shutdown().await?;
        new_client.shutdown().await?;
        other_client.shutdown().await?;
        Ok::<(), Box<dyn std::error::Error>>(())
    };
    let (old_end, new_end, other_end, result) =
        tokio::time::timeout(Duration::from_secs(30), async {
            tokio::join!(
                Box::pin(serving(old_server, old_session)),
                Box::pin(serving(new_server, new_session)),
                Box::pin(serve_admitted(
                    &mut other_server,
                    other_session,
                    &observer,
                    policy
                )),
                driving,
            )
        })
        .await?;
    result?;
    for (entry, end) in [(old, old_end), (new, new_end), (other, other_end)] {
        let ConnectionEnd::AdmittedThenDisconnected(mut current) = end else {
            return Err(format!("live party peer ended: {end:?}").into());
        };
        current.continuity.selected_capabilities = entry.continuity.selected_capabilities;
        *entry = current;
    }
    Ok(())
}

async fn send_party(
    client: &mut DuplexStream,
    generation: u64,
    command_id: u64,
    intent: Option<PartyIntent>,
) -> TestResult<PartyResult> {
    let (command_type, payload) = match intent {
        Some(intent) => (
            COMMAND_TYPE_PARTY_INTENT,
            encode_party_intent(intent).map_err(debug)?,
        ),
        None => (COMMAND_TYPE_PARTY_QUERY, Vec::new()),
    };
    send_live_command(
        client,
        generation,
        command_id,
        command_type,
        &payload,
        |payload| decode_party_result(payload).map_err(|error| debug(error).into()),
    )
    .await
}

async fn send_live_command<T>(
    client: &mut DuplexStream,
    generation: u64,
    command_id: u64,
    command_type: u32,
    payload: &[u8],
    decode: impl FnOnce(&[u8]) -> TestResult<T>,
) -> TestResult<T> {
    let frame = encode_client_command(
        generation,
        &ClientCommandValue {
            command_id,
            command_type,
            payload,
        },
    )
    .map_err(debug)?;
    write_frame(client, &frame).await?;
    loop {
        let frame = read_live_frame(client, generation).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        if envelope.message_type() == MessageType::CommandResult {
            let result = decode_command_result(envelope.payload()).map_err(debug)?;
            assert_eq!(result.command_id, command_id);
            assert_eq!(result.status, CommandStatus::Accepted);
            return decode(result.payload);
        }
    }
}

async fn wait_shields(
    client: &mut DuplexStream,
    generation: u64,
    targets: &[EntityRef],
    expected: [u8; 3],
) -> TestResult {
    let fields = EntityFields::selected(&CAPABILITIES);
    loop {
        let frame = read_live_frame(client, generation).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        if envelope.message_type() != MessageType::StateDelta {
            continue;
        }
        let delta =
            oteryn_protocol_oteryn::decode_state_delta(envelope.payload()).map_err(debug)?;
        if delta.domain_id
            != oteryn_protocol_oteryn::world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY
        {
            continue;
        }
        let (_, _, sidecar) =
            decode_world_spatial_entities_delta_with_sidecar(delta.payload, fields)
                .map_err(debug)?;
        if let Some(DeltaSidecar::PartyIcons(icons)) = sidecar
            && targets.iter().zip(expected).all(|(target, shield)| {
                icons
                    .iter()
                    .any(|icon| icon.entity == *target && icon.shield == shield)
            })
        {
            return Ok(());
        }
    }
}

async fn read_probe(client: &mut DuplexStream, generation: u64) -> TestResult {
    loop {
        let frame = read_frame(client).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        if envelope.message_type() == MessageType::LivenessProbe {
            let probe =
                oteryn_protocol_oteryn::decode_liveness_probe(envelope.payload()).map_err(debug)?;
            let ack =
                oteryn_protocol_oteryn::encode_liveness_ack(generation, probe, 0).map_err(debug)?;
            write_frame(client, &ack).await?;
            return Ok(());
        }
    }
}
