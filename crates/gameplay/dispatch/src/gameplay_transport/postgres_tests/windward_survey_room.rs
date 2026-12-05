//! Original #3631 terrain candidate exercised through native STEP and USE.
//! Only the earlier Stag stage is seeded, inside this disposable fixture.
use std::sync::Arc;
use std::time::Duration;

use super::desert_earned_route_fixtures::walk_to;
use super::fixture::{Harness, debug, id, run};
use super::l6_paradox_native_fixtures::at;
use super::qengine_outfit_stories_fixtures::seed_quest_prerequisites;
use super::quest_world_callbacks_fixtures::{local, wire};
use super::source_world_crop::compile_regions;
use super::{AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult};
use crate::content::{NativeEntryStart, channel_content_pin::ChannelContentPin};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use crate::map::overlay::TilePos;
use oteryn_gameplay_quests::quest::world_callbacks::{Callback, Position, Trigger};
use oteryn_gameplay_quests::quest::{loader, world_callbacks};
use oteryn_protocol_oteryn::world_object::{
    COMMAND_TYPE_USE_INTENT, UseDisposition, WorldObjectTarget, decode_use_result,
    encode_use_intent,
};
use oteryn_protocol_oteryn::world_spatial::{
    CAPABILITY_PACED_MOVEMENT_V1, COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, StepDirection,
    StepDisposition, decode_step_result_profile, encode_step_intent,
};

const APPROACH: Position = point(32428, 32490, -5);
const ENTRY: Position = point(32429, 32489, -5);
const LANDING: Position = point(32518, 32490, -1);
const WALL: Position = point(32519, 32486, -1);
const STANCE: Position = point(WALL.x, WALL.y + 1, WALL.floor);
const EXTERIOR: Position = point(32429, 32490, -5);

const STAG: &str = crate::durability::stag_beaks::STAGE;
const STAG_QUEST: &str = "oteryn:quest.the_order_of_the_stag_quest";
const RESTORED: i64 = 13;
const ENTRY_KEY: &str = "oteryn:quest-callback/authored-windward-survey-entry";
const EXIT_KEY: &str = "oteryn:quest-callback/authored-windward-survey-return";

const fn point(x: u16, y: u16, floor: i8) -> Position {
    Position { x, y, floor }
}

