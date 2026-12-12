//! Windward entry, return, and optional survey through framed commands.
//! Only the earlier Stag stage is seeded, inside this disposable fixture.
#[path = "client_e2e/w15d.rs"]
mod client_e2e;
use std::sync::Arc;
use std::time::Duration;

use super::classic_quests_fixtures::install_positions;
use super::desert_earned_route_fixtures::walk_to;
use super::fixture::{Harness, debug, id, run};
use super::l6_paradox_native_fixtures::at;
use super::qd_world_fixtures::select_talk_capabilities;
use super::qengine_outfit_stories_fixtures::seed_quest_prerequisites;
use super::qh_authored_cases_fixtures::framed_talk;
use super::quest_world_callbacks_fixtures::{local, wire};
use super::source_world_crop::compile_regions;
use super::{AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult};
use crate::content::{NativeEntryStart, channel_content_pin::ChannelContentPin};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use crate::gameplay_transport::quest_log::{
    QuestLogContinuity, QuestLogLines, QuestLogObservation, QuestLogState,
};
use crate::map::overlay::TilePos;
use oteryn_gameplay_quests::quest::world_callbacks::{Position, Trigger};
use oteryn_gameplay_quests::quest::{loader, world_callbacks};
use oteryn_protocol_oteryn::npc_service::{CAPABILITY_NPC_SERVICE_V1, NpcIntentDisposition};
use oteryn_protocol_oteryn::quest_log::{QuestLogQuery, QuestLogView, decode_quest_log};
use oteryn_protocol_oteryn::world_object::{
    COMMAND_TYPE_USE_INTENT, UseDisposition, WorldObjectTarget, decode_use_result,
    encode_use_intent,
};
use oteryn_protocol_oteryn::world_spatial::{
    CAPABILITY_PACED_MOVEMENT_V1, COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, StepDirection,
    StepDisposition, decode_step_result_profile, encode_step_intent,
};
use oteryn_protocol_oteryn::world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES;

const APPROACH: Position = point(32428, 32490, -5);
const ENTRY: Position = point(32429, 32489, -5);
const LANDING: Position = point(32518, 32490, -1);
const INSPECT: Position = point(LANDING.x, LANDING.y - 1, LANDING.floor);
const NPC_POSITION: Position = point(32428, 32489, -5);
const WALL: Position = point(32519, 32486, -1);
const STANCE: Position = point(WALL.x, WALL.y + 1, WALL.floor);
const EXTERIOR: Position = point(32429, 32490, -5);

const INSPECTION_GUIDANCE: &str = "You check the join between the floor stones. Use the middle tile of the north wall to return. Find Onfroi by the entrance during the day and say 'windward report'.";
const NPC: &str = "oteryn:npc.onfroi_day";
const QUEST: &str = "oteryn:quest.authored.windward_survey";
const TRACK: &str = "oteryn:quest-progress/windward-survey/stage";
const STAG: &str = crate::durability::stag_beaks::STAGE;
const RESTORED: i64 = 13;
const ENTRY_KEY: &str = "oteryn:quest-callback/authored-windward-survey-entry";
const EXIT_KEY: &str = "oteryn:quest-callback/authored-windward-survey-return";

const fn point(x: u16, y: u16, floor: i8) -> Position {
    Position { x, y, floor }
}

#[test]
fn windward_survey_room_native_route_and_optional_report() -> TestResult {
    run_survey(false)
}

#[test]
fn windward_survey_room_delivers_inspection_system_chat() -> TestResult {
    run_case(SurveyCase::InspectionChat)
}

enum SurveyCase {
    Native,
    Dialogue,
    InspectionChat,
}

fn run_survey(client: bool) -> TestResult {
    run_case(if client {
        SurveyCase::Dialogue
    } else {
        SurveyCase::Native
    })
}

