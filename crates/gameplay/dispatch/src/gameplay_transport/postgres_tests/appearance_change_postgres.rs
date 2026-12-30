//! Native dispatch, active artifact, Character sex and the fenced PostgreSQL writer.
#![allow(clippy::expect_used)]
use super::appearance_change_postgres_fixtures::observer_visibility_tests;

#[path = "appearance_change_postgres/command_replay_tests.rs"]
mod command_replay_tests;
#[path = "appearance_change_postgres/native_admission_tests.rs"]
mod native_admission_tests;

#[path = "appearance_change_postgres/receipt_substitution_tests.rs"]
mod receipt_substitution_tests;
#[path = "appearance_change_postgres/temporary_appearance_tests.rs"]
mod temporary_appearance_tests;
#[path = "appearance_change_postgres/temporary_item_tests.rs"]
mod temporary_item_tests;
use super::*;
use crate::content::native_gameplay::test_support::cosmetics_fixture::{
    activated_with_optional_cosmetics, cosmetics_test_packet,
};
use crate::gameplay_transport::connection::{FreshAdmissionAuthority, UseCommand};
use oteryn_protocol_oteryn::appearance;

#[test]
fn appearance_change_real_dispatch_commits_reloads_and_rejects_stale_root_on_postgres() -> TestResult
{
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("appearance-real-dispatch", || {
        appearance_change_case(false, false)
    })
}

#[test]
fn appearance_change_lost_commit_reply_and_unreadable_receipt_replay_on_postgres() -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("appearance-recovery", || {
        appearance_change_case(true, false)
    })
}

#[test]
fn appearance_change_after_lost_ack_and_failed_projection_commits_on_postgres() -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("appearance-projection", || {
        appearance_change_case(true, true)
    })
}

