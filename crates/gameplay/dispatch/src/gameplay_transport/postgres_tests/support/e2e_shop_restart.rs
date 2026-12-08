use super::{
    TestResult,
    fixture::{Harness, debug},
};
use crate::{
    content::{ContentActivationController, NativeEntryContentPin},
    durability::runtime_scope_assignment::{
        AssignmentCommand, AssignmentOutcome, AssignmentReceipt, AssignmentRequest, ControlActor,
        NodeIncarnationProof, OperationKey, RuntimeScopeAssignment, RuntimeScopeAssignmentWriter,
    },
    foundation::{ChannelContentPin, RuntimeScopeRefV1},
    gameplay_transport::{
        ComposedFreshAdmission,
        world_required_capabilities::{BoundRequiredCapabilities, offered_for_scope},
    },
};
use std::time::Duration;

pub(super) use super::source_boss_handoff_fixtures::publish_source_boss_successor_readiness as publish_ready;

pub(super) fn channel_pin(pin: &NativeEntryContentPin, sequence: u64) -> ChannelContentPin {
    let entry = pin.entry_start();
    ChannelContentPin::from_activation(
        pin.identity().world_id(),
        sequence,
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        pin.frame_binding().digest(),
        pin.qualified_room().map_revision_digest(),
        (entry.x, entry.y, entry.floor),
    )
}

pub(super) async fn reset_content(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    previous_sequence: u64,
) -> TestResult<(ContentActivationController, NativeEntryContentPin)> {
    // The shop uses the original NPC placement frame. Use a source-qualified
    // room with proven House absence for the subsequent production reset.
    let world = owner.world_id;
    let (content, pin) = super::death_ml_loss_composed_fixtures::production_generation_with_source(
        world,
        "content-1",
        Some(include_bytes!(
            "../../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
        )),
    )?;
    assert!(
        h.root
            .record_content_activation(
                &crate::durability::content_activation::ContentActivationRequest {
                    world_id: world,
                    channel_id: owner.channel_id,
                    activation_sequence: previous_sequence + 1,
                    previous_sequence: Some(previous_sequence),
                    server_artifact_digest: pin.identity().server_artifact_digest(),
                    client_artifact_digest: pin.identity().client_artifact_digest(),
                    frame_binding_digest: pin.frame_binding().digest(),
                }
            )
            .await?
    );
    Ok((content, pin))
}

pub(super) async fn replace_scope(
    h: &Harness,
    scope: RuntimeScopeRefV1,
    successor: &NodeIncarnationProof,
) -> TestResult<AssignmentReceipt> {
    let predecessor = h
        .root
        .read_runtime_scope_predecessor(scope)
        .await
        .map_err(debug)?
        .ok_or("shop scope predecessor")?;
    sqlx::query(
        "INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,2) ON CONFLICT DO NOTHING",
    )
    .bind(scope.world_id().as_bytes().as_slice())
    .bind(scope.channel_id().ok_or("shop channel")?.as_bytes().as_slice())
    .execute(&h.pool)
    .await?;
    use sha2::Digest;
    let writer = RuntimeScopeAssignmentWriter::open(h.root.clone(), "sequencer-writer")
        .await
        .map_err(debug)?;
    let AssignmentOutcome::Committed(moved) = writer
        .submit(&AssignmentRequest {
            operation_key: OperationKey::from_bytes(
                sha2::Sha256::digest(predecessor.ownership_generation.to_be_bytes()).into(),
            ),
            actor: ControlActor::new("oteryn_test_admin").map_err(debug)?,
            command: AssignmentCommand::Replace {
                scope,
                predecessor,
                target: successor.fact(),
            },
        })
        .await
        .map_err(debug)?
    else {
        return Err("shop scope replacement refused".into());
    };
    assert_eq!(
        moved.assignment.ownership_generation,
        predecessor.ownership_generation + 1
    );
    Ok(moved)
}

pub(super) async fn replace_source_custody(
    h: &Harness,
    successor: &NodeIncarnationProof,
) -> TestResult {
    h.root
        .revoke_node_registration(h.node.fact())
        .await
        .map_err(debug)?;
    h.root
        .claim_native_admission_source_custody(successor)
        .await?;
    Ok(())
}

pub(super) async fn drain_retired_holder(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    room: &crate::content::QualifiedNativeEntryRoom,
    deadline: i64,
) -> TestResult<(AssignmentReceipt, u64)> {
    let world = owner.world_id;
    let cells = room.movement_cells();
    let map = cells.scope().map_revision.as_str();
    let server = room.compiled().server_digest();
    let client = room.compiled().client_digest();
    let frame = room.frame_binding().digest();
    assert!(sqlx::query_scalar::<_, bool>(
        "SELECT game_world_reset_initialize(encode($1,'hex')::uuid,$2,$3,$2,$4,$5,'TIBIA_SERVER_SAVE_BERLIN_06',1)",
    )
    .bind(world.as_bytes().as_slice()).bind(server.as_slice()).bind(map)
    .bind(client.as_slice()).bind(frame.as_slice()).fetch_one(&h.pool).await?);
    assert!(sqlx::query_scalar::<_, bool>(
        "SELECT game_world_reset_publish(encode($1,'hex')::uuid,0,$2,$3,$2,$4,$5,'[]'::jsonb,1)",
    )
    .bind(world.as_bytes().as_slice()).bind(server.as_slice()).bind(map)
    .bind(client.as_slice()).bind(frame.as_slice()).fetch_one(&h.pool).await?);
    let reset = h
        .root
        .retiring_world_reset(world)
        .await?
        .ok_or("retiring shop reset")?;
    let scope = RuntimeScopeRefV1::channel(world, owner.channel_id);
    let moved = replace_scope(h, scope, owner.holder).await?;

    // Wait for the persisted deadline on the database clock. The reset owner
    // enforces that same deadline again under its deciding transaction.
    let mut clock = tokio::time::interval(Duration::from_secs(1));
    loop {
        clock.tick().await;
        let expired: bool =
            sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint >= $1")
                .bind(deadline)
                .fetch_one(&h.pool)
                .await?;
        if expired {
            break;
        }
    }
    let epoch = h
        .root
        .finish_world_reset(owner.character, owner.holder, &reset, room, room)
        .await
        .map_err(debug)?
        .ok_or("shop reset did not drain")?;
    publish_ready(h, owner.holder, &moved).await?;
    Ok((moved, epoch))
}

pub(super) fn replacement_capabilities(
    assignment: &RuntimeScopeAssignment,
) -> TestResult<std::sync::Arc<BoundRequiredCapabilities>> {
    Ok(BoundRequiredCapabilities::for_channel_boot(
        &[],
        assignment.scope,
        assignment.ownership_generation,
        "policy-1",
        offered_for_scope(false, None),
    )
    .map_err(debug)?)
}
