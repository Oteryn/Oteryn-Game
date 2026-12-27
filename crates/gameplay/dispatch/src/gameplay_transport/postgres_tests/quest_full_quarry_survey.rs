//! One player walks from Neris to the fresh spoil and back without seeding progress.
use super::classic_quests_fixtures::install_positions;
use super::fixture::{Harness, debug, id, run};
use super::l6_paradox_native_fixtures::at;
use super::qh_authored_cases_fixtures::framed_talk;
use super::quest_world_callbacks_fixtures::{local, wire};
use super::{AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult};
use crate::content::{NativeEntryStart, channel_content_pin::ChannelContentPin};
use crate::foundation::WorldId;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use crate::map::overlay::TilePos;
use oteryn_gameplay_quests::quest::{
    loader, reward_callbacks,
    world_callbacks::{self, Position},
};
use oteryn_protocol_oteryn::npc_service::{CAPABILITY_NPC_SERVICE_V1, NpcIntentDisposition};
use oteryn_protocol_oteryn::world_spatial::StepDirection::{East, North, West};
use oteryn_protocol_oteryn::world_spatial::{
    CAPABILITY_PACED_MOVEMENT_V1, COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, StepDirection,
    StepDirection::South, StepDisposition, decode_step_result_profile, encode_step_intent,
};
use oteryn_protocol_oteryn::world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES;
use std::sync::Arc;

const NAME: &str = "quarry_survey_full_journey";

fn tile(position: Position) -> TilePos {
    TilePos {
        x: position.x,
        y: position.y,
        floor: position.floor,
    }
}

