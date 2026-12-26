//! Drive the routed water step and the real periodic owner against a durable session.
use super::autowalk_fixtures::at;
use super::creature_push_fixtures::bundle;
use super::e2e_mkt_rows::record_activation;
use super::fixture::{Harness, debug, id, run};
use super::house_transfer_fixtures::{RecoverySource, resume_same_session};
use super::quest_world_callbacks_fixtures::callback;
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::content::native_gameplay::test_support::activated_with_loot_tables;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::ChannelContentPin;
use crate::gameplay_transport::connection::{
    ControlLossResult, FirstEntryOutcome, FreshAdmissionAuthority, regression_routed_step,
};
use crate::gameplay_transport::item_fence_of;
use crate::gameplay_transport::paced_movement::underwater_drown::is_environment_drown;
use crate::map::boot::{BootPins, boot};
use crate::map::overlay::TilePos;
use oteryn_protocol_oteryn::world_spatial::{StepDirection, StepDisposition};
use oteryn_simulation_determinism::SemanticTimeMicros;
use std::sync::atomic::Ordering::Relaxed;

#[derive(Clone, Copy)]
enum Case {
    Cadence,
    RefusedCallback,
    Reconnect,
    DivingHelmet(u16),
}

#[test]
fn m10_drowning_repeated_deadline_costs_one_hit_and_dry_exit_cancels_the_next() -> TestResult {
    on_thread(
        Case::Cadence,
        "m10_drowning_repeated_deadline_costs_one_hit_and_dry_exit_cancels_the_next",
    )
}

#[test]
fn m10_drowning_refused_water_callback_leaves_dry_actor_unharmed() -> TestResult {
    on_thread(
        Case::RefusedCallback,
        "m10_drowning_refused_water_callback_leaves_dry_actor_unharmed",
    )
}

#[test]
fn m10_drowning_reconnect_does_not_replay_a_hit_and_dry_successor_stops_drowning() -> TestResult {
    on_thread(
        Case::Reconnect,
        "m10_drowning_reconnect_does_not_replay_a_hit_and_dry_successor_stops_drowning",
    )
}

#[test]
fn m10_drowning_helmet_of_the_deep_keeps_a_submerged_actor_unharmed() -> TestResult {
    on_thread(
        Case::DivingHelmet(5460),
        "m10_drowning_helmet_of_the_deep_keeps_a_submerged_actor_unharmed",
    )
}

#[test]
fn m10_drowning_depth_galea_keeps_a_submerged_actor_unharmed() -> TestResult {
    on_thread(
        Case::DivingHelmet(13995),
        "m10_drowning_depth_galea_keeps_a_submerged_actor_unharmed",
    )
}

fn on_thread(case: Case, name: &str) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            run(async |admin| scenario(admin, case).await).map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "M10 drowning PostgreSQL thread panicked")??;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

