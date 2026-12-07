use super::{
    Dependencies, TestResult,
    fixture::{Harness, debug, id},
};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::GameSessionId;
use crate::gameplay_transport::{
    ComposedFreshAdmission,
    capabilities::{BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities},
    connection::{AdmittedSession, ControllerBinding, FreshAdmissionAuthority, SessionContinuity},
    last_position::AdmissionPosition,
};
use oteryn_protocol_oteryn::{self as protocol, CommandStatus};
use protocol::weapon_proficiency::{
    COMMAND_TYPE_PROFICIENCY_SELECT_PERK, ModificationOperation, ModificationReply,
    ModificationRequest, ModificationResult, SelectPerkReply, SelectPerkRequest, SelectPerkResult,
};
use protocol::weapon_proficiency_receipt::{self as wire, Reply, Request, Submission};
use protocol::weapon_proficiency_state::COMMAND_TYPE_WEAPON_PROFICIENCY_STATE;
use std::num::{NonZeroU32, NonZeroU64};
use tokio::io::{AsyncWriteExt, DuplexStream};

use super::proficiency_select_perk_fixtures::connection;

// The round trip covers two submissions, a fresh placement and a foreign session.
#[allow(clippy::too_many_lines)]
pub(super) async fn exercise(
    harness: &Harness,
    deps: &Dependencies,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut original: AdmittedSession,
    sword: NonZeroU32,
) -> TestResult {
    let actor = original.runtime_actor.ok_or("original actor")?;
    let gameplay = owner
        .current_quest_fence(original.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("original fence")?;
    assert!(owner.track_restored(
        original.game_session_id,
        actor,
        &AdmissionPosition::FirstLogin,
        gameplay
    ));
    original.continuity.selected_capabilities = SelectedCapabilities::select(
        BUNDLE_WORLD_OFFERED_CAPABILITIES,
        &[
            4,
            6,
            12,
            14,
            195,
            448,
            wire::CAPABILITY_WEAPON_PROFICIENCY_RECEIPT_V1,
        ],
    )
    .ok_or("receipt capabilities")?;
    assert!(
        original
            .continuity
            .selected_capabilities
            .contains(wire::CAPABILITY_WEAPON_PROFICIENCY_RECEIPT_V1)
    );
    let generation = original.continuity.connection_generation;
    let mut submission = None;
    assert!(
        connection(owner, original, async |client| {
            let (state, placement) = state(client, generation, 1, sword).await?;
            assert_eq!(placement, actor.placement_identity());
            assert!(state.revision > 0);
            let (status, selection) = send(
                client,
                generation,
                2,
                COMMAND_TYPE_PROFICIENCY_SELECT_PERK,
                &SelectPerkRequest {
                    definition: sword,
                    level: 0,
                    perk: Some(0),
                }
                .encode(),
            )
            .await?;
            assert_eq!(status, CommandStatus::Accepted);
            let selected = SelectPerkReply::decode(&selection).ok_or("select reply")?;
            assert_eq!(selected.result, SelectPerkResult::Accepted);

            let (state_after_select, _) = self::state(client, generation, 3, sword).await?;
            let (status, modified) = send(
                client,
                generation,
                4,
                ModificationOperation::Modify { level: 0 }.command_type(),
                &ModificationRequest {
                    definition: sword,
                    slot: 1,
                    operation: ModificationOperation::Modify { level: 0 },
                    expected_revision: state_after_select.revision,
                }
                .encode(),
            )
            .await?;
            assert_eq!(status, CommandStatus::Accepted);
            assert_eq!(
                ModificationReply::decode(&modified)
                    .ok_or("modify reply")?
                    .result,
                ModificationResult::Accepted
            );

            // Make the current slot differ from the original reply.
            let (state_after_modify, _) = self::state(client, generation, 5, sword).await?;
            let operation = ModificationOperation::RankUp;
            let (status, ranked) = send(
                client,
                generation,
                6,
                operation.command_type(),
                &ModificationRequest {
                    definition: sword,
                    slot: 1,
                    operation,
                    expected_revision: state_after_modify.revision,
                }
                .encode(),
            )
            .await?;
            assert_eq!(status, CommandStatus::Accepted);
            let ranked = ModificationReply::decode(&ranked).ok_or("rank reply")?;
            assert_eq!(ranked.result, ModificationResult::Accepted);
            assert_eq!(ranked.slot.ok_or("ranked slot")?.rank, 1);

            submission = Some((placement, selection, modified));
            Ok(())
        })
        .await?
    );
    let (actor_placement, selection, modification) =
        submission.ok_or("original submission replies")?;
    let select_key = Request {
        actor_placement,
        original_session: protocol::GameSessionId::decode(original.game_session_id.as_bytes())
            .map_err(debug)?,
        original_command_id: NonZeroU64::new(2).ok_or("select ID")?,
        submission: Submission::Select,
    };
    let modify_key = Request {
        original_command_id: NonZeroU64::new(4).ok_or("modify ID")?,
        submission: Submission::Modify,
        ..select_key
    };
    let mut current = original;
    super::item_forge_fixtures::recovery::fresh_login(harness, owner, deps, &mut current).await?;
    assert_ne!(current.game_session_id, original.game_session_id);
    assert_ne!(
        current
            .runtime_actor
            .ok_or("fresh actor")?
            .placement_identity(),
        actor_placement
    );
    assert!(
        owner
            .weapon_proficiency_receipt_query(original, select_key)
            .await
            .is_none()
    );

    let mut stale = current;
    let mut stale_fence = stale.item_fence.ok_or("current fence")?;
    stale.continuity.connection_generation += 1;
    stale_fence.connection_generation =
        crate::foundation::ConnectionGeneration::new(stale.continuity.connection_generation)
            .map_err(debug)?;
    stale.item_fence = Some(stale_fence);
    assert!(
        owner
            .weapon_proficiency_receipt_query(stale, select_key)
            .await
            .is_none()
    );

    let snapshot = || {
        sqlx::query_as::<_, (i64, i64, String)>(
        "SELECT (SELECT count(*) FROM game_character_proficiency_receipts), \
                (SELECT balance FROM game_character_forge_dust), \
                (SELECT character_revision::text FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid)",
    ).bind(id(41).to_vec()).fetch_one(&harness.pool)
    };
    let before = snapshot().await?;
    let generation = current.continuity.connection_generation;
    assert!(
        connection(owner, current, async |client| {
            assert_eq!(
                lookup(client, generation, 1, select_key).await?,
                [&[1], selection.as_slice()].concat()
            );
            assert_eq!(
                lookup(client, generation, 2, modify_key).await?,
                [&[2], modification.as_slice()].concat()
            );
            let busy = crate::gameplay_transport::fixture_checkout(
                owner.root.checkout_semantic_pass(),
            )?;
            let blocked = tokio::time::timeout(
                std::time::Duration::from_secs(3),
                send(client, generation, 2, wire::COMMAND_TYPE_WEAPON_PROFICIENCY_RECEIPT, &modify_key.encode()),
            ).await??;
            assert_eq!(blocked, (CommandStatus::DuplicateReplay, Vec::new()));
            busy.run(|_, _| Box::pin(async { Ok(()) })).await?;
            let recovered = send(
                client, generation, 2, wire::COMMAND_TYPE_WEAPON_PROFICIENCY_RECEIPT,
                &modify_key.encode(),
            ).await?;
            assert_eq!(recovered, (CommandStatus::DuplicateReplay, [&[2], modification.as_slice()].concat()));
            let unknown = Request {
                original_command_id: NonZeroU64::MAX,
                ..select_key
            };
            assert_eq!(
                Reply::decode(&lookup(client, generation, 3, unknown).await?),
                Some(Reply::NotFound)
            );
            Ok(())
        })
        .await?
    );
    assert_eq!(
        snapshot().await?,
        before,
        "lookup leaves durable progression and dust alone"
    );

    let mut legacy = current;
    legacy.continuity.selected_capabilities =
        SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &[4, 6, 12, 14, 195, 448])
            .ok_or("legacy capabilities")?;
    let payload = owner
        .weapon_proficiency_state_query(legacy, sword.get())
        .await
        .ok_or("legacy shaping state")?;
    assert!(protocol::weapon_proficiency_state::State::decode(&payload).is_some());
    assert!(
        owner
            .weapon_proficiency_receipt_query(legacy, select_key)
            .await
            .is_none()
    );

    harness.seed_appearance_observer().await?;
    // The successor already used the observer helper's default transport and nonce.
    super::appearance_change_postgres_fixtures::observer_visibility_tests::admit_peer(
        harness,
        101,
        111,
        12,
        Some([112; 32]),
    )
    .await?;
    let peer_session = GameSessionId::decode(&id(111)).map_err(debug)?;
    let peer_actor =
        super::appearance_change_postgres_fixtures::observer_visibility_tests::initialize_peer(
            deps, owner, 101, 111,
        )
        .await?;
    let peer = FreshAdmissionStore::from_root(harness.root.clone())
        .current_session(peer_session)
        .await?;
    let peer_fence = crate::gameplay_transport::item_fence_of(peer).ok_or("peer fence")?;
    assert_ne!(peer_fence.character_id, gameplay.character_id);
    let peer_capabilities = SelectedCapabilities::select(
        BUNDLE_WORLD_OFFERED_CAPABILITIES,
        &[
            4,
            6,
            195,
            448,
            wire::CAPABILITY_WEAPON_PROFICIENCY_RECEIPT_V1,
        ],
    )
    .ok_or("peer receipt capabilities")?;
    let peer = AdmittedSession {
        game_session_id: peer_session,
        runtime_actor: Some(peer_actor),
        item_fence: Some(peer_fence),
        controller: Some(ControllerBinding {
            transport: peer.current_transport().ok_or("peer transport")?,
            account_id: id(100),
        }),
        continuity: SessionContinuity {
            connection_generation: peer_fence.connection_generation.get(),
            selected_capabilities: peer_capabilities,
            ..SessionContinuity::FRESH
        },
        ..current
    };
    assert!(
        connection(owner, peer, async |client| {
            for (id, request) in [(1, select_key), (2, modify_key)] {
                assert_eq!(
                    Reply::decode(
                        &lookup(client, peer.continuity.connection_generation, id, request).await?
                    ),
                    Some(Reply::NotFound)
                );
            }
            Ok(())
        })
        .await?
    );
    eprintln!(
        "weapon_proficiency_receipt: original select/modify bytes, fresh login, unknown and foreign keys, fences and capability gate verified"
    );
    Ok(())
}