fn appearance_change_case(lose_ack: bool, projection_outage: bool) -> TestResult {
    run(async move |admin| {
        let mut harness = Harness::create_appearance(admin, "appearance_dispatch").await?;
        prepare_current_session(&harness).await?;
        harness.seed_appearance_observer().await?;
        observer_visibility_tests::admit(&harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let mut packet = cosmetics_test_packet();
        packet["authoring"]["document"]["content_revision"] = "content-1".into();
        let (controller, pin) =
            activated_with_optional_cosmetics(world, None, Some(&serde_json::to_vec(&packet)?));
        let room = pin.qualified_room().clone();
        let (channel_pin, _, _, _) = pin.into_channel_parts();
        let dependencies = Dependencies::with_content(
            channel_pin,
            room,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        let mut owner = dependencies.owner(&harness, &authority);
        owner.active_generation = controller.active();
        {
            let mut runtime = dependencies.runtime.lock().await;
            runtime
                .initialize_first_entry_position(dependencies.actor)
                .map_err(debug)?;
            runtime
                .bind_attacker_lease(
                    dependencies.actor,
                    dependencies.admitted.game_session_id,
                    crate::foundation::CharacterLease::new(
                        crate::foundation::CharacterId::decode(&id(41)).map_err(debug)?,
                        2,
                    )
                    .map_err(debug)?,
                )
                .map_err(debug)?;
        }
        dependencies.initialize(&owner).await;
        let observer = observer_visibility_tests::initialize(&dependencies, &owner).await?;
        let channel = owner
            .observe_visible_entities(dependencies.actor)
            .await
            .ok_or("visibility")?;
        let entity = appearance::EntityRef {
            identity: dependencies.actor.placement_identity(),
            generation: dependencies.actor.actor_local_generation(),
        };
        let initial = owner
            .appearance_observation(
                dependencies.actor,
                dependencies.admitted.game_session_id,
                vec![entity],
            )
            .await
            .ok_or("initial appearance")?;
        assert_eq!(initial.catalogue.root_revision, 1);
        assert!(initial.catalogue.selected.is_none());
        assert!(!initial.catalogue.palette.is_empty());
        assert_eq!(
            initial.catalogue.context.content_generation,
            channel.content_generation
        );
        let option = initial.catalogue.outfits.first().ok_or("starter")?;
        // The Change names what the join sent, so the acceptance below proves domain 105.
        let sent = Box::pin(joined_content_revision(&owner, dependencies.admitted)).await?;
        assert_eq!(sent.context, initial.catalogue.context);
        assert_eq!(sent.content_revision, "content-1");
        let change = appearance::Change {
            context: sent.context,
            expected_root_revision: 1,
            prior: None,
            selection: appearance::Selection {
                outfit_key: option.key.clone(),
                colours: [1, 2, 3, 4],
                addons: 0,
                mount_key: None,
            },
            content_revision: sent.content_revision,
        };
        let current = crate::gameplay_transport::character_gameplay_fence::current(
            &owner,
            dependencies.admitted.game_session_id,
            false,
        )
        .await
        .ok_or("current fence")?;
        let original = current.item_fence();
        let command = UseCommand {
            game_session_id: dependencies.admitted.game_session_id,
            command_id: 1,
            item_fence: Some(original),
        };
        if lose_ack {
            let result = lost_appearance_ack(
                &harness,
                &owner,
                dependencies.admitted,
                command,
                &change,
                projection_outage,
            )
            .await;
            drop(owner);
            drop(authority);
            drop(seal);
            harness.cleanup().await?;
            return result;
        }
        native_admission_tests::qualify(&owner, dependencies.actor, command, &change).await?;
        assert_eq!(revision(&harness).await?, 1);
        let receipts: i64 =
            sqlx::query_scalar("SELECT count(*) FROM game_character_appearance_receipts")
                .fetch_one(&harness.pool)
                .await?;
        assert_eq!(receipts, 0);
        let mut wrong_connection = original;
        wrong_connection.connection_generation =
            crate::foundation::ConnectionGeneration::new(99).map_err(debug)?;
        let mut wrong_lease = original;
        wrong_lease.character_lease_generation += 1;
        for item_fence in [None, Some(wrong_connection), Some(wrong_lease)] {
            let rejected = crate::gameplay_transport::connection::appearance_change::dispatch(
                &owner,
                dependencies.actor,
                UseCommand {
                    item_fence,
                    ..command
                },
                &change.encode().map_err(debug)?,
            )
            .await;
            assert_eq!(rejected, Some(appearance::ChangeResult::Rejected));
            assert_eq!(revision(&harness).await?, 1);
        }
        temporary_appearance_tests::install(&owner, dependencies.actor, command.game_session_id)
            .await?;
        let result = crate::gameplay_transport::connection::appearance_change::dispatch(
            &owner,
            dependencies.actor,
            command,
            &change.encode().map_err(debug)?,
        )
        .await;
        assert_eq!(result, Some(appearance::ChangeResult::Committed(2)));
        temporary_appearance_tests::qualify(
            &mut owner,
            dependencies.actor,
            command.game_session_id,
            entity,
        )
        .await?;
        let updated = owner
            .appearance_observation(dependencies.actor, command.game_session_id, vec![entity])
            .await
            .ok_or("committed appearance")?;
        let emitted = &updated.catalogue;
        assert_eq!(emitted.root_revision, 2);
        let selected = emitted
            .selected
            .as_ref()
            .ok_or("committed catalogue selection")?;
        assert_eq!(selected.revision, 2);
        assert_eq!(selected.provenance, change.content_revision);
        assert_eq!(selected.selection, change.selection);
        assert_eq!(updated.bindings[0].selection_revision, Some(2));
        assert!(matches!(
            updated.bindings[0].look,
            appearance::Look::Outfit {
                colours: [1, 2, 3, 4],
                ..
            }
        ));
        assert_eq!(revision(&harness).await?, 2);
        observer_visibility_tests::qualify(&owner, observer, entity).await?;
        let successor =
            temporary_item_tests::qualify(&mut owner, dependencies.actor, command, entity, &change)
                .await?;
        receipt_substitution_tests::qualify(&harness, &owner, dependencies.actor, command, &change)
            .await?;
        receipt_substitution_tests::qualify(
            &harness,
            &owner,
            dependencies.actor,
            UseCommand {
                command_id: 3,
                ..command
            },
            &successor,
        )
        .await?;
        let stale = crate::gameplay_transport::connection::appearance_change::dispatch(
            &owner,
            dependencies.actor,
            UseCommand {
                command_id: 2,
                ..command
            },
            &change.encode().map_err(debug)?,
        )
        .await;
        assert_eq!(stale, Some(appearance::ChangeResult::Rejected));
        assert_eq!(revision(&harness).await?, 3);
        let reloaded = dependencies.owner(&harness, &authority);
        let _ = reloaded
            .root
            .read_current_character_appearance(
                reloaded.character,
                reloaded.holder,
                crate::gameplay_transport::character_gameplay_fence::current(
                    &owner,
                    command.game_session_id,
                    false,
                )
                .await
                .ok_or("current fence")?,
            )
            .await
            .map_err(debug)?;
        drop(reloaded);
        owner.runtime.lock().await.retire_owner_cycle();
        assert!(
            owner
                .appearance_observation(dependencies.actor, command.game_session_id, vec![entity])
                .await
                .is_none()
        );
        drop(owner);
        drop(authority);
        drop(seal);
        harness.restart_appearance_root().await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let owner = dependencies.owner(&harness, &authority);
        command_replay_tests::qualify(&owner, dependencies.actor, command, &change).await?;
        assert_eq!(revision(&harness).await?, 3);
        drop(owner);
        drop(authority);
        drop(seal);
        harness.cleanup().await?;
        Ok(())
    })
}

/// The content revision in the join snapshot of a client that selects 25 and 804.
async fn joined_content_revision(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
) -> Result<appearance::content_revision::ContentRevision, Box<dyn std::error::Error>> {
    use crate::gameplay_transport::capabilities::SelectedCapabilities;
    use crate::gameplay_transport::connection::appearance_change::RegressionAppearanceWire;
    use oteryn_protocol_oteryn::world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES;

    let offered = crate::gameplay_transport::appearance_change::offer::offered(
        owner.offered_capabilities(),
        owner.appearance_available(),
    );
    let mut ids = vec![
        CAPABILITY_WORLD_SPATIAL_ENTITIES,
        appearance::CAPABILITY_APPEARANCE_V1,
    ];
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(&offered, &ids).ok_or("appearance capabilities")?;
    let (wire, _, _) = RegressionAppearanceWire::initial(owner, admitted)
        .await
        .ok_or("join without 804")?;
    assert!(wire.content_revision().is_none());
    ids.push(appearance::content_revision::CAPABILITY_APPEARANCE_CONTENT_REVISION_V1);
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(&offered, &ids).ok_or("content revision capability")?;
    let (wire, _, _) = RegressionAppearanceWire::initial(owner, admitted)
        .await
        .ok_or("join with 804")?;
    Ok(wire.content_revision().ok_or("joined content revision")?)
}

async fn lost_appearance_ack(
    harness: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    command: UseCommand,
    change: &appearance::Change,
    projection_outage: bool,
) -> TestResult {
    use crate::foundation::{CommandId, CommandRef};
    use crate::gameplay_transport::{
        capabilities::SelectedCapabilities,
        connection::{ControlLossResult, FirstEntryOutcome},
    };
    use std::{
        future::{Future, poll_fn},
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        },
        task::Poll,
    };

    let started = std::time::Instant::now();
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence = command.item_fence;
    let offered = crate::gameplay_transport::appearance_change::offer::offered(
        owner.offered_capabilities(),
        owner.appearance_available(),
    );
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        &offered,
        &[
            oteryn_protocol_oteryn::world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
            appearance::CAPABILITY_APPEARANCE_V1,
        ],
    )
    .ok_or("Appearance capability")?;
    assert!(
        admitted
            .continuity
            .selected_capabilities
            .command_selected(appearance::COMMAND_TYPE_APPEARANCE_CHANGE)
    );
    let commands = [(
        appearance::COMMAND_TYPE_APPEARANCE_CHANGE,
        change.encode().map_err(debug)?,
    )];
    let reference = CommandRef::new(
        admitted.game_session_id,
        CommandId::new(command.command_id).map_err(debug)?,
    );
    let actor = admitted.runtime_actor.ok_or("appearance actor")?;
    if projection_outage {
        owner
            .runtime
            .lock()
            .await
            .set_riding(actor, admitted.game_session_id, 1, 1)
            .map_err(debug)?;
    }
    let serving = async {
        let mut operation = std::pin::pin!(super::store_fixtures::serve(
            owner,
            &mut admitted,
            &commands
        ));
        let before_commit = poll_fn(|cx| match operation.as_mut().poll(cx) {
            Poll::Ready(result) => Poll::Ready(Some(result)),
            Poll::Pending
                if owner
                    .states
                    .appearance_commands
                    .prepared_for_test(reference.game_session_id()) =>
            {
                Poll::Ready(None)
            }
            Poll::Pending => Poll::Pending,
        })
        .await;
        if let Some(result) = before_commit {
            return Err(
                format!("Appearance completed before preparing its write: {result:?}").into(),
            );
        }
        let (replies, stalled) = crate::durability::with_stalled_commit_response(operation).await;
        assert!(
            stalled,
            "the actual Appearance COMMIT must lose its acknowledgement"
        );
        assert!(replies?.is_empty());
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    tokio::time::timeout(std::time::Duration::from_secs(20), serving).await??;
    assert_eq!(revision(harness).await?, 2);
    let ingress = &owner.states.command_ingress;
    assert!(ingress.pending_reconciliation(reference));
    owner.root.await_ready().await?;
    if projection_outage {
        // Exercise the same receipt and projection steps as resume on the bound actor.
        let (recovered, bytes) =
            super::item_mutation_receipt::recover(owner, admitted, reference).await?;
        assert_eq!(
            appearance::ChangeResult::decode(&bytes).map_err(debug)?,
            appearance::ChangeResult::Committed(2)
        );
        sqlx::query(
            "ALTER TABLE game_character_appearance RENAME TO unavailable_character_appearance",
        )
        .execute(&harness.pool)
        .await?;
        owner.refresh_recovered_appearance(recovered, actor).await;
        assert_eq!(
            owner
                .runtime
                .lock()
                .await
                .actor_motion(actor)
                .map(|motion| motion.2),
            Some(1)
        );
        sqlx::query(
            "ALTER TABLE unavailable_character_appearance RENAME TO game_character_appearance",
        )
        .execute(&harness.pool)
        .await?;
        let mut next = change.clone();
        next.expected_root_revision = 2;
        next.prior = owner
            .appearance_observation(actor, admitted.game_session_id, Vec::new())
            .await
            .ok_or("successor appearance catalogue")?
            .catalogue
            .selected;
        assert!(next.prior.is_some());
        next.selection.colours = [4, 3, 2, 1];
        let actual = owner
            .change_appearance(
                actor,
                UseCommand {
                    command_id: 2,
                    ..command
                },
                next,
            )
            .await;
        assert_eq!(actual, Some(appearance::ChangeResult::Committed(3)));
        assert_eq!(revision(harness).await?, 3);
        assert_eq!(
            owner
                .runtime
                .lock()
                .await
                .actor_motion(actor)
                .map(|motion| motion.2),
            Some(0)
        );
        eprintln!("PG_MARKER appearance successor committed after projection outage");
        return Ok(());
    }
    assert_eq!(
        owner
            .lose_control_for_cause(admitted, std::time::Duration::ZERO, None)
            .await,
        ControlLossResult::Recorded,
    );
    let armed = Arc::new(AtomicBool::new(true));
    assert_eq!(
        crate::durability::with_commit_transport_loss(
            Arc::clone(&armed),
            owner.recover_pending_use_receipt(&admitted)
        )
        .await,
        None,
    );
    assert!(
        !armed.load(Ordering::Acquire),
        "exercise the actual Appearance receipt read"
    );
    assert!(ingress.pending_reconciliation(reference));
    owner.root.await_ready().await?;
    let (_, bytes) = super::item_mutation_receipt::recover(owner, admitted, reference).await?;
    assert_eq!(
        appearance::ChangeResult::decode(&bytes).map_err(debug)?,
        appearance::ChangeResult::Committed(2),
    );
    assert_eq!(revision(harness).await?, 2);
    eprintln!(
        "PG_MARKER appearance original receipt recovered elapsed={:?}",
        started.elapsed()
    );
    Ok(())
}