async fn scenario(admin: String, case: Case) -> TestResult {
    reset();
    let tag = match case {
        Case::Cadence => "m10_cadence",
        Case::RefusedCallback => "m10_refusal",
        Case::Reconnect => "m10_reconnect",
        Case::DivingHelmet(5460) => "m10_helmet_of_the_deep",
        Case::DivingHelmet(_) => "m10_depth_galea",
    };
    let harness = Harness::create_with_admission_seed(admin, tag, true, false).await?;
    let recovery = if matches!(case, Case::Reconnect) {
        Some(RecoverySource::start(&harness).await?)
    } else {
        None
    };
    prepare_current_session(&harness).await?;
    sqlx::query(
        "INSERT INTO game_character_equipment_state(character_id, revision) \
         VALUES (encode($1,'hex')::uuid, 1) ON CONFLICT DO NOTHING",
    )
    .bind(id(41).as_slice())
    .execute(&harness.pool)
    .await?;
    let seal = harness.recovery.seal_current().map_err(debug)?;
    let authority = harness
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let admission = Dependencies::new()?.admitted;
    let world = admission.world_id;
    let (controller, pin) = activated_with_loot_tables(world, None);
    let active = controller.active().ok_or("active content")?;
    // The creature movement fixture has a 5405 underwater ground at (3, 5).
    let (bytes, pins) = bundle(None)?;
    let base = crate::map::load(&bytes, &pins).map_err(debug)?;
    let start = at(3, 4);
    let map = boot(
        &bytes,
        &BootPins {
            map_revision: crate::map::overlay::map_revision(&base),
            bundle: pins,
            start: TilePos {
                x: 3,
                y: 4,
                floor: -7,
            },
        },
        world,
        admission.channel_id,
        |key| {
            let reference = std::num::NonZeroU32::new(match key {
                "oteryn:item.tibia.i3944" => 4,
                "oteryn:item.tibia.i3945" => 5,
                "oteryn:item.tibia.i12368" => 6,
                "oteryn:item.tibia.i12369" => 7,
                _ => return None,
            })?;
            Some(crate::map::facts::ItemDefinition {
                reference,
                solid: Some(false),
                blocks_projectile: false,
                pickupable: false,
                door: false,
            })
        },
    )
    .map_err(debug)?;
    let channel_pin = ChannelContentPin::from_activation(
        world,
        pin.activation_sequence(),
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        map.frame_binding_digest(world),
        map.map_revision_digest(),
        (start.x, start.y, start.floor),
    );
    record_activation(&harness, &channel_pin).await?;
    sqlx::query(
        "INSERT INTO game_control_field_policy_grants VALUES \
         (session_user, encode($1,'hex')::uuid, 'policy-1')",
    )
    .bind(id(42).as_slice())
    .execute(&harness.pool)
    .await?;
    sqlx::query(
        "INSERT INTO game_spell_field_world_policies \
         (world_id, world_policy_revision, world_type, protection_level, in_fight_ms, \
          source_pin, control_role, decision_identity) \
         VALUES (encode($1,'hex')::uuid, 'policy-1', 1, 8, 60000, \
         '99902524e052f37574194466c2949c576e4ab269', session_user, 'm10-drowning')",
    )
    .bind(id(42).as_slice())
    .execute(&harness.pool)
    .await?;
    let mut deps = Dependencies::with_content(
        channel_pin,
        pin.qualified_room().clone(),
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;
    let cells = map
        .movement_cells(deps.room.movement_cells())
        .map_err(debug)?;
    deps.combat_room = Some(
        deps.room
            .bundle_view(
                cells.clone(),
                map.frame_binding_digest(world),
                map.map_revision_digest(),
                crate::content::NativeEntryStart {
                    x: start.x,
                    y: start.y,
                    floor: start.floor,
                },
            )
            .ok_or("qualified drowning room")?,
    );
    let mut owner = deps.owner(&harness, &authority);
    owner.active_generation = Some(active);
    if let Some(recovery) = &recovery {
        owner.evidence = &recovery.evidence;
    }
    owner.movement_cells = (&cells).into();
    super::first_step_statics::load_first_step_statics(&owner)?;
    deps.initialize(&owner).await;

    let actor = deps.actor;
    let session = deps.admitted.game_session_id;
    let (current, _) = FreshAdmissionStore::from_root(harness.root.clone())
        .current_session_at(session)
        .await?;
    {
        let mut runtime = owner.owners.runtime.lock().await;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(actor, session, current.current_character_lease())
            .map_err(debug)?;
    }
    let health = async || -> TestResult<u32> {
        let runtime = owner.owners.runtime.lock().await;
        let states = owner.owners.states.spell_states.lock().await;
        Ok(states
            .get(&runtime, actor, session)
            .ok_or("player state")?
            .vitals()
            .health)
    };
    if let Case::DivingHelmet(source_id) = case {
        use oteryn_gameplay_content::content::item_abilities::AbilitySuppression;

        // Crystal 201189f8 data/scripts/movements/drowning.lua:19-25 and TibiaWiki
        // Helmet of the Deep (1148766) and Depth Galea (1148776).
        let native = active.native_gameplay().ok_or("diving content")?;
        let policy = native
            .item_policy_for_source_id(u32::from(source_id))
            .ok_or("native diving helmet policy")?;
        let definition = &policy.record().production_definition;
        let mut tx = harness.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "INSERT INTO game_item_instances(item_instance_id, world_id, definition_family, \
             definition_production_key, definition_revision_ref, quantity, lifecycle, minted_transaction_id) \
             VALUES(encode($1,'hex')::uuid, encode($2,'hex')::uuid, 'Item', $3, $4, 1, 1, encode($5,'hex')::uuid)",
        )
        .bind(id(180).as_slice()).bind(id(42).as_slice())
        .bind(&definition.production_key).bind(&definition.revision_ref)
        .bind(id(181).as_slice()).execute(&mut *tx).await?;
        sqlx::query(
            "INSERT INTO game_character_equipment_slots(character_id, slot, item_instance_id, world_id, placed_transaction_id) \
             VALUES(encode($1,'hex')::uuid, 1, encode($2,'hex')::uuid, encode($3,'hex')::uuid, encode($4,'hex')::uuid)",
        )
        .bind(id(41).as_slice()).bind(id(180).as_slice()).bind(id(42).as_slice())
        .bind(id(182).as_slice()).execute(&mut *tx).await?;
        tx.commit().await?;

        let effects = owner
            .read_admission_effects(session)
            .await
            .map_err(|()| "diving equipment read")?
            .ok_or("diving equipment effects")?;
        assert!(effects.0.suppressions.contains(&AbilitySuppression::Drown));
        let runtime = owner.owners.runtime.lock().await;
        owner
            .install_admission_suppressions(&runtime, actor, session, Some(effects))
            .await
            .ok_or("publish diving equipment effects")?;
    }
    let initial = health().await?;
    if matches!(case, Case::RefusedCallback) {
        use oteryn_gameplay_quests::quest::{
            loader::load_embedded_quest_state,
            world_callbacks::{Position, Selector},
        };

        let quests = load_embedded_quest_state("content-1").map_err(debug)?;
        owner.owners.quest_catalogue = Some(std::sync::Arc::new(quests.catalogue().clone()));

        // Crystal 201189f8 data-global/scripts/quests/liquid_black/movements_shortcut.lua:1-23.
        let mut shortcut = callback("liquid-black-shortcut")?;
        shortcut.selector = Selector {
            position: Some(Position {
                x: 3,
                y: 5,
                floor: -7,
            }),
            action: None,
            ..shortcut.selector
        };
        shortcut.teleport = Some(Position {
            x: 4,
            y: 5,
            floor: -7,
        });
        owner
            .states
            .quest_callbacks
            .fixture
            .set(vec![shortcut])
            .map_err(|_| "fixture callback already registered")?;
        let receipt_count = async || -> TestResult<i64> {
            Ok(
                sqlx::query_scalar("SELECT count(*) FROM game_character_quest_receipts")
                    .fetch_one(&harness.pool)
                    .await?,
            )
        };
        let fence = owner
            .current_quest_fence_durable(session)
            .await
            .map_err(debug)?
            .ok_or("quest character fence")?;
        let read_progress = || {
            owner
                .root
                .read_character_quest_state(owner.character, fence.character_id)
        };
        let progress = read_progress().await.map_err(debug)?;
        let before = receipt_count().await?;
        owner.states.test_owner_time.store(10_000_001, Relaxed);
        let step =
            regression_routed_step(&owner, deps.admitted, actor, StepDirection::South).await?;
        // A translated STEP reports Moved even when the callback sends the player back.
        assert_eq!(step.disposition, StepDisposition::Moved);
        assert_eq!(
            owner
                .runtime
                .lock()
                .await
                .read_actor_position(actor)
                .map_err(debug)?
                .position(),
            start
        );
        assert_eq!(receipt_count().await?, before);
        assert_eq!(read_progress().await.map_err(debug)?, progress);
        owner
            .tick_spell_periodic_at(actor, session, SemanticTimeMicros::from_micros(14_000_000))
            .await;
        assert_eq!(health().await?, initial);
        drop(owner);
        drop(authority);
        drop(seal);
        return harness.cleanup().await;
    }

    // Crystal 201189f8 data/scripts/movements/drowning.lua:13 adds the condition
    // on StepIn and removes it on StepOut. TibiaWiki Drowning (revision 854368)
    // and Helmet of the Deep (revision 1148766) give five 20 HP hits, 4 s apart.
    let started = 10_000_000;
    owner.states.test_owner_time.store(started + 1, Relaxed);
    let entered =
        regression_routed_step(&owner, deps.admitted, actor, StepDirection::South).await?;
    assert_eq!(entered.disposition, StepDisposition::Moved);
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?
            .position(),
        at(3, 5)
    );
    assert_eq!(health().await?, initial, "drowning has no immediate hit");
    if matches!(case, Case::DivingHelmet(_)) {
        {
            let runtime = owner.runtime.lock().await;
            let states = owner.states.spell_states.lock().await;
            let state = states
                .get(&runtime, actor, session)
                .ok_or("protected swimmer state")?;
            assert!(
                !state
                    .owned_conditions()
                    .instances()
                    .iter()
                    .any(|condition| is_environment_drown(condition.provenance()))
            );
        }
        owner
            .tick_spell_periodic_at(
                actor,
                session,
                SemanticTimeMicros::from_micros(started + 4_000_000),
            )
            .await;
        assert_eq!(health().await?, initial);
        drop(owner);
        drop(authority);
        drop(seal);
        return harness.cleanup().await;
    }

    {
        let runtime = owner.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        let state = states
            .get(&runtime, actor, session)
            .ok_or("wet player state")?;
        let condition = state
            .owned_conditions()
            .instances()
            .iter()
            .find(|instance| is_environment_drown(instance.provenance()))
            .ok_or("routed entry installed no drowning condition")?;
        assert_eq!(condition.started_at(), started);
    }
    let tick =
        |at| owner.tick_spell_periodic_at(actor, session, SemanticTimeMicros::from_micros(at));
    tick(started + 3_999_000).await;
    assert_eq!(health().await?, initial, "first hit is due at four seconds");
    let due = started + 4_000_000;
    let (revision, first) = tick(due).await.ok_or("due drowning hit was unpublished")?;
    assert_eq!(first.health, initial - 20);
    assert_eq!(
        tick(due).await,
        None,
        "same tick deadline must not publish again"
    );
    assert_eq!(health().await?, initial - 20);
    {
        let runtime = owner.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        assert_eq!(
            states
                .get(&runtime, actor, session)
                .ok_or("post-tick player state")?
                .revision(),
            revision
        );
    }
    owner.states.test_owner_time.store(due + 1_000_001, Relaxed);
    let successor = if matches!(case, Case::Reconnect) {
        // No connection receives the first periodic result. The authority
        // records control loss and the replacement transport resumes the actor.
        let mut lost = deps.admitted;
        lost.first_entry = FirstEntryOutcome::Positioned;
        lost.item_fence = item_fence_of(current);
        assert_eq!(
            owner
                .lose_control(lost, std::time::Duration::ZERO, None)
                .await,
            ControlLossResult::Recorded,
        );
        let token = RecoverySource::token(92)?;
        let resumed = resume_same_session(&owner, session, &token, 92, &[]).await?;
        assert_eq!(resumed.runtime_actor, Some(actor));
        assert_eq!(resumed.game_session_id, session);
        assert_eq!(
            resumed.continuity.connection_generation,
            lost.continuity.connection_generation + 1
        );
        let (durable, _) = FreshAdmissionStore::from_root(harness.root.clone())
            .current_session_at(session)
            .await?;
        assert_eq!(
            durable.current_connection_generation().get(),
            resumed.continuity.connection_generation
        );
        assert_eq!(tick(due).await, None);
        assert_eq!(health().await?, initial - 20);
        resumed
    } else {
        deps.admitted
    };
    let exited = regression_routed_step(&owner, successor, actor, StepDirection::North).await?;
    assert_eq!(exited.disposition, StepDisposition::Moved);
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?
            .position(),
        start
    );
    tick(due + 4_000_000).await;
    assert_eq!(
        health().await?,
        initial - 20,
        "dry player must not take the second hit"
    );

    if matches!(case, Case::Reconnect) {
        drop(owner);
        drop(authority);
        drop(seal);
        return harness.cleanup().await;
    }
    let reentered_at = due + 5_000_000;
    owner
        .states
        .test_owner_time
        .store(reentered_at + 1, Relaxed);
    let reentered =
        regression_routed_step(&owner, deps.admitted, actor, StepDirection::South).await?;
    assert_eq!(reentered.disposition, StepDisposition::Moved);
    for ordinal in 1..=5 {
        let deadline = reentered_at + ordinal * 4_000_000;
        let before_hit = health().await?;
        tick(deadline - 1_000).await;
        assert_eq!(health().await?, before_hit, "hit {ordinal} fired early");
        let (_, hit) = tick(deadline).await.ok_or("drowning hit absent")?;
        assert_eq!(hit.health, before_hit - 20, "hit {ordinal}");
    }
    tick(reentered_at + 24_000_000).await;
    assert_eq!(health().await?, initial - 120, "there is no sixth hit");

    drop(owner);
    drop(authority);
    drop(seal);
    harness.cleanup().await
}