fn run_case(case: SurveyCase) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("windward-survey-room", move || {
        run(async move |admin| {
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
                    [
                        APPROACH,
                        ENTRY,
                        LANDING,
                        WALL,
                        STANCE,
                        EXTERIOR,
                        INSPECT,
                        NPC_POSITION,
                    ]
                    .iter()
                    .any(|pos| {
                        (pos.x, pos.y, pos.floor) == (diagnostic.x, diagnostic.y, diagnostic.floor)
                    })
                },
            )?;
            for cell in [APPROACH, ENTRY, LANDING, STANCE, EXTERIOR, INSPECT] {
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
            let journal =
                oteryn_gameplay_quests::quest::log::loader::load_embedded_quest_log(&loaded)?;
            owner.quest_log_content =
                Some(QuestLogLines::new(journal.content).ok_or("journal bounds")?);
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
            select_talk_capabilities(
                &owner,
                &mut admitted,
                &[CAPABILITY_NPC_SERVICE_V1, CAPABILITY_WORLD_SPATIAL_ENTITIES],
            )?;
            assert!(
                oteryn_gameplay_quests::quest::reward_callbacks::load()?
                    .iter()
                    .any(|reward| reward.npc == NPC && reward.carried_item.is_none())
            );
            let [npc] = install_positions(&owner, &admitted, [NPC], [NPC_POSITION]).await?;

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
            framed_talk(
                &mut owner,
                &mut admitted,
                npc,
                "windward survey",
                NpcIntentDisposition::Rejected,
                Some("I cannot start a survey for you right now."),
            )
            .await?;
            assert_eq!(survey_progress(&h, character).await?, (0, 0, 0));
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
            if matches!(case, SurveyCase::Dialogue) {
                client_e2e::exercise(&h, &owner, admitted, npc, character).await?;
                drop(owner);
                drop(authority);
                drop(seal);
                return h.cleanup().await;
            }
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
            assert_eq!(survey_progress(&h, character).await?, (0, 0, 0));
            framed_talk(
                &mut owner,
                &mut admitted,
                npc,
                "windward report",
                NpcIntentDisposition::Rejected,
                Some("I cannot file a report until you check the floor."),
            )
            .await?;
            framed_talk(
                &mut owner,
                &mut admitted,
                npc,
                "windward survey",
                NpcIntentDisposition::Ok,
                Some("Check the floor one pace north of where you enter the survey room. Meet me here during the day and say {windward report}."),
            )
            .await?;
            assert_eq!(survey_progress(&h, character).await?, (1, 1, 0));

            step(
                &mut owner,
                &mut admitted,
                StepDirection::North,
                StepDisposition::Moved,
                LANDING,
            )
            .await?;
            assert_eq!(survey_progress(&h, character).await?, (1, 1, 0));
            if matches!(case, SurveyCase::InspectionChat) {
                owner.clock_origin -= Duration::from_secs(2);
                inspect_with_client(&owner, admitted).await?;
                assert_eq!(survey_progress(&h, character).await?, (2, 2, 0));
                println!("POSTGRES_CASE_COMPLETED windward_survey_room_inspection_chat");
                drop(owner);
                drop(authority);
                drop(seal);
                return h.cleanup().await;
            }
            step(
                &mut owner,
                &mut admitted,
                StepDirection::North,
                StepDisposition::Moved,
                INSPECT,
            )
            .await?;
            assert_eq!(survey_progress(&h, character).await?, (2, 2, 0));
            let guidance = registered
                .iter()
                .find(|row| row.key == "oteryn:quest-callback/authored-windward-survey-inspect")
                .and_then(|row| row.committed_message(&[]))
                .ok_or("Windward inspection guidance")?;
            assert_eq!(guidance, INSPECTION_GUIDANCE);
            walk_to(&mut owner, &mut admitted, STANCE).await?;
            return_through_wall(&mut owner, &mut admitted).await?;
            owner.refresh_quest_session(session, false).await;
            assert_eq!(survey_progress(&h, character).await?, (2, 2, 0));
            assert_survey_journal(&owner, &admitted, false).await?;

            for disposition in [NpcIntentDisposition::Ok, NpcIntentDisposition::Rejected] {
                framed_talk(
                    &mut owner,
                    &mut admitted,
                    npc,
                    "windward report",
                    disposition,
                    None,
                )
                .await?;
                owner.refresh_quest_session(session, false).await;
                assert_eq!(survey_progress(&h, character).await?, (3, 3, 1));
            }
            assert_survey_journal(&owner, &admitted, true).await?;
            let unchanged_predecessor = saved_quest(&h, character)
                .await?
                .into_iter()
                .filter(|(_, _, row)| row["quest_key"] != QUEST && row["track_key"] != TRACK)
                .collect::<Vec<_>>();
            assert_eq!(unchanged_predecessor, before);
            assert_eq!(live_items(&h).await?, items);
            println!("POSTGRES_CASE_COMPLETED windward_survey_room");
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await?;
            Ok(())
        })
    })
}

