use super::super::death_ml_loss_composed_fixtures::current_fence;
use super::super::fixture::{Harness, debug};
use super::super::kill_reward_e2e_fixtures::scenario_thread::run_async;
use super::super::{Dependencies, TestResult, prepare_current_session};
use crate::content::qualify_native_entry_room;
use crate::foundation::MovementLocalPosition;
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use crate::map::boot::tests::{floor_items, floor_pins, teleport_bundle};
use oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin;
use oteryn_gameplay_spell_rules::cast::STAIRHOP_COOLDOWN_KEY;
use oteryn_protocol_oteryn::world_spatial::{StepDirection, StepDisposition};

use oteryn_protocol_oteryn::actor_spell::{SpellCastDisposition, SpellCastIntent, SpellTarget};
use std::num::NonZeroU32;
use std::sync::atomic::Ordering::Relaxed;

// Crystal 201189f8 config.lua.dist:49 and src/creatures/players/player.cpp:2885-2890,
// 11698-11705. Only aggression checks pacification in src/creatures/combat/spells.cpp:433-442.
const REFERENCE_LOCK_US: u64 = 2_000_000;
const COMMIT_US: u64 = 300_000;

#[test]
fn stairs_start_two_second_aggression_lock_at_landing_commit() -> TestResult {
    exercise(
        "stairs_start_two_second_aggression_lock_at_landing_commit",
        (0, 0, 8),
        StepDirection::East,
        (2, 0, 7),
        true,
    )
}

#[test]
fn same_floor_teleport_locks_aggression_without_blocking_healing() -> TestResult {
    exercise(
        "same_floor_teleport_locks_aggression_without_blocking_healing",
        (0, 0, 8),
        StepDirection::South,
        (5, 1, 8),
        true,
    )
}

#[test]
fn protection_zone_exit_arms_aggression_lock_on_an_adjacent_tile() -> TestResult {
    exercise(
        "protection_zone_exit_arms_aggression_lock_on_an_adjacent_tile",
        (5, 1, 8),
        StepDirection::North,
        (5, 0, 8),
        true,
    )
}

#[test]
fn ordinary_same_floor_step_does_not_arm_aggression_lock() -> TestResult {
    exercise(
        "ordinary_same_floor_step_does_not_arm_aggression_lock",
        (2, 0, 8),
        StepDirection::East,
        (3, 0, 8),
        false,
    )
}

