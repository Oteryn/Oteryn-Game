use super::super::death_ml_loss_composed_fixtures::{
    current_fence, production_generation_with_pin,
};
use super::super::fixture::{Harness, debug, id};
use super::super::kill_reward_e2e_fixtures::scenario_thread::run_async;
use super::super::qengine_outfit_stories_fixtures::seed_production_progression_context;
use super::super::{Dependencies, TestResult, prepare_current_session};
use crate::content::NativeEntryStart;
use crate::durability::character_build::{
    BuildCause, BuildChangeRequest, BuildOccurrence, DurableBuildState, convert_vocation,
};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::CharacterLease;
use crate::gameplay_transport::connection::{
    FirstEntryOutcome, FreshAdmissionAuthority, UseCommand,
};
use crate::gameplay_transport::spell_character_facts::{CastFactsLoad, load_character_cast_facts};
use crate::map::boot::tests::{floor_items, floor_pins, teleport_bundle};
use oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin;
use oteryn_protocol_oteryn::actor_spell::{SpellCastDisposition, SpellCastIntent, SpellTarget};
use oteryn_protocol_oteryn::attack::AttackIntentDisposition;
use oteryn_protocol_oteryn::world_object::{UseDisposition, UseIntent, UseTarget};
use oteryn_protocol_oteryn::world_spatial::{StepDirection, StepDisposition};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use std::num::NonZeroU32;
use std::sync::atomic::Ordering::Relaxed;

#[test]
fn protection_zone_exit_holds_due_melee_swing_and_refuses_rune_without_spending() -> TestResult {
    exercise(false)
}

#[test]
fn aggressive_spell_lands_and_spends_mana_at_movement_lock_expiry() -> TestResult {
    exercise(true)
}

fn exercise(cast: bool) -> TestResult {
    run_async(async move |admin| {
        let h = Harness::create_with_admission_seed(admin, "m03_combat", cast, false).await?;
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
        let (controller, activation) = production_generation_with_pin(world, "content-1")?;
        let active = controller.active().ok_or("active generation")?;
        let native = active.native_gameplay().ok_or("native gameplay")?;
        let room = activation.qualified_room();
        let (bytes, load) = teleport_bundle();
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
        let mut cast_build = None;
        let mut facts = crate::gameplay_transport::actor_spell::tests::FACTS;
        if cast {
            seed_production_progression_context(&h, &owner, session).await?;
            let fence = current_fence(&owner, session).await?;
            let mut admitted = deps.admitted;
            admitted.item_fence = Some(fence.item_fence());
            admitted.first_entry = FirstEntryOutcome::Positioned;
            owner.admit_progression_session(&mut admitted).await;
            let formula = native.training_formula().ok_or("training formula")?;
            let before = DurableBuildState::default();
            let build = convert_vocation(formula, &before, "sorcerer").map_err(debug)?;
            h.root
                .commit_character_build(
                    &authority,
                    &h.node,
                    fence,
                    BuildChangeRequest {
                        occurrence: BuildOccurrence::from_bytes(id(90)).map_err(debug)?,
                        cause: BuildCause::VocationChoice,
                        before,
                        after: build.clone(),
                        pruned_stance: None,
                    },
                    formula,
                )
                .await
                .map_err(debug)?;
            let CastFactsLoad::Ready {
                facts: durable_facts,
                ..
            } = load_character_cast_facts(&h.root, &authority, fence.character_id).await
            else {
                return Err("durable caster facts unavailable".into());
            };
            facts = durable_facts;
            cast_build = Some((build, formula));
        }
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
            let mut states = owner.states.spell_states.lock().await;
            states
                .initialize(&runtime, actor, session, facts, (0, 0), owner.owner_now())
                .ok_or("spell state")?;
            if let Some((build, formula)) = &cast_build {
                assert!(states.load_owned_build(&runtime, actor, session, build));
                states
                    .get_mut(&runtime, actor, session)
                    .ok_or("caster spell state")?
                    .enable_owned_training(build, formula)
                    .map_err(debug)?;
            }
            (
                rat.actor,
                EntityRef {
                    identity: rat.actor.placement_identity(),
                    generation: rat.generation,
                },
            )
        };
        super::super::item_look_fixtures::seed_main_backpack(&h, &[("oteryn:item.tibia.i3155", 3)])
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
                CharacterLease::new(
                    crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                        .map_err(debug)?,
                    fence.character_lease_generation,
                )
                .map_err(debug)?,
            )
            .map_err(debug)?;

        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES (encode($1,'hex')::uuid,1)")
            .bind(id(41).as_slice()).execute(&h.pool).await?;
        {
            // Seed the initial known fight mode as the existing crosshair combat fixture does.
            let mut tx = h.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role = replica")
                .execute(&mut *tx)
                .await?;
            sqlx::query("UPDATE game_character_equipment_state SET combat_mode=1 WHERE character_id=encode($1,'hex')::uuid")
                .bind(id(41).as_slice()).execute(&mut *tx).await?;
            tx.commit().await?;
        }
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
        if cast {
            h.root
                .initialize_familiar_group(
                    &authority,
                    &h.node,
                    current_fence(&owner, session).await?,
                )
                .await
                .map_err(debug)?;
            let spell = (1..=u32::try_from(deps.spells.source_len())?)
                .filter_map(NonZeroU32::new)
                .find(|index| {
                    deps.spells
                        .indexed(*index)
                        .is_some_and(|spell| spell.key == "candidate:spell/energy_strike")
                })
                .ok_or("Energy Strike index")?;
            let intent = SpellCastIntent {
                spell,
                target: SpellTarget::AttackTarget,
                aim_at_target: true,
            };
            let before = owner
                .observe_vitals(actor, session)
                .await
                .ok_or("vitals before cast")?;
            let health = owner
                .runtime
                .lock()
                .await
                .live_creature_health(rat)
                .ok_or("target health")?;
            let locked = owner
                .cast_spell_completion(actor, session, 3, intent)
                .await
                .ok_or("locked cast reply")?;
            assert_eq!(locked.disposition, SpellCastDisposition::CoolingDown);
            assert_eq!(locked.vitals, None);
            assert_eq!(owner.observe_vitals(actor, session).await, Some(before));
            assert_eq!(
                owner.runtime.lock().await.live_creature_health(rat),
                Some(health)
            );

            owner.states.test_owner_time.store(deadline + 1, Relaxed);
            let ready = owner
                .cast_spell_completion(actor, session, 4, intent)
                .await
                .ok_or("ready cast reply")?;
            assert_eq!(ready.disposition, SpellCastDisposition::Cast);
            let after = owner
                .observe_vitals(actor, session)
                .await
                .ok_or("vitals after cast")?;
            assert_eq!(after.1.mana, before.1.mana - 20);
            assert!(
                owner
                    .runtime
                    .lock()
                    .await
                    .live_creature_health(rat)
                    .unwrap_or(0)
                    < health
            );
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await?;
            eprintln!(
                "POSTGRES_CASE_COMPLETED aggressive_spell_lands_and_spends_mana_at_movement_lock_expiry"
            );
            return Ok(());
        }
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
