use super::fixture::{Harness, debug, run};
use super::quest_world_callbacks_fixtures::wire;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use crate::gameplay_transport::item_fence_of;
use oteryn_protocol_oteryn::attack::{
    AttackIntentDisposition, COMMAND_TYPE_ATTACK_TARGET_INTENT, COMMAND_TYPE_FIGHT_MODES_INTENT,
    FightModes, decode_attack_intent_result, encode_attack_target_intent,
};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;

static CASES: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn on_scenario_stack(case: fn() -> TestResult) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || case().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "C01 scenario thread panicked")?
        .map_err(Into::into)
}

#[test]
fn stale_and_non_creature_targets_and_invalid_modes_leave_combat_unchanged() -> TestResult {
    on_scenario_stack(refusals)
}

fn refusals() -> TestResult {
    let _case = CASES
        .lock()
        .map_err(|_| "C01 database fixture gate poisoned")?;
    run(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "f_c01_refusals", true, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let mut deps = Dependencies::new()?;
        deps.combat_room = Some(deps.room.clone());
        let owner = deps.owner(&h, &authority);
        let mut admitted = deps.admitted;
        let session = admitted.game_session_id;
        let actor = deps.actor;
        let own_ref = {
            let mut runtime = deps.runtime.lock().await;
            runtime
                .initialize_first_entry_position(actor)
                .map_err(debug)?;
            let player = runtime
                .visible_entities()
                .players
                .into_iter()
                .find(|player| player.actor == actor)
                .ok_or("visible fixture player")?;
            EntityRef {
                identity: actor.placement_identity(),
                generation: player.generation,
            }
        };
        deps.initialize(&owner).await;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(owner.offered_capabilities(), &[6, 17, 21])
                .ok_or("attack capability")?;
        let (current, _) = FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(session)
            .await?;
        admitted.item_fence = item_fence_of(current);

        let initial = owner
            .observe_actor_combat_state(actor, session)
            .await
            .ok_or("initial combat state")?;
        assert_eq!(initial.target, None);
        assert_eq!(initial.modes, FightModes::DEFAULT);
        let stale = EntityRef {
            generation: own_ref
                .generation
                .checked_add(1)
                .ok_or("fixture generation overflow")?,
            ..own_ref
        };
        for (target, expected) in [
            (stale, AttackIntentDisposition::TargetNotVisible),
            (own_ref, AttackIntentDisposition::TargetNotACreature),
        ] {
            let id = admitted.continuity.next_command_id;
            let result = wire(
                &owner,
                &mut admitted,
                id,
                COMMAND_TYPE_ATTACK_TARGET_INTENT,
                encode_attack_target_intent(Some(&target)).map_err(debug)?,
            )
            .await?;
            assert_eq!(
                decode_attack_intent_result(&result).map_err(debug)?,
                expected
            );
            assert_eq!(
                owner.observe_actor_combat_state(actor, session).await,
                Some(initial)
            );
        }
        // Valid protobuf framing with one invalid fight mode, chase mode or secure flag.
        for invalid in [
            [8, 4, 16, 1, 24, 1],
            [8, 1, 16, 3, 24, 1],
            [8, 1, 16, 1, 24, 2],
        ] {
            let result = super::hireling_store_fixtures::serve(
                &owner,
                &mut admitted,
                (COMMAND_TYPE_FIGHT_MODES_INTENT, invalid.to_vec()),
            )
            .await?;
            assert_eq!(
                result,
                (oteryn_protocol_oteryn::CommandStatus::Rejected, Vec::new())
            );
            assert_eq!(
                owner.observe_actor_combat_state(actor, session).await,
                Some(initial)
            );
        }
        let harm: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_pvp_harm")
            .fetch_one(&h.pool)
            .await?;
        assert_eq!(harm, 0);
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        eprintln!(
            "POSTGRES_CASE_COMPLETED stale_and_non_creature_targets_and_invalid_modes_leave_combat_unchanged"
        );
        Ok(())
    })
}

#[test]
fn protection_zone_and_reentry_refuse_melee_on_both_sides() -> TestResult {
    on_scenario_stack(zone_and_reentry)
}