#[test]
fn windward_survey_room_native_entry_refuses_then_admits_without_quest_writes() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("windward-survey-room", || {
        run(async |admin| {
            let h =
                Harness::create_with_admission_seed(admin, "windward_survey", false, false).await?;
            super::prepare_current_session(&h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let world_id = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
            let (controller, activated) =
                super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                    world_id,
                    "content-1",
                )?;
            let generation = controller.active().ok_or("active generation")?;
            let native = generation.native_gameplay().ok_or("native generation")?;
            let tile = |pos: Position| TilePos {
                x: pos.x,
                y: pos.y,
                floor: pos.floor,
            };
            let world = compile_regions(
                tile(point(APPROACH.x, WALL.y, ENTRY.floor)),
                tile(point(WALL.x, EXTERIOR.y + 1, WALL.floor)),
                tile(APPROACH),
                native,
                |diagnostic| {
                    [APPROACH, ENTRY, LANDING, WALL, STANCE, EXTERIOR]
                        .iter()
                        .any(|pos| {
                            (pos.x, pos.y, pos.floor)
                                == (diagnostic.x, diagnostic.y, diagnostic.floor)
                        })
                },
            )?;
            for cell in [APPROACH, ENTRY, LANDING, STANCE, EXTERIOR] {
                assert!(
                    world.enterable(tile(cell)),
                    "expected walkable Windward seam at {cell:?}"
                );
            }
            assert!(!world.enterable(tile(WALL)));
            let cells = world
                .movement_cells(activated.qualified_room().movement_cells())
                .map_err(debug)?;
            let frame = activated.frame_binding().digest();
            let start = local(APPROACH);
            let identity = generation.identity();
            let revision = world.map_revision_digest();
            let pin = ChannelContentPin::from_activation(
                world_id,
                1,
                identity.server_artifact_digest(),
                identity.client_artifact_digest(),
                frame,
                revision,
                (start.x, start.y, start.floor),
            );
            let room = activated
                .qualified_room()
                .bundle_view(
                    cells,
                    frame,
                    revision,
                    NativeEntryStart {
                        x: start.x,
                        y: start.y,
                        floor: start.floor,
                    },
                )
                .ok_or("Windward bundle room")?;
            let mut deps = Dependencies::with_content(
                pin,
                room.clone(),
                crate::spell::cast::v1_spell_book().map_err(debug)?,
            )?;
            deps.combat_room = Some(room);
            deps.runtime
                .lock()
                .await
                .initialize_pinned_test_position(deps.actor, start)
                .map_err(debug)?;
            let mut owner = deps.owner(&h, &authority);
            owner.active_generation = Some(generation);
            let loaded = loader::load_embedded_quest_state("content-1").map_err(debug)?;
            let catalogue = loaded.catalogue().clone();
            let registered = world_callbacks::load_for(&catalogue)?;
            let entry = registered
                .iter()
                .find(|row| row.key == ENTRY_KEY)
                .ok_or("registered Windward entry")?;
            let exit = registered
                .iter()
                .find(|row| row.key == EXIT_KEY)
                .ok_or("registered Windward return")?;
            assert_eq!(entry.trigger, Trigger::StepIn);
            assert!(entry.is_read_only());
            assert_eq!(entry.teleport, Some(LANDING));
            let [guard] = entry.storage.as_slice() else {
                return Err("expected one canonical Stag guard".into());
            };
            assert_eq!(guard.track, STAG);
            assert_eq!((guard.minimum, guard.maximum), (RESTORED, RESTORED));
            assert_eq!(exit.trigger, Trigger::Use);
            assert!(!exit.has_state());
            assert_eq!(exit.teleport, Some(EXTERIOR));
            let stag_exit =
                super::quest_world_callbacks_fixtures::callback("order-of-the-stag-crypt-exit")?;
            assert_eq!(stag_exit.trigger, Trigger::Use);
            assert!(registered.contains(&stag_exit));
            owner.quest_catalogue = Some(Arc::new(catalogue));

            let mut admitted = deps.admitted;
            admitted.first_entry = super::FirstEntryOutcome::Positioned;
            let session = admitted.game_session_id;
            let fence = owner
                .current_quest_fence_durable(session)
                .await
                .map_err(debug)?
                .ok_or("current quest fence")?;
            deps.runtime
                .lock()
                .await
                .bind_attacker_lease(
                    deps.actor,
                    session,
                    crate::foundation::CharacterLease::new(
                        crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                            .map_err(debug)?,
                        fence.character_lease_generation,
                    )
                    .map_err(debug)?,
                )
                .map_err(debug)?;
            admitted.item_fence = Some(fence.item_fence());
            sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
                .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
            sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)")
                .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(identity.server_artifact_digest().as_slice())
                .bind(identity.client_artifact_digest().as_slice()).bind(frame.as_slice()).execute(&h.pool).await?;
            // The framed STEP reads the current durable equipment snapshot.
            let fresh = super::fresh_fixture::fresh::Source::new(0)?.request()?;
            h.root
                .initialize_admission_equipment(
                    &authority,
                    &h.node,
                    &fence.item_fence(),
                    identity.server_artifact_digest(),
                    fresh.operation(),
                )
                .await
                .map_err(debug)?;
            h.root
                .read_movement_equipment(
                    &authority,
                    &h.node,
                    &fence.item_fence(),
                    identity.server_artifact_digest(),
                )
                .await
                .map_err(debug)?;
            owner.admit_progression_session(&mut admitted).await;
            deps.initialize(&owner).await;
            owner.admit_quest_session(&admitted).await;
            admitted.continuity.selected_capabilities =
                crate::gameplay_transport::capabilities::SelectedCapabilities::select(
                    owner.offered_capabilities(),
                    &[4, 6, 11, CAPABILITY_PACED_MOVEMENT_V1, 15, 18],
                )
                .ok_or("Windward movement and use capabilities")?;

            let character = fence.character_id.as_bytes().as_slice();
            step(
                &mut owner,
                &mut admitted,
                StepDirection::East,
                StepDisposition::Moved,
                EXTERIOR,
            )
            .await?;
            seed_quest_prerequisites(&h, &owner, &admitted, &[(STAG.into(), RESTORED - 1)], 179)
                .await?;
            owner.refresh_quest_session(session, false).await;
            let before = saved_quest(&h, character).await?;
            step(
                &mut owner,
                &mut admitted,
                StepDirection::North,
                StepDisposition::Moved,
                EXTERIOR,
            )
            .await?;
            assert_eq!(saved_quest(&h, character).await?, before);

            seed_quest_prerequisites(&h, &owner, &admitted, &[(STAG.into(), RESTORED)], 180)
                .await?;
            owner.refresh_quest_session(session, false).await;
            let before = saved_quest(&h, character).await?;
            let items = live_items(&h).await?;
            for _ in 0..2 {
                step(
                    &mut owner,
                    &mut admitted,
                    StepDirection::North,
                    StepDisposition::Moved,
                    LANDING,
                )
                .await?;
                walk_to(&mut owner, &mut admitted, STANCE).await?;
                // This wall is not one of staging's allowlisted blocked STEP portals.
                step(
                    &mut owner,
                    &mut admitted,
                    StepDirection::North,
                    StepDisposition::Blocked,
                    STANCE,
                )
                .await?;
                return_through_wall(&mut owner, &mut admitted).await?;
                assert_eq!(saved_quest(&h, character).await?, before);
                assert_eq!(live_items(&h).await?, items);
            }
            println!("POSTGRES_CASE_COMPLETED windward_survey_room");
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await?;
            Ok(())
        })
    })
}

