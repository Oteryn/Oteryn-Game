//! Only explicit instance and base rotations write receipts. Ordinary map USE leaves chairs alone.
use super::super::item_mutation_receipt::{recover, reserve};
use super::super::parameter_spell_fixtures::exchange;
use super::{TestResult, debug, id};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{AdmittedSession, FreshAdmissionAuthority};
use crate::gameplay_transport::item_rotate::{Target, execute};
use crate::gameplay_transport::item_view::ItemKey;
use crate::map::overlay::TilePos;
use crate::map::view::{MapFacts, placement_key};
use oteryn_protocol_oteryn::item_rotate;
use oteryn_protocol_oteryn::world_object::{
    COMMAND_TYPE_USE_INTENT, UseDisposition, UseTarget, WorldObjectTarget,
    decode_use_intent_target, decode_use_result, encode_use_intent,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Case {
    Replays,
    ReadFailure,
    Alias,
}

pub(super) async fn channel(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    pool: &sqlx::PgPool,
    case: Case,
) -> TestResult {
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        owner.offered_capabilities(),
        &[4, 6, 11, 12, 14, 15, 18, 693],
    )
    .ok_or("rotation capabilities")?;
    assert!(
        admitted
            .continuity
            .selected_capabilities
            .contains(item_rotate::CAPABILITY_ITEM_ROTATE_V1)
    );
    let item = id(73);
    let fence = admitted.item_fence.ok_or("rotation fence")?;
    let map = owner.bundle_map().ok_or("bundle map")?;
    let at = TilePos {
        x: 7,
        y: 0,
        floor: -7,
    };
    let key = placement_key(at, 1).ok_or("placement")?;
    let map_revision = owner.terrain_scope().ok_or("terrain scope")?.map_revision;
    let mut tx = pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id)
        VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item','oteryn:item.tibia.i2358','definition-r1',1,1,encode($1,'hex')::uuid)")
        .bind(item.as_slice()).bind(admitted.world_id.as_bytes().as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_ground_locations(item_instance_id,world_id,channel_id,runtime_scope_ownership_generation,spatial_position,
        corpse_ref,map_revision,content_revision,native_room_placement_context,stack_ordinal)
        VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,$4::text::numeric,
          int4send(7)||int4send(0)||int2send(-7::smallint),decode('01','hex'),$5,'definition-r1',
          decode('01','hex'),nextval('game_item_ground_stack_ordinal_seq'))")
        .bind(item.as_slice()).bind(admitted.world_id.as_bytes().as_slice()).bind(admitted.channel_id.as_bytes().as_slice())
        .bind(fence.scope_ownership_generation.get().to_string()).bind(map_revision).execute(&mut *tx).await?;
    tx.commit().await?;

    let placement = [&map.overlay.base().digest()[..], &key.to_be_bytes()].concat();
    if case == Case::Alias {
        let target = WorldObjectTarget {
            placement,
            expected_revision: 0,
        };
        let wire = item_rotate::encode(&UseTarget::WorldObject(target.clone())).map_err(debug)?;
        let command = admitted.continuity.next_command_id;
        assert_eq!(
            execute(owner, admitted, command, Target::Map(target), &wire).await,
            Some(UseDisposition::Committed)
        );
        // The durable 6466 receipt has these exact bytes and this command ID.
        // Change only the command type on the first request through live ingress.
        let (replies, _) = exchange(
            owner,
            &mut admitted,
            &[(COMMAND_TYPE_USE_INTENT, wire)],
            false,
            false,
        )
        .await?;
        assert_eq!(
            decode_use_result(&replies[0].1).map_err(debug)?,
            UseDisposition::StaleState
        );
        assert_eq!(map.facts.object_revision(key), 1);
        return Ok(());
    }

    let intent = item_rotate::encode(&UseTarget::Item(std::num::NonZeroU64::MIN)).map_err(debug)?;
    let (stream, reference) = reserve(owner, &admitted, &intent)?;
    let result = execute(
        owner,
        admitted,
        reference.command_id().get(),
        Target::Item(ItemKey::Instance(item)),
        &intent,
    )
    .await;
    assert_eq!(result, Some(UseDisposition::Committed));
    // The durable mutation committed, but ingress never published its result.
    owner.states.command_ingress.wait_for_use_receipt(reference);
    drop(stream);
    if case == Case::ReadFailure {
        return retry_resume_after_read_failure(owner, admitted, pool, reference, &intent).await;
    }
    let (next, payload) = recover(owner, admitted, reference).await?;
    admitted = next;
    assert_eq!(
        decode_use_result(&payload).map_err(debug)?,
        UseDisposition::Committed
    );

    for _ in 0..2 {
        tokio::time::sleep(crate::gameplay_transport::map_door::WORLD_ACTION_COOLDOWN).await;
        let target = WorldObjectTarget {
            placement: placement.clone(),
            expected_revision: map.facts.object_revision(key),
        };
        let intent = item_rotate::encode(&UseTarget::WorldObject(target.clone())).map_err(debug)?;
        let (stream, reference) = reserve(owner, &admitted, &intent)?;
        assert_eq!(
            execute(
                owner,
                admitted,
                reference.command_id().get(),
                Target::Map(target),
                &intent
            )
            .await,
            Some(UseDisposition::Committed)
        );
        // Lose the connection after the write but before the result reaches ingress.
        drop(stream);
        let (next, payload) = recover(owner, admitted, reference).await?;
        admitted = next;
        assert_eq!(
            decode_use_result(&payload).map_err(debug)?,
            UseDisposition::Committed
        );
    }
    assert_eq!(map.facts.object_revision(key), 2);
    let target = WorldObjectTarget {
        placement,
        expected_revision: 2,
    };
    let canonical = encode_use_intent(&target).map_err(debug)?;
    assert_eq!(canonical.len(), 46);
    // Non-minimal protobuf varints carry the same map target. Pad the outer
    // tag and length by four bytes each and the inner tag by eight.
    let mut long = Vec::new();
    for (value, padding) in [(canonical[0], 4), (canonical[1] + 8, 4), (canonical[2], 8)] {
        long.push(value | 0x80);
        long.extend(std::iter::repeat_n(0x80, padding - 1));
        long.push(0);
    }
    long.extend_from_slice(&canonical[3..]);
    assert_eq!(long.len(), 62);
    assert_eq!(
        decode_use_intent_target(admitted.continuity.selected_capabilities.as_slice(), &long)
            .map_err(debug)?
            .target,
        UseTarget::WorldObject(target.clone())
    );
    assert!(item_rotate::decode(&long).is_err());
    tokio::time::sleep(crate::gameplay_transport::map_door::WORLD_ACTION_COOLDOWN).await;
    let (replies, _) = exchange(
        owner,
        &mut admitted,
        &[
            (item_rotate::COMMAND_TYPE_ITEM_ROTATE, long.clone()),
            (COMMAND_TYPE_USE_INTENT, long.clone()),
        ],
        false,
        false,
    )
    .await?;
    assert_eq!(
        replies[0],
        (oteryn_protocol_oteryn::CommandStatus::Rejected, Vec::new())
    );
    assert_eq!(
        decode_use_result(&replies[1].1).map_err(debug)?,
        UseDisposition::NothingToUse
    );
    assert_eq!(map.facts.object_revision(key), 2);
    let rejected_id = admitted.continuity.next_command_id - 1;
    let receipts: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM game_terrain_tool_receipts
         WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric",
    )
    .bind(admitted.game_session_id.as_bytes().as_slice())
    .bind(rejected_id.to_string())
    .fetch_one(pool)
    .await?;
    assert_eq!(receipts, 0);

    // Nonminimal but valid explicit Rotate must retain the exact original bytes.
    let mut padded = vec![canonical[0] | 0x80, 0];
    padded.extend_from_slice(&canonical[1..]);
    assert_eq!(
        item_rotate::decode(&padded).map_err(debug)?,
        UseTarget::WorldObject(target)
    );
    tokio::time::sleep(crate::gameplay_transport::map_door::WORLD_ACTION_COOLDOWN).await;
    let (replies, _) = exchange(
        owner,
        &mut admitted,
        &[(item_rotate::COMMAND_TYPE_ITEM_ROTATE, padded.clone())],
        false,
        false,
    )
    .await?;
    assert_eq!(
        decode_use_result(&replies[0].1).map_err(debug)?,
        UseDisposition::Committed
    );
    let stored: Vec<u8> = sqlx::query_scalar(
        "SELECT intent FROM game_terrain_tool_receipts
         WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric",
    )
    .bind(admitted.game_session_id.as_bytes().as_slice())
    .bind((admitted.continuity.next_command_id - 1).to_string())
    .fetch_one(pool)
    .await?;
    assert_eq!(stored, padded);
    assert_eq!(map.facts.object_revision(key), 3);

    Ok(())
}