async fn state(
    client: &mut DuplexStream,
    generation: u64,
    id: u64,
    definition: NonZeroU32,
) -> TestResult<(protocol::weapon_proficiency_state::State, [u8; 16])> {
    let (status, bytes) = send(
        client,
        generation,
        id,
        COMMAND_TYPE_WEAPON_PROFICIENCY_STATE,
        &definition.get().to_be_bytes(),
    )
    .await?;
    assert_eq!(status, CommandStatus::Accepted);
    wire::decode_state_with_actor(&bytes).ok_or_else(|| "negotiated actor placement".into())
}

async fn lookup(
    client: &mut DuplexStream,
    generation: u64,
    id: u64,
    request: Request,
) -> TestResult<Vec<u8>> {
    let (status, bytes) = send(
        client,
        generation,
        id,
        wire::COMMAND_TYPE_WEAPON_PROFICIENCY_RECEIPT,
        &request.encode(),
    )
    .await?;
    assert_eq!(status, CommandStatus::Accepted);
    Ok(bytes)
}

async fn send(
    client: &mut DuplexStream,
    generation: u64,
    id: u64,
    command_type: u32,
    payload: &[u8],
) -> TestResult<(CommandStatus, Vec<u8>)> {
    let frame = protocol::encode_client_command(
        generation,
        &protocol::ClientCommandValue {
            command_id: id,
            command_type,
            payload,
        },
    )
    .map_err(debug)?;
    client.write_u32(u32::try_from(frame.len())?).await?;
    client.write_all(&frame).await?;
    loop {
        let frame = crate::gameplay_transport::tcp_tls::read_frame(client).await?;
        let envelope = protocol::decode_wire_envelope(&frame).map_err(debug)?;
        if envelope.message_type() == protocol::MessageType::CommandResult {
            let result = protocol::decode_command_result(envelope.payload()).map_err(debug)?;
            assert_eq!(result.command_id, id);
            return Ok((result.status, result.payload.to_vec()));
        }
    }
}

pub(super) async fn named_house(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("House actor")?;
    assert!(owner.runtime.lock().await.house_actor_state(actor, admitted.game_session_id).is_ok());
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        BUNDLE_WORLD_OFFERED_CAPABILITIES,
        &[4, 6, 195, 448, wire::CAPABILITY_WEAPON_PROFICIENCY_RECEIPT_V1],
    ).ok_or("House receipt capabilities")?;
    assert!(admitted.continuity.selected_capabilities.command_selected(wire::COMMAND_TYPE_WEAPON_PROFICIENCY_RECEIPT));
    let request = Request {
        actor_placement: actor.placement_identity(),
        original_session: admitted.game_session_id,
        original_command_id: NonZeroU64::MAX,
        submission: Submission::Select,
    };
    assert!(connection(owner, admitted, async |client| {
        let reply = lookup(client, admitted.continuity.connection_generation, 1, request).await?;
        assert_eq!(Reply::decode(&reply), Some(Reply::NotFound));
        Ok(())
    }).await?);
    Ok(())
}
