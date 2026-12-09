use super::death_ml_loss_composed_fixtures::current_fence;
use super::fixture::{Harness, debug};
use super::kill_reward_e2e_fixtures::scenario_thread::run_async;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::qualify_native_entry_room;
use crate::foundation::MovementLocalPosition;
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use crate::map::boot::tests::{floor_items, floor_pins, teleport_bundle};
use oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin;
use oteryn_gameplay_spell_rules::cast::STAIRHOP_COOLDOWN_KEY;
use oteryn_protocol_oteryn::world_spatial::{StepDirection, StepDisposition};

#[test]
fn missing_teleport_destination_keeps_actor_on_entrance() -> TestResult {
    exercise(
        "missing_teleport_destination_keeps_actor_on_entrance",
        3,
        false,
    )
}

#[test]
fn solid_teleport_destination_keeps_actor_on_entrance() -> TestResult {
    exercise(
        "solid_teleport_destination_keeps_actor_on_entrance",
        4,
        false,
    )
}

#[test]
fn stale_route_snapshot_cannot_move_actor_onto_teleport() -> TestResult {
    exercise(
        "stale_route_snapshot_cannot_move_actor_onto_teleport",
        4,
        true,
    )
}

fn exercise(name: &'static str, entrance_x: i32, stale: bool) -> TestResult {
    run_async(async move |admin| {
        let h = Harness::create_with_admission_seed(admin, "m03_refusal", true, false).await?;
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
            (entrance_x, 0, 8),
        );
        let deps = Dependencies::with_content(
            pin,
            room,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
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

        let initial = {
            let mut runtime = deps.runtime.lock().await;
            runtime
                .initialize_first_entry_position(actor)
                .map_err(debug)?;
            runtime.read_actor_position(actor).map_err(debug)?
        };
        deps.initialize(&owner).await;
        let (step, expected) = if stale {
            assert_eq!(
                owner
                    .paced_step(actor, session, StepDirection::East)
                    .await
                    .0
                    .disposition,
                StepDisposition::Moved,
            );
            let current = deps
                .runtime
                .lock()
                .await
                .read_actor_position(actor)
                .map_err(debug)?;
            assert_eq!(
                current.position(),
                MovementLocalPosition {
                    x: 5,
                    y: 0,
                    floor: 8
                }
            );
            let (step, _) = owner
                .ordinary_paced_step(actor, session, StepDirection::South, Some(initial), None)
                .await;
            assert_eq!(step.disposition, StepDisposition::Rejected);
            (step, current.position())
        } else {
            let (step, _) = owner.paced_step(actor, session, StepDirection::South).await;
            assert_eq!(step.disposition, StepDisposition::Moved);
            (
                step,
                MovementLocalPosition {
                    x: entrance_x,
                    y: 1,
                    floor: 8,
                },
            )
        };
        {
            let runtime = deps.runtime.lock().await;
            assert_eq!(
                runtime
                    .read_actor_position(actor)
                    .map_err(debug)?
                    .position(),
                expected
            );
            let states = owner.states.spell_states.lock().await;
            assert_eq!(
                states
                    .get(&runtime, actor, session)
                    .ok_or("spell state")?
                    .cooldowns
                    .group_ready_at(STAIRHOP_COOLDOWN_KEY),
                None
            );
        }
        if stale {
            assert!(step.moved_to.is_none());
        } else {
            let reported = step
                .moved_to
                .ok_or("teleport entrance observation")?
                .actor_position;
            assert_eq!(
                (reported.x, reported.y, reported.floor),
                (expected.x, expected.y, expected.floor)
            );
        }
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        eprintln!("POSTGRES_CASE_COMPLETED {name}");
        Ok(())
    })
}
