use super::fixture::{Harness, debug, run};
use super::srx3_activity_source_fixture::prepare_player;
use super::{TestResult, reset};
use crate::durability::{DurabilityError, content_activation::ContentActivationRequest};
use crate::foundation::MovementLocalPosition;
use crate::gameplay_transport::{ComposedFreshAdmission, source_death::KillDrainError};

#[test]
fn fsboot_spite_global_bundle_frame_postgres() -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("fsboot-spite-global", || {
        run(async |admin| {
            reset();
            let (scene, bundle, issuance) =
                super::srx3_soul_war_world_fixture_fixtures::source_world_with_bundle(
                    MovementLocalPosition {
                        x: 33742,
                        y: 31639,
                        floor: 14,
                    },
                )?;
            assert_ne!(
                issuance.frame_binding_digest(),
                scene.pin.frame_binding_digest()
            );

            let h =
                Harness::create_with_admission_seed(admin, "fsboot_spite", false, false).await?;
            super::kill_reward_e2e_fixtures::scenario_thread::with_fixture(h, async |h| {
                let scope = super::fixture::fence(1)?.runtime_scope;
                let world = scope.world_id();
                let channel = scope.channel_id().ok_or("fixture Channel")?;
                sqlx::query(
                    "INSERT INTO game_control_scope_grants
                 VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)",
                )
                .bind(world.as_bytes().as_slice())
                .bind(channel.as_bytes().as_slice())
                .execute(&h.pool)
                .await?;
                assert!(
                    h.root
                        .record_content_activation(&ContentActivationRequest {
                            world_id: world,
                            channel_id: channel,
                            activation_sequence: issuance.activation_sequence(),
                            previous_sequence: None,
                            server_artifact_digest: issuance.server_artifact_digest(),
                            client_artifact_digest: issuance.client_artifact_digest(),
                            frame_binding_digest: issuance.frame_binding_digest(),
                        })
                        .await?
                );
                let active_reset: bool =
                    sqlx::query_scalar("SELECT EXISTS(SELECT FROM game_world_reset_active)")
                        .fetch_one(&h.pool)
                        .await?;
                assert!(!active_reset, "cold boot has no active reset row");

                let deps = scene.dependencies()?;
                let evidence = super::house_transfer_fixtures::RecoverySource::start(h).await?;
                super::house_transfer_fixtures::prepare_owned_session(h).await?;
                let seal = h.recovery.seal_current().map_err(debug)?;
                let authority = h
                    .root
                    .open_character_authority(&seal)
                    .await
                    .map_err(debug)?;
                let mut owner = deps.owner(h, &authority);
                owner.evidence = &evidence.evidence;
                owner.active_generation = scene.controller.active();
                owner.rooms =
                    crate::gameplay_transport::SeamRooms::new(Some(&scene.room), Some(&scene.room));
                let mut admitted = deps.admitted;
                prepare_player(h, &owner, &mut admitted, 500).await?;
                let registered = owner.owner_now().get();
                assert!(
                    owner
                        .register_world_spite_global(registered)
                        .await
                        .map_err(debug)?
                );
                let permit = owner
                    .optional_spell_lane_permit()
                    .await
                    .ok_or("Global spell lane")?;

                let interval_us = 14_000_000;
                let create_due = registered + interval_us;
                assert_create_rejected(h, &owner, &permit, create_due, "absent binding").await?;

                let assignment = h
                    .root
                    .read_runtime_scope_assignment(scope)
                    .await
                    .map_err(debug)?
                    .ok_or("fixture Channel assignment")?;
                let publish = || {
                    h.root.record_activation_bundle(
                        &h.node,
                        &assignment,
                        &scene.pin,
                        bundle.map_revision(),
                    )
                };
                publish().await?;
                let mut runtime_sql = h.pool.begin().await?;
                sqlx::query("SET LOCAL ROLE oteryn_game_runtime")
                    .execute(&mut *runtime_sql)
                    .await?;

                // Change only the binding's assignment. Runtime and the durable
                // assignment still agree, isolating the new deferred predicate.
                let stale = "UPDATE game_content_activation_bundle_bindings
                             SET assignment_revision=assignment_revision+1";
                assert_eq!(
                    sqlx::query(stale).execute(&mut *runtime_sql).await?.rows_affected(),
                    0,
                    "runtime role cannot directly replace a binding"
                );
                runtime_sql.rollback().await?;
                assert_eq!(sqlx::query(stale).execute(&h.pool).await?.rows_affected(), 1);
                let create_due = create_due + interval_us;
                assert_create_rejected(h, &owner, &permit, create_due, "stale binding").await?;

                let foreign_world = crate::foundation::WorldId::decode(&super::fixture::id(99))
                    .map_err(debug)?;
                let foreign_frame = crate::map::boot::bundle_frame_binding_digest(
                    foreign_world,
                    bundle.map_revision(),
                );
                assert_ne!(foreign_frame, scene.pin.frame_binding_digest());
                let wrong_frame = h
                    .root
                    .record_activation_bundle(&h.node, &assignment, &issuance, bundle.map_revision())
                    .await;
                assert!(
                    matches!(wrong_frame, Err(DurabilityError::Database(_))),
                    "{wrong_frame:?}"
                );

                // Simulate a foreign frame on the same map and exact assignment.
                // The privileged fixture can write it to exercise the receipt guard.
                let changed = sqlx::query(
                    "UPDATE game_content_activation_bundle_bindings
                     SET assignment_revision=$1::text::numeric, frame_digest=$2",
                )
                .bind(assignment.source_revision.to_string())
                .bind(foreign_frame.as_slice())
                .execute(&h.pool)
                .await?;
                assert_eq!(changed.rows_affected(), 1);
                let create_due = create_due + interval_us;
                assert_create_rejected(h, &owner, &permit, create_due, "foreign frame").await?;
                publish().await?;

                let create_due = create_due + interval_us;
                eprintln!("FSBOOT_SPITE_COLD_BUNDLE_CREATE_REACHED");
                assert!(
                    owner
                        .drive_spite_global_due(&permit, create_due)
                        .await
                        .map_err(debug)?,
                    "one create leaves only its later expiry pending"
                );
                let expiry_due = create_due + 5_000_000;
                assert!(
                    owner
                        .drive_spite_global_due(&permit, expiry_due)
                        .await
                        .map_err(debug)?
                );
                assert!(
                    owner
                        .drive_spite_global_due(&permit, expiry_due)
                        .await
                        .map_err(debug)?
                );

                let receipts: Vec<(String, String, i16, Vec<u8>)> = sqlx::query_as(
                    "SELECT r.creature_occurrence, l.item_instance_id::text, l.operation_kind,
                        r.creature_frame_digest
                 FROM game_spell_item_receipts r LEFT JOIN game_spell_item_lines l USING (transaction_id)
                 WHERE r.cause_kind=4 ORDER BY l.operation_kind",
                )
                .fetch_all(&h.pool)
                .await?;
                let [create, expire] = receipts.as_slice() else {
                    return Err(
                        format!("expected one create and one expiry, got {receipts:?}").into(),
                    );
                };
                assert_eq!((create.2, expire.2), (1, 2));
                assert_eq!(expire.0, create.0.replace(":create", ":expire"));
                assert_eq!(create.1, expire.1);
                assert_eq!(create.3, scene.pin.frame_binding_digest());
                assert_eq!(create.3, expire.3);
                eprintln!("FSBOOT_SPITE_COLD_BUNDLE_CREATE_AND_EXPIRY_PROVED");
                Ok(())
            })
            .await
        })
    })
}

async fn assert_create_rejected(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    permit: &crate::durability::spell_owner_commit::SpellLanePermit,
    create_due: u64,
    reason: &str,
) -> TestResult {
    let result = owner.drive_spite_global_due(permit, create_due).await;
    assert!(
        matches!(
            result,
            Err(KillDrainError::Unavailable(DurabilityError::CommitRejected))
        ),
        "{reason}: expected deferred SQL rejection, got {result:?}"
    );
    let receipts: i64 =
        sqlx::query_scalar("SELECT count(*) FROM game_spell_item_receipts WHERE cause_kind=4")
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(
        receipts, 0,
        "{reason}: deferred rejection rolls back create"
    );
    assert!(
        owner
            .drive_spite_global_due(permit, create_due)
            .await
            .map_err(debug)?,
        "{reason}: another owner turn at the same deadline must not retry the rejected fire"
    );
    Ok(())
}