async fn step(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    direction: StepDirection,
    disposition: StepDisposition,
    destination: Position,
) -> TestResult {
    owner.clock_origin -= Duration::from_secs(2);
    let response = wire(
        owner,
        admitted,
        admitted.continuity.next_command_id,
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
        encode_step_intent(direction),
    )
    .await?;
    assert_eq!(
        decode_step_result_profile(&response, true, false)
            .map_err(debug)?
            .disposition,
        disposition
    );
    assert_eq!(at(owner, admitted).await?, destination);
    Ok(())
}

async fn return_through_wall(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    use crate::map::view::{MapFacts, placement_key};
    let map = owner.bundle_map().ok_or("Windward map")?;
    let key = placement_key(
        TilePos {
            x: WALL.x,
            y: WALL.y,
            floor: WALL.floor,
        },
        1,
    )
    .ok_or("Windward wall placement")?;
    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    let target = WorldObjectTarget {
        placement,
        expected_revision: map.facts.object_revision(key),
    };
    owner.clock_origin -= Duration::from_secs(2);
    let response = wire(
        owner,
        admitted,
        admitted.continuity.next_command_id,
        COMMAND_TYPE_USE_INTENT,
        encode_use_intent(&target).map_err(debug)?,
    )
    .await?;
    assert_eq!(
        decode_use_result(&response).map_err(debug)?,
        UseDisposition::Committed
    );
    assert_eq!(at(owner, admitted).await?, EXTERIOR);
    Ok(())
}

async fn saved_quest(
    h: &Harness,
    character: &[u8],
) -> TestResult<Vec<(String, String, serde_json::Value)>> {
    Ok(sqlx::query_as(
        "SELECT 'state', xmin::text, to_jsonb(s) FROM game_character_quest_states s
         WHERE character_id=encode($1,'hex')::uuid
         UNION ALL SELECT 'track', xmin::text, to_jsonb(t) FROM game_character_quest_tracks t
         WHERE character_id=encode($1,'hex')::uuid
         UNION ALL SELECT 'receipt', xmin::text, to_jsonb(r) FROM game_character_quest_receipts r
         WHERE character_id=encode($1,'hex')::uuid ORDER BY 1, 3",
    )
    .bind(character)
    .fetch_all(&h.pool)
    .await?)
}

async fn live_items(h: &Harness) -> TestResult<i64> {
    Ok(
        sqlx::query_scalar("SELECT count(*) FROM game_item_instances WHERE lifecycle = 1")
            .fetch_one(&h.pool)
            .await?,
    )
}