async fn retry_resume_after_read_failure(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    lost: AdmittedSession,
    pool: &sqlx::PgPool,
    reference: crate::foundation::CommandRef,
    intent: &[u8],
) -> TestResult {
    use super::super::{
        house_transfer_fixtures::RecoverySource, item_mutation_receipt::resume_replay_command,
    };
    use crate::foundation::{AuthenticatedTransportRefV1, GameSessionId};
    use crate::gameplay_transport::connection::{
        ConnectionEnd, ConnectionIdentifiers, ControlLossResult, admit_frame,
    };
    use oteryn_protocol_oteryn::recovery::{ClientResumeValue, encode_client_resume};

    struct Replacement(AuthenticatedTransportRefV1);
    impl ConnectionIdentifiers for Replacement {
        fn game_session_id(&self) -> Option<GameSessionId> {
            None
        }
        fn transport_ref(&self) -> Option<AuthenticatedTransportRefV1> {
            Some(self.0)
        }
    }

    super::super::maintain_ready(owner.root).await?;
    assert_eq!(
        owner
            .lose_control_for_cause(lost, std::time::Duration::ZERO, None)
            .await,
        ControlLossResult::Recorded,
    );
    let sequence = lost.continuity.server_sequence;
    let material = RecoverySource::token(71)?;
    let frame = encode_client_resume(&ClientResumeValue {
        game_session_id: lost.game_session_id,
        reconnect_material: material.as_bytes(),
        last_applied_server_sequence: sequence,
        schema_revision: 1,
        client_build_id: "rotation-receipt-read-failure",
        supported_capabilities: lost.continuity.selected_capabilities.as_slice(),
    })
    .map_err(debug)?;
    let transport = Replacement(AuthenticatedTransportRefV1::decode(&[71; 16]).map_err(debug)?);
    let (mut server, _client) = tokio::io::duplex(1 << 20);

    // Temporarily make the immutable lookup unavailable in this fixture database.
    sqlx::query(
        "ALTER FUNCTION game_item_route_receipt(uuid,numeric,uuid,uuid,uuid,uuid,numeric,numeric,numeric,bytea,bigint,bytea)
         RENAME TO held_rotation_receipt_lookup",
    ).execute(pool).await?;
    let first = admit_frame(&mut server, &frame, owner, &transport).await;
    sqlx::query(
        "ALTER FUNCTION held_rotation_receipt_lookup(uuid,numeric,uuid,uuid,uuid,uuid,numeric,numeric,numeric,bytea,bigint,bytea)
         RENAME TO game_item_route_receipt",
    ).execute(pool).await?;

    let ingress = &owner.states.command_ingress;
    assert!(
        ingress.pending_reconciliation(reference),
        "a receipt read error must leave the original command pending",
    );
    assert!(
        matches!(first, Err(ConnectionEnd::ResumeUnavailable)),
        "{first:?}"
    );
    let (_, reply) = resume_replay_command(
        owner,
        lost,
        reference,
        item_rotate::COMMAND_TYPE_ITEM_ROTATE,
        intent,
        sequence,
    )
    .await?;
    assert_eq!(
        decode_use_result(&reply).map_err(debug)?,
        UseDisposition::Committed
    );
    Ok(())
}