fn exercise(
    name: &'static str,
    origin: (i32, i32, i16),
    direction: StepDirection,
    landing: (i32, i32, i16),
    locked: bool,
) -> TestResult {
    use oteryn_gameplay_content::content::spell_data::authoring::spell_from_bundle;
    let strike = spell_from_bundle(
        &serde_json::from_str(include_str!("../../../../../../../tools/content-schema/spell-authoring/samples/starter-bundles/instant-energy_strike/spell.json"))?,
        &serde_json::from_str(include_str!("../../../../../../../tools/content-schema/spell-authoring/samples/starter-bundles/instant-energy_strike/dependencies.json"))?,
    ).map_err(debug)?;
    let heal = spell_from_bundle(
        &serde_json::from_str(include_str!("../../../../../../../tools/content-schema/spell-authoring/samples/starter-bundles/instant-magic_patch/spell.json"))?,
        &serde_json::from_str(include_str!("../../../../../../../tools/content-schema/spell-authoring/samples/starter-bundles/instant-magic_patch/dependencies.json"))?,
    ).map_err(debug)?;
    let book = crate::spell::SpellBook::new(vec![strike, heal]).map_err(debug)?;
    run_async(async move |admin| {
        let h = Harness::create_with_admission_seed(admin, "m03_parity", true, false).await?;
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
        let room = qualify_native_entry_room(world).map_err(debug)?;
        let (bytes, load) = teleport_bundle();
        let bundle = crate::map::boot::boot(&bytes, &floor_pins(load), world, channel, floor_items)
            .map_err(debug)?;
        let cells = bundle
            .movement_cells(room.movement_cells())
            .map_err(debug)?;
        let pin = ChannelContentPin::from_activation(
            world,
            1,
            room.compiled().server_digest(),
            room.compiled().client_digest(),
            bundle.frame_binding_digest(world),
            bundle.map_revision_digest(),
            origin,
        );
        let deps = Dependencies::with_content(pin, room, book)?;
        let mut owner = deps.owner(&h, &authority);
        owner.movement_cells = (&cells).into();
        let actor = deps.actor;
        let session = deps.admitted.game_session_id;
        let fence = current_fence(&owner, session).await?;
        deps.runtime
            .lock()
            .await
            .bind_attacker_lease(
                actor,
                session,
                crate::foundation::CharacterLease::new(
                    crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                        .map_err(debug)?,
                    fence.character_lease_generation,
                )
                .map_err(debug)?,
            )
            .map_err(debug)?;

        owner.states.test_owner_time.store(1, Relaxed);
        {
            let mut runtime = owner.runtime.lock().await;
            runtime
                .initialize_first_entry_position(actor)
                .map_err(debug)?;
            let mut states = owner.states.spell_states.lock().await;
            states
                .initialize(
                    &runtime,
                    actor,
                    session,
                    crate::spell::cast::CharacterCastFacts {
                        vocation: crate::spell::Vocation::Sorcerer,
                        level: 100,
                        magic_level: 50,
                        ..crate::gameplay_transport::actor_spell::tests::FACTS
                    },
                    (0, 0),
                    owner.owner_now(),
                )
                .ok_or("spell state")?;
            crate::gameplay_transport::actor_spell::tests::wound(&mut states, actor, session, 1);
        }
        owner
            .states
            .test_step_commit_time
            .store(COMMIT_US + 1, Relaxed);
        let step = owner.paced_step(actor, session, direction).await.0;
        assert_eq!(step.disposition, StepDisposition::Moved);
        let (x, y, floor) = landing;
        let expiry = COMMIT_US + REFERENCE_LOCK_US;
        // spells.cpp:433-442 refuses an aggressive spell in a protection zone before it reads
        // the pacification, and the same-floor teleport lands in the fixture's zone (5, 1, 8).
        let protected = landing == (5, 1, 8);
        {
            let runtime = owner.runtime.lock().await;
            assert_eq!(
                runtime
                    .read_actor_position(actor)
                    .map_err(debug)?
                    .position(),
                MovementLocalPosition { x, y, floor }
            );
            let states = owner.states.spell_states.lock().await;
            assert_eq!(
                states
                    .get(&runtime, actor, session)
                    .ok_or("caster")?
                    .cooldowns
                    .group_ready_at(STAIRHOP_COOLDOWN_KEY)
                    .map(|deadline| deadline.get()),
                locked.then_some(expiry)
            );
        }
        let aim = |index| -> TestResult<SpellCastIntent> {
            Ok(SpellCastIntent {
                spell: NonZeroU32::new(index).ok_or("spell index")?,
                target: SpellTarget::None,
                aim_at_target: false,
            })
        };
        if locked {
            owner.states.test_owner_time.store(expiry, Relaxed);
            let before = owner
                .observe_vitals(actor, session)
                .await
                .ok_or("initial vitals")?;
            let strike = owner
                .cast_spell_completion(actor, session, 1, aim(1)?)
                .await
                .ok_or("strike result")?;
            assert_eq!(
                strike.disposition,
                if protected {
                    SpellCastDisposition::Rejected
                } else {
                    SpellCastDisposition::CoolingDown
                }
            );
            assert_eq!(strike.vitals, None);
            assert_eq!(owner.observe_vitals(actor, session).await, Some(before));
            let heal = owner.cast_spell(actor, session, 2, aim(2)?).await;
            assert_eq!(heal.disposition, SpellCastDisposition::Cast);
            let after = owner
                .observe_vitals(actor, session)
                .await
                .ok_or("healed vitals")?;
            assert!(after.1.health > before.1.health);
            assert_eq!(after.1.mana, before.1.mana - 6);
            owner.states.test_owner_time.store(expiry + 1, Relaxed);
        }
        // The protection-zone gate is the dispatcher's: the bare owner has no tile facts.
        let third = if protected {
            owner
                .cast_spell_completion(actor, session, 3, aim(1)?)
                .await
                .ok_or("protected strike result")?
        } else {
            owner.cast_spell(actor, session, 3, aim(1)?).await
        };
        assert_eq!(
            third.disposition,
            if protected {
                SpellCastDisposition::Rejected
            } else {
                SpellCastDisposition::TargetRequired
            }
        );
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        eprintln!("POSTGRES_CASE_COMPLETED {name}");
        Ok(())
    })
}