#[test]
fn quarry_survey_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = std::time::Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(NAME, 256 << 20, || {
            run(async |admin| {
                let h = Harness::create_with_admission_seed(admin, "quarry_survey", false, false)
                    .await?;
                let result = exercise(&h).await;
                h.cleanup().await?;
                result
            })
        });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn exercise(h: &Harness) -> TestResult {
    let fresh = super::prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world_id = WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, activated) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("active generation")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;

    let lowered = loader::load_embedded_quest_state("content-1").map_err(debug)?;
    let catalogue = lowered.catalogue();
    let journal: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/quests/journals/r4_quarry_survey.json"
    )))?;
    let quest = journal["journals"][0]["key"].as_str().ok_or("quest key")?;
    let track = journal["journals"][0]["start"]["track"]
        .as_str()
        .ok_or("stage track")?;
    let rewards = reward_callbacks::load_for(catalogue)?;
    let accept = rewards
        .iter()
        .find(|r| r.quest == quest && !r.completes)
        .ok_or("accept")?;
    let report = rewards
        .iter()
        .find(|r| r.quest == quest && r.completes)
        .ok_or("report")?;
    assert_eq!(accept.npc, report.npc);
    for row in [accept, report] {
        assert!(row.take.is_empty() && row.give.is_none() && row.fee.is_none());
        assert!(
            row.outfit.is_none()
                && row.outfits.is_empty()
                && row.achievement.is_none()
                && row.experience.is_none()
        );
    }
    let callbacks = world_callbacks::load_for(catalogue)?;
    let entry = callbacks
        .iter()
        .find(|r| r.quest == quest && r.teleport.is_some())
        .ok_or("entry")?;
    let landing = entry.teleport.ok_or("quarry landing")?;
    let gate = entry.selector.position.ok_or("gate")?;
    let inspect = callbacks
        .iter()
        .find(|r| r.quest == quest && r.requires_world_admission)
        .and_then(|r| r.selector.position)
        .ok_or("inspection")?;
    let published =
        super::npc_placement_fixtures::published(&accept.npc)?.ok_or("published Neris Vale")?;
    let cell = &published["cell"];
    let neris = Position {
        x: u16::try_from(cell["x"].as_u64().ok_or("Neris x")?)?,
        y: u16::try_from(cell["y"].as_u64().ok_or("Neris y")?)?,
        floor: -i8::try_from(cell["floor"].as_u64().ok_or("Neris floor")?)?,
    };

    // Start in speaking range, one step east of the southwest portal.
    let approach = Position {
        x: neris.x - 1,
        y: neris.y + 2,
        ..neris
    };
    let world = super::source_world_crop::compiled_regions(
        TilePos {
            x: approach.x - 1,
            y: inspect.y - 1,
            floor: landing.floor,
        },
        TilePos {
            x: inspect.x,
            y: approach.y,
            floor: approach.floor,
        },
        tile(approach),
        native,
    )?;
    let cells = world
        .movement_cells(activated.qualified_room().movement_cells())
        .map_err(debug)?;
    let frame = activated.frame_binding().digest();
    let identity = generation.identity();
    let start = local(approach);
    let pin = ChannelContentPin::from_activation(
        world_id,
        1,
        identity.server_artifact_digest(),
        identity.client_artifact_digest(),
        frame,
        world.map_revision_digest(),
        (start.x, start.y, start.floor),
    );
    let room = activated
        .qualified_room()
        .bundle_view(
            cells,
            frame,
            world.map_revision_digest(),
            NativeEntryStart {
                x: start.x,
                y: start.y,
                floor: start.floor,
            },
        )
        .ok_or("Quarry Survey bundle room")?;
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

    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);

    owner.quest_catalogue = Some(Arc::new(catalogue.clone()));
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let session = admitted.game_session_id;
    let fence = owner
        .current_quest_fence_durable(session)
        .await
        .map_err(debug)?
        .ok_or("current fence")?;

    deps.bind_lease(fence.item_fence()).await?;
    admitted.item_fence = Some(fence.item_fence());
    sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
        .bind(admitted.world_id.as_bytes().as_slice()).bind(admitted.channel_id.as_bytes().as_slice())
        .execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)")
        .bind(admitted.world_id.as_bytes().as_slice()).bind(admitted.channel_id.as_bytes().as_slice())
        .bind(identity.server_artifact_digest().as_slice()).bind(identity.client_artifact_digest().as_slice())
        .bind(frame.as_slice()).execute(&h.pool).await?;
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
    owner.admit_progression_session(&mut admitted).await;
    deps.initialize(&owner).await;
    owner.admit_quest_session(&admitted).await;
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        owner.offered_capabilities(),
        &[4, 6, 11, CAPABILITY_PACED_MOVEMENT_V1, 15, 18],
    )
    .ok_or("Quarry Survey STEP capabilities")?;

    let [npc] = install_positions(&owner, &admitted, [accept.npc.as_str()], [neris]).await?;
    super::qd_world_fixtures::select_talk_capabilities(
        &owner,
        &mut admitted,
        &[CAPABILITY_NPC_SERVICE_V1, CAPABILITY_WORLD_SPATIAL_ENTITIES],
    )?;
    let character = fence.character_id.as_bytes().as_slice();
    let progress = || progress(h, character, quest, track);
    let items_before = item_state(h).await?;
    assert_eq!(progress().await?, (0, 0, 0));
    for (row, disposition, reply) in [
        (accept, NpcIntentDisposition::Ok, &accept.reply),
        (
            report,
            NpcIntentDisposition::Rejected,
            &report.failure_reply,
        ),
    ] {
        framed_talk(
            &mut owner,
            &mut admitted,
            npc,
            &row.keywords[0],
            disposition,
            Some(&reply[0]),
        )
        .await?;
        assert_eq!(progress().await?, (1, 1, 0));
    }

    // Warrens portal, south stairs, then west and north through the read-only gate.
    walk(
        &mut owner,
        &mut admitted,
        &[
            (West, 1),
            (South, 7),
            (East, 1),
            (North, 1),
            (West, 1),
            (North, 1),
        ],
    )
    .await?;
    assert_eq!(at(&owner, &admitted).await?, landing);
    assert_eq!(progress().await?, (1, 1, 0));
    walk(
        &mut owner,
        &mut admitted,
        &[(North, 2), (East, 9), (North, 1)],
    )
    .await?;
    assert_eq!(at(&owner, &admitted).await?, inspect);
    assert_eq!(progress().await?, (2, 2, 0));

    // Retrace the inspection path and take the native exit two south of the landing.
    walk(
        &mut owner,
        &mut admitted,
        &[(South, 1), (West, 9), (South, 4)],
    )
    .await?;
    assert_eq!(
        at(&owner, &admitted).await?,
        Position {
            y: gate.y - 1,
            ..gate
        }
    );
    walk(
        &mut owner,
        &mut admitted,
        &[
            (South, 2),
            (East, 1),
            (South, 1),
            (West, 1),
            (North, 7),
            (West, 2),
        ],
    )
    .await?;
    assert_eq!(at(&owner, &admitted).await?, approach);
    assert_eq!(progress().await?, (2, 2, 0));
    for (disposition, reply) in [
        (NpcIntentDisposition::Ok, &report.reply),
        (NpcIntentDisposition::Rejected, &report.failure_reply),
    ] {
        framed_talk(
            &mut owner,
            &mut admitted,
            npc,
            &report.keywords[0],
            disposition,
            Some(&reply[0]),
        )
        .await?;
        assert_eq!(progress().await?, (3, 3, 1));
    }
    let reward_writes: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_quest_reward_sources
         WHERE character_id=encode($1,'hex')::uuid AND transition_key IN ($2,$3)
           AND (mint_transaction_id IS NOT NULL OR cardinality(grant_keys)>0
                OR plan->>'give' IS NOT NULL OR plan->>'experience' IS NOT NULL
                OR plan->>'fee' IS NOT NULL OR plan->'take'<>'[]'::jsonb)",
    )
    .bind(character)
    .bind(&accept.key)
    .bind(&report.key)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(reward_writes, 0);
    assert_eq!(item_state(h).await?, items_before);
    Ok(())
}