async fn inspect_with_client(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
) -> TestResult {
    use crate::gameplay_transport::capabilities::SelectedCapabilities;
    use oteryn_protocol_oteryn::chat::{
        CAPABILITY_CHAT_SYSTEM_MESSAGE_V1, CAPABILITY_CHAT_V1, ChatLine,
    };
    use oteryn_session::SessionEvent;

    let capabilities = &[
        CAPABILITY_WORLD_SPATIAL_ENTITIES,
        CAPABILITY_CHAT_V1,
        CAPABILITY_PACED_MOVEMENT_V1,
        CAPABILITY_CHAT_SYSTEM_MESSAGE_V1,
    ];
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), capabilities)
            .ok_or("Windward movement and system chat capabilities")?;
    assert_eq!(
        admitted.continuity.selected_capabilities.as_slice(),
        capabilities
    );
    super::client_e2e_runtime::play_selected(owner, admitted, async |mut peer| {
        let step = peer.step_retrying(StepDirection::North).await?;
        assert_eq!(step.disposition, StepDisposition::Moved);
        let position = peer.world_spatial().actor_position;
        let expected = local(INSPECT);
        assert_eq!(
            (position.x, position.y, position.floor),
            (expected.x, expected.y, expected.floor)
        );

        // wait_for_events drains events queued during STEP before reading later frames.
        let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
        loop {
            let remaining = deadline
                .checked_duration_since(tokio::time::Instant::now())
                .ok_or("timed out waiting for Windward inspection system chat")?;
            for event in peer.wait_for_events(remaining).await? {
                if let SessionEvent::ChatLine(delta) = event
                    && matches!(delta.value, ChatLine::System { text } if text == INSPECTION_GUIDANCE)
                {
                    return Ok(());
                }
            }
        }
    })
    .await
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

async fn survey_progress(h: &Harness, character: &[u8]) -> TestResult<(i64, i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT coalesce((SELECT value FROM game_character_quest_tracks
                          WHERE character_id=encode($1,'hex')::uuid AND track_key=$3),0),
                count(*), count(*) FILTER (WHERE completes)
         FROM game_character_quest_receipts
         WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2",
    )
    .bind(character)
    .bind(QUEST)
    .bind(TRACK)
    .fetch_one(&h.pool)
    .await?)
}

async fn assert_survey_journal(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    completed: bool,
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("Windward admitted actor")?;
    let QuestLogObservation::Changed(source) = owner
        .observe_quest_log(actor, admitted.game_session_id, None)
        .await
    else {
        return Err("Windward quest log is unavailable".into());
    };
    let (quest_index, _) = source
        .titles()
        .into_iter()
        .find(|(_, title)| title == "Windward Survey")
        .ok_or("Windward Survey absent from journal")?;
    let mut continuity = QuestLogContinuity::FRESH;
    let line = QuestLogState::default()
        .query(
            &mut continuity,
            &QuestLogQuery::Quest { quest_index },
            QuestLogObservation::Changed(source),
        )
        .ok_or("Windward Survey line unavailable")?
        .map_err(debug)?;
    assert!(matches!(
        decode_quest_log(&line.payload).map_err(debug)?.view,
        Some(QuestLogView::Line(line)) if line.completed == completed
    ));
    Ok(())
}

async fn live_items(h: &Harness) -> TestResult<i64> {
    Ok(
        sqlx::query_scalar("SELECT count(*) FROM game_item_instances WHERE lifecycle = 1")
            .fetch_one(&h.pool)
            .await?,
    )
}
