use super::fixture::{Harness, debug, id};
use super::kill_reward_e2e_fixtures::scenario_thread::{run_async, with_fixture};
use super::quest_world_callbacks_fixtures::{local, wire};
use super::{Dependencies, FirstEntryOutcome, TestResult, prepare_current_session};
use crate::content::NativeEntryStart;
use crate::foundation::{ChannelContentPin, WorldId};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use crate::map::{floor::Ground, overlay::TilePos};
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::world_spatial::{
    CAPABILITY_PACED_MOVEMENT_V1, COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, StepDirection,
    StepDisposition, decode_step_result_paced, encode_step_intent,
};
use std::sync::Arc;

#[derive(serde::Deserialize)]
struct Route {
    from: (u16, u16, i8),
    to: (u16, u16, i8),
}

fn position((x, y, z): (u16, u16, i8)) -> Position {
    Position { x, y, floor: -z }
}

#[test]
fn vengoth_both_entrances_return_level_249_and_teleport_level_250_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_async(async |admin| {
        let evidence: serde_json::Value = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../tools/content-schema/quest-authoring/samples/data-reconcile/feaster_of_souls_quest.json"
        )))?;
        let routes = evidence
            .pointer("/resolutions/0/value/entries")
            .and_then(serde_json::Value::as_array)
            .and_then(|entries| {
                entries.iter().find(|entry| {
                    entry["interaction_id"]
                        == "canary:interaction/feaster_of_souls/actions_entrances"
                })
            })
            .and_then(|entry| entry.pointer("/semantics/routes"))
            .ok_or("retained Feaster entrance routes")?;
        let routes: Vec<Route> = serde_json::from_value(routes.clone())?;
        let [west, east, ..] = routes.as_slice() else {
            return Err("both Vengoth routes are required".into());
        };

        let world_id = WorldId::decode(&id(42)).map_err(debug)?;
        let (controller, activated) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                world_id,
                "content-1",
            )?;
        let generation = controller.active().ok_or("active generation")?;
        let native = generation.native_gameplay().ok_or("native gameplay")?;
        let policy = native
            .progression()
            .ok_or("native progression")?
            .policy_for("profile-1", "ruleset-1", "content-1")
            .map_err(debug)?;
        let loaded = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
            .map_err(debug)?;
        let catalogue = Arc::new(loaded.catalogue().clone());

        let starts = [
            (west, StepDirection::East, -1),
            (east, StepDirection::West, 1),
        ];
        let areas = starts
            .each_ref()
            .map(|(route, _, _)| [(route.from.0, route.from.1), (route.to.0, route.to.1)]);
        let world = super::qc_pinned_world::world_near(native, areas.as_flattened())?;
        let room = activated.qualified_room();
        let cells = world.movement_cells(room.movement_cells()).map_err(debug)?;
        let identity = generation.identity();
        let frame = activated.frame_binding().digest();

        for (route, direction, offset) in starts {
            let trigger = position(route.from);
            let landing = position(route.to);
            let origin = Position {
                x: trigger.x.checked_add_signed(offset).ok_or("approach x")?,
                ..trigger
            };
            for Position { x, y, floor } in [origin, trigger, landing] {
                assert_eq!(
                    world.qualification_step_ground(TilePos { x, y, floor }),
                    Ground::Walkable,
                    "pinned Vengoth route tile ({x}, {y}, {floor})"
                );
            }
            let start = local(origin);
            let (x, y, floor) = (start.x, start.y, start.floor);
            let pin = ChannelContentPin::from_activation(
                world_id,
                activated.activation_sequence(),
                identity.server_artifact_digest(),
                identity.client_artifact_digest(),
                frame,
                world.map_revision_digest(),
                (x, y, floor),
            );
            let room = room
                .bundle_view(
                    cells.clone(),
                    frame,
                    world.map_revision_digest(),
                    NativeEntryStart { x, y, floor },
                )
                .ok_or("Vengoth bundle room")?;
            for (level, expected) in [(249, origin), (250, landing)] {
                let h = Harness::create_with_admission_seed(
                    admin.clone(),
                    "vengoth_step_in",
                    false,
                    false,
                )
                .await?;
                with_fixture(h, async |h| {
                    let xp = policy
                        .thresholds
                        .iter()
                        .find(|threshold| threshold.level == level)
                        .ok_or("native level threshold")?
                        .minimum_experience
                        .get();
                    // Arrange a revision-one historical Character using the native XP curve.
                    let inserted = sqlx::query(
                        "INSERT INTO game_character_progression_state VALUES \
                         (encode($1,'hex')::uuid,1,$2,$3,'profile-1','ruleset-1','content-1',$4,$5,$6,$7,$8)",
                    )
                    .bind(id(41).as_slice())
                    .bind(i64::from(level))
                    .bind(xp)
                    .bind(&policy.context.simulation)
                    .bind(&policy.context.evidence)
                    .bind(&policy.context.declaration)
                    .bind(&policy.policy_revision)
                    .bind(&policy.reward_revision)
                    .execute(&h.pool)
                    .await?;
                    assert_eq!(inserted.rows_affected(), 1);

                    let admission = prepare_current_session(h).await?;
                    let seal = h.recovery.seal_current().map_err(debug)?;
                    let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
                    let mut deps = Dependencies::with_content(
                        pin.clone(),
                        room.clone(),
                        crate::spell::cast::v1_spell_book().map_err(debug)?,
                    )?;
                    deps.combat_room = Some(room.clone());
                    let actor = deps.actor;
                    deps.runtime
                        .lock()
                        .await
                        .initialize_pinned_test_position(actor, start)
                        .map_err(debug)?;
                    let mut owner = deps.owner(h, &authority);
                    owner.active_generation = Some(generation);
                    owner.quest_catalogue = Some(Arc::clone(&catalogue));
                    let mut admitted = deps.admitted;
                    let session = admitted.game_session_id;
                    admitted.first_entry = FirstEntryOutcome::Positioned;
                    let fence = owner
                        .current_quest_fence_durable(session)
                        .await
                        .map_err(debug)?
                        .ok_or("current fence")?;
                    deps.bind_lease(fence.item_fence()).await?;
                    admitted.item_fence = Some(fence.item_fence());
                    super::tutorial_vitals_fixture::publish_native_activation(h, &activated).await?;
                    h.root
                        .initialize_admission_equipment(
                            &authority,
                            &h.node,
                            &fence.item_fence(),
                            identity.server_artifact_digest(),
                            admission.operation(),
                        )
                        .await
                        .map_err(debug)?;
                    owner.admit_progression_session(&mut admitted).await;
                    assert!(owner.progression_binding(session).is_some());
                    let character = fence.character_id;
                    let progression = h
                        .root
                        .read_character_progression(&authority, character)
                        .await
                        .map_err(debug)?
                        .ok_or("seeded Character progression")?;
                    assert_eq!(progression.level, level);
                    {
                        let runtime = deps.runtime.lock().await;
                        let mut states = owner.states.spell_states.lock().await;
                        states
                            .initialize(
                                &runtime,
                                actor,
                                session,
                                crate::spell::cast::CharacterCastFacts {
                                    level: progression.level,
                                    ..crate::gameplay_transport::actor_spell::tests::FACTS
                                },
                                (0, 0),
                                owner.owner_now(),
                            )
                            .ok_or("live Character level")?;
                    }
                    owner.admit_quest_session(&admitted).await;
                    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                        owner.offered_capabilities(),
                        &[4, 6, CAPABILITY_PACED_MOVEMENT_V1],
                    )
                    .ok_or("ordinary STEP capabilities")?;
                    let quest = h
                        .root
                        .read_character_quest_state(&authority, character)
                        .await
                        .map_err(debug)?;
                    let before = deps
                        .runtime
                        .lock()
                        .await
                        .read_actor_position(actor)
                        .map_err(debug)?;
                    assert_eq!(before.position(), start);
                    let command = admitted.continuity.next_command_id;
                    let reply = wire(
                        &owner,
                        &mut admitted,
                        command,
                        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
                        encode_step_intent(direction),
                    )
                    .await?;
                    assert_eq!(
                        decode_step_result_paced(&reply, true).map_err(debug)?,
                        StepDisposition::Moved,
                        "level {level} STEP into {trigger:?}"
                    );
                    let after = deps
                        .runtime
                        .lock()
                        .await
                        .read_actor_position(actor)
                        .map_err(debug)?;
                    assert_eq!(
                        after.position(),
                        local(expected),
                        "level {level} at {trigger:?}"
                    );
                    // The STEP translated onto the entrance, then returned or teleported.
                    assert!(after.last_translation_revision() > before.revision() + 1);
                    assert_eq!(
                        h.root
                            .read_character_quest_state(&authority, character)
                            .await
                            .map_err(debug)?,
                        quest,
                        "level {level} at {trigger:?}"
                    );
                    assert_eq!(
                        h.root
                            .read_character_progression(&authority, character)
                            .await
                            .map_err(debug)?,
                        Some(progression),
                        "level {level} at {trigger:?}"
                    );
                    Ok(())
                })
                .await?;
            }
        }
        eprintln!(
            "POSTGRES_CASE_COMPLETED vengoth_both_entrances_return_level_249_and_teleport_level_250_postgres"
        );
        Ok(())
    })
}