fn zone_and_reentry() -> TestResult {
    use super::fixture::id;
    use super::loop_monster_fixtures::fixture::dependencies;
    use crate::foundation::{ControlLossMark, MovementLocalPosition, WorldId};

    let _case = CASES
        .lock()
        .map_err(|_| "C01 database fixture gate poisoned")?;
    run(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "f_c01_zone_and_reentry", false, false)
            .await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let (controller, pin) =
            crate::content::native_gameplay::test_support::activated_loop_monster(
                WorldId::decode(&id(42)).map_err(debug)?,
                false,
            );
        let active = controller.active().ok_or("active generation")?;
        let (deps, rat) = dependencies(active, &pin)?;
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(active);
        let mut admitted = deps.admitted;
        let actor = deps.actor;
        let session = admitted.game_session_id;
        admitted.runtime_actor = Some(actor);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(owner.offered_capabilities(), &[6, 17, 21])
                .ok_or("attack capability")?;
        let (current, _) = FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(session)
            .await?;
        admitted.item_fence = item_fence_of(current);
        deps.initialize(&owner).await;

        // The Thalom qualification room has a protection zone at (1, 10).
        let protected = MovementLocalPosition {
            x: 1,
            y: 10,
            floor: -7,
        };
        let open_rat = MovementLocalPosition { y: 11, ..protected };
        let open_player = MovementLocalPosition { x: 2, ..open_rat };
        let initial = owner
            .observe_actor_combat_state(actor, session)
            .await
            .ok_or("initial combat state")?;
        let initial_health = deps
            .runtime
            .lock()
            .await
            .companion_snapshot(rat)
            .map_err(debug)?
            .health;

        for (player_at, rat_at, expected) in [
            (
                open_player,
                protected,
                AttackIntentDisposition::ProtectionZone,
            ),
            (protected, open_rat, AttackIntentDisposition::ProtectionZone),
            (
                open_player,
                open_rat,
                AttackIntentDisposition::ReentryProtected,
            ),
        ] {
            let target = {
                let mut runtime = deps.runtime.lock().await;
                let before = runtime.read_actor_position(actor).map_err(debug)?;
                if before.position() != player_at {
                    runtime
                        .borrow_movement_position()
                        .commit_adjacent(before, player_at)
                        .map_err(debug)?;
                }
                let before = runtime.read_actor_position(rat).map_err(debug)?;
                if before.position() != rat_at {
                    runtime
                        .borrow_movement_position()
                        .commit_creature_relocation(rat, before, rat_at)
                        .map_err(debug)?;
                }
                if expected == AttackIntentDisposition::ReentryProtected {
                    runtime
                        .record_control_loss(
                            actor,
                            session,
                            ControlLossMark {
                                epoch: 1,
                                grace_deadline: i64::MAX,
                            },
                        )
                        .map_err(debug)?;
                    runtime
                        .restore_control_after_committed_reentry(
                            actor,
                            session,
                            1,
                            owner.owner_now().get(),
                        )
                        .map_err(debug)?;
                }
                let row = runtime
                    .visible_entities()
                    .creatures
                    .into_iter()
                    .find(|row| row.actor == rat)
                    .ok_or("visible rat")?;
                EntityRef {
                    identity: rat.placement_identity(),
                    generation: row.generation,
                }
            };
            let id = admitted.continuity.next_command_id;
            let result = wire(
                &owner,
                &mut admitted,
                id,
                COMMAND_TYPE_ATTACK_TARGET_INTENT,
                encode_attack_target_intent(Some(&target)).map_err(debug)?,
            )
            .await?;
            assert_eq!(
                decode_attack_intent_result(&result).map_err(debug)?,
                expected,
                "attacker at {player_at:?}, rat at {rat_at:?}"
            );
            assert_eq!(
                owner.observe_actor_combat_state(actor, session).await,
                Some(initial)
            );
            assert_eq!(
                deps.runtime
                    .lock()
                    .await
                    .companion_snapshot(rat)
                    .map_err(debug)?
                    .health,
                initial_health
            );
        }
        {
            // On the inbound side the monster owner sees the same reentry window.
            let (runtime, states, attack) = owner.runtime_with_combat_states().await;
            let now = owner.owner_now().get();
            let position = runtime.read_actor_position(actor).map_err(debug)?;
            let census = [(actor, position, Some(session))];
            let candidates_at = |time| {
                crate::gameplay_transport::monster_ai_cycle::melee_targets(
                    &deps.room, &runtime, &states, &attack, &census, time,
                )
            };
            assert_eq!(
                candidates_at(now),
                vec![(actor, open_player, session, false, true)]
            );
            assert_eq!(
                candidates_at(now + 4_000_000),
                vec![(actor, open_player, session, false, false)]
            );
        }
        let harm: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_pvp_harm")
            .fetch_one(&h.pool)
            .await?;
        assert_eq!(harm, 0);
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        eprintln!("POSTGRES_CASE_COMPLETED protection_zone_and_reentry_refuse_melee_on_both_sides");
        Ok(())
    })
}