async fn walk(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    legs: &[(StepDirection, u8)],
) -> TestResult {
    for &(direction, count) in legs {
        for _ in 0..count {
            step(owner, admitted, direction).await?;
        }
    }
    Ok(())
}

async fn step(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    direction: StepDirection,
) -> TestResult {
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(2))
        .ok_or("STEP clock")?;
    let command = admitted.continuity.next_command_id;
    let reply = wire(
        owner,
        admitted,
        command,
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
        encode_step_intent(direction),
    )
    .await?;
    assert_eq!(
        decode_step_result_profile(&reply, true, false)
            .map_err(debug)?
            .disposition,
        StepDisposition::Moved,
        "Quarry Survey STEP {direction:?}"
    );
    Ok(())
}

async fn progress(
    h: &Harness,
    character: &[u8],
    quest: &str,
    track: &str,
) -> TestResult<(i64, i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT coalesce((SELECT value FROM game_character_quest_tracks
                         WHERE character_id=encode($1,'hex')::uuid AND track_key=$3),0),
                count(*), count(*) FILTER (WHERE completes AND EXISTS (
                    SELECT 1 FROM game_character_quest_states s
                    WHERE s.character_id=r.character_id AND s.quest_key=r.quest_key
                      AND s.completed_character_revision=r.committed_character_revision))
         FROM game_character_quest_receipts r
         WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2",
    )
    .bind(character)
    .bind(quest)
    .bind(track)
    .fetch_one(&h.pool)
    .await?)
}

// The harness owns a fresh database with no other gameplay writers.
async fn item_state(h: &Harness) -> TestResult<(i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT count(*), coalesce(sum(quantity::bigint),0)::bigint FROM game_item_instances",
    )
    .fetch_one(&h.pool)
    .await?)
}
