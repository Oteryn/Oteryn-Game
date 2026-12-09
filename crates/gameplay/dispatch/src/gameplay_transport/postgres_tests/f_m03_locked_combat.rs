use super::fixture::{Harness, debug, id};
use super::kill_reward_e2e_fixtures::scenario_thread::run_async;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::{NativeEntryStart, native_gameplay::test_support::activated_with_loot_tables};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::CharacterLease;
use crate::gameplay_transport::connection::{FreshAdmissionAuthority, UseCommand};
use crate::map::boot::tests::{floor_items, floor_pins, teleport_bundle};
use oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin;
use oteryn_protocol_oteryn::attack::AttackIntentDisposition;
use oteryn_protocol_oteryn::world_object::{UseDisposition, UseIntent, UseTarget};
use oteryn_protocol_oteryn::world_spatial::{StepDirection, StepDisposition};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use std::sync::atomic::Ordering::Relaxed;

#[test]
fn protection_zone_exit_holds_due_melee_swing_and_refuses_rune_without_spending() -> TestResult {
    super::item_look_fixtures::large_stack(scenario)
}

fn scenario() -> TestResult {
    run(async move |admin| {
        let h = Harness::create_with_admission_seed(admin, "m03_combat", false, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let initial = Dependencies::new()?;
        let world = initial.admitted.world_id;
        let channel = initial.admitted.channel_id;
        let (controller, activation) = activated_with_loot_tables(world, None);
        let active = controller.active().ok_or("active generation")?;
        let native = active.native_gameplay().ok_or("native gameplay")?;
        let room = activation.qualified_room();
        let (bytes, load) = crate::map::boot::tests::teleport_bundle();
        let bundle = crate::map::boot::boot(&bytes, &floor_pins(load), world, channel, floor_items)
            .map_err(debug)?;
        let cells = bundle
            .movement_cells(room.movement_cells())
            .map_err(debug)?;
        let start = NativeEntryStart {
            x: 5,
            y: 1,
            floor: 8,
        };
        let combat_room = room
            .bundle_view(
                cells.clone(),
                bundle.frame_binding_digest(world),
                bundle.map_revision_digest(),
                start,
            )
            .ok_or("bundle combat view")?;
        let pin = ChannelContentPin::from_activation(
            world,
            1,
            active.identity().server_artifact_digest(),
            active.identity().client_artifact_digest(),
            bundle.frame_binding_digest(world),
            bundle.map_revision_digest(),
            (start.x, start.y, start.floor),
        );
        let mut deps = Dependencies::with_content_and_capacity(
            pin,
            room.clone(),
            native.spell_book().clone(),
            4,
        )?;
        deps.combat_room = Some(combat_room);
        let mut owner = deps.owner(&h, &authority);
        owner.movement_cells = (&cells).into();
        owner.states.test_owner_time.store(1, Relaxed);
        owner.active_generation = Some(active);
        let (actor, session) = (deps.actor, deps.admitted.game_session_id);
        let (rat, target) = {
            let mut runtime = deps.runtime.lock().await;
            runtime
                .initialize_first_entry_position(actor)
                .map_err(debug)?;
            runtime
                .install_companion_policies(native.policies().clone())
                .map_err(debug)?;
            let rat_key = "oteryn:creature.rat";
            let health = u64::try_from(
                runtime
                    .companion_policy(rat_key)
                    .map_err(debug)?
                    .maximum_health,
            )?;
            runtime
                .realize_activation_spawns(vec![(
                    vec![(4, 0, start.floor)],
                    60_000,
                    0,
                    rat_key.into(),
                    health,
                )])
                .map_err(debug)?;
            let visible = runtime.visible_entities();
            let rat = visible.creatures.first().ok_or("rat")?;
            owner
                .states
                .spell_states
                .lock()
                .await
                .initialize(
                    &runtime,
                    actor,
                    session,
                    crate::gameplay_transport::actor_spell::tests::FACTS,
                    (0, 0),
                    owner.owner_now(),
                )
                .ok_or("spell state")?;
            (
                rat.actor,
                EntityRef {
                    identity: rat.actor.placement_identity(),
                    generation: rat.generation,
                },
            )
        };
        super::item_look_fixtures::seed_main_backpack(&h, &[("oteryn:item.tibia.i3155", 3)])
            .await?;
        let rune = native
            .item_index()
            .and_then(|index| {
                index.definition_ref("Item", "oteryn:item.tibia.i3155", "definition-r1")
            })
            .ok_or("Sudden Death rune definition")?;
        let store = FreshAdmissionStore::from_root(h.root.clone());
        let fence = crate::gameplay_transport::item_fence_of(store.current_session(session).await?)
            .ok_or("current item fence")?;
        owner
            .runtime
            .lock()
            .await
            .bind_attacker_lease(
                actor,
                session,
                CharacterLease::new(fence.character_id, fence.character_lease_generation)
                    .map_err(debug)?,
            )
            .map_err(debug)?;

        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision,combat_mode) VALUES (encode($1,'hex')::uuid,1,1)")
            .bind(id(41).as_slice()).execute(&h.pool).await?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(world.as_bytes().as_slice()).bind(channel.as_bytes().as_slice()).execute(&h.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(world.as_bytes().as_slice()).bind(channel.as_bytes().as_slice())
            .bind(active.identity().server_artifact_digest().as_slice())
            .bind(active.identity().client_artifact_digest().as_slice())
            .bind(bundle.frame_binding_digest(world).as_slice()).execute(&h.pool).await?;
        let commit = 300_000;
        // Crystal 201189f8 config.lua.dist:49, src/creatures/players/player.cpp:2885-2890,3977-3979.
        let deadline = commit + 2_000_000;
        owner
            .states
            .test_step_commit_time
            .store(commit + 1, Relaxed);
        assert_eq!(
            owner
                .paced_step(actor, session, StepDirection::North)
                .await
                .0
                .disposition,
            StepDisposition::Moved
        );
        owner.states.test_owner_time.store(deadline, Relaxed);
        assert_eq!(
            owner.attack_target(actor, session, 2, Some(target)).await,
            AttackIntentDisposition::Ok
        );
        let inventory = h
            .root
            .read_character_backpack(&authority, fence.character_id)
            .await?
            .ok_or("backpack")?;
        let health = owner
            .runtime
            .lock()
            .await
            .live_creature_health(rat)
            .ok_or("rat health")?;
        let vitals = owner
            .observe_vitals(actor, session)
            .await
            .ok_or("caster vitals")?;
        let result = owner
            .use_legacy_rune(
                actor,
                UseCommand {
                    game_session_id: session,
                    command_id: 3,
                    item_fence: Some(fence),
                },
                UseIntent {
                    target: UseTarget::ItemByDefinition(rune),
                    use_with: Some(target),
                    use_with_map_item: None,
                    use_with_position: None,
                },
                None,
                true,
                true,
            )
            .await
            .ok_or("rune disposition")?;
        assert_eq!(result.disposition, UseDisposition::Exhausted);
        assert_eq!(result.reward_granted, None);
        assert_eq!(owner.observe_vitals(actor, session).await, Some(vitals));
        assert_eq!(
            h.root
                .read_character_backpack(&authority, fence.character_id)
                .await?,
            Some(inventory)
        );

        owner.refresh_attack_weapon(actor, session).await;
        owner.drain_auto_attacks().await;
        assert_eq!(
            owner.runtime.lock().await.live_creature_health(rat),
            Some(health)
        );
        assert!(
            !owner
                .states
                .attack
                .lock()
                .await
                .kills()
                .has_session(session)
        );
        owner.states.test_owner_time.store(deadline + 1, Relaxed);
        owner.refresh_attack_weapon(actor, session).await;
        owner.drain_auto_attacks().await;
        let after = owner
            .runtime
            .lock()
            .await
            .live_creature_health(rat)
            .ok_or("rat survives first swing")?;
        assert!(after < health, "the first due swing deals damage at expiry");
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        eprintln!(
            "POSTGRES_CASE_COMPLETED protection_zone_exit_holds_due_melee_swing_and_refuses_rune_without_spending"
        );
        Ok(())
    })
}
