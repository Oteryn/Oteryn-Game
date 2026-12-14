//! Neris Vale's published Quarry Survey dialogue through framed NPC_TALK.
use super::classic_quests_fixtures::install_positions;
use super::fixture::{Harness, debug, id, run};
use super::qh_authored_cases_fixtures::framed_talk;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::{NativeEntryStart, channel_content_pin::ChannelContentPin};
use crate::foundation::{GameSessionId, MovementLocalPosition, WorldId};
use crate::gameplay_transport::connection::FirstEntryOutcome;
use crate::map::overlay::TilePos;
use oteryn_gameplay_quests::quest::{
    authored_bindings::native_dialogue_npcs,
    loader::load_embedded_quest_state,
    reward_callbacks,
    world_callbacks::{self, Position},
};
use oteryn_protocol_oteryn::npc_service::{
    CAPABILITY_NPC_SERVICE_V1, COMMAND_TYPE_NPC_TALK_INTENT, NpcIntentDisposition,
};
use oteryn_protocol_oteryn::world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES;
use std::sync::Arc;

const NPC: &str = "oteryn:npc.neris_vale";
const QUEST: &str = "oteryn:quest.authored.quarry_survey";
const TRACK: &str = "oteryn:quest-progress/quarry-survey/stage";
const ACCEPT: &str = "oteryn:quest-reward/quarry-survey/accept";
const REPORT: &str = "oteryn:quest-reward/quarry-survey/report";
const INSPECT: &str = "oteryn:quest-callback/authored-quarry-survey/inspect";
const START: TilePos = TilePos {
    x: 32402,
    y: 31053,
    floor: -7,
};

#[test]
fn quarry_survey_neris_talk_completes_once_without_rewards_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("quarry-survey-npc", || {
        run(async |admin| {
            let h = Harness::create_with_admission_seed(admin, "quarry_survey_npc", false, false)
                .await?;
            let result = exercise(&h).await;
            h.cleanup().await?;
            result
        })
    })?;
    println!("POSTGRES_CASE_COMPLETED quarry_survey_neris_talk_completes_once_without_rewards");
    Ok(())
}

async fn exercise(h: &Harness) -> TestResult {
    let fresh = prepare_current_session(h).await?;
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
    let world = super::source_world_crop::compiled_region(
        TilePos {
            x: 32402,
            y: 31051,
            ..START
        },
        TilePos {
            x: 32404,
            y: 31054,
            ..START
        },
        START,
        native,
    )?;
    let cells = world
        .movement_cells(activated.qualified_room().movement_cells())
        .map_err(debug)?;
    let frame = activated.frame_binding().digest();
    let identity = generation.identity();
    let start = MovementLocalPosition {
        x: i32::from(START.x),
        y: i32::from(START.y),
        floor: -i16::from(START.floor),
    };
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
        .ok_or("Neris World room")?;
    let deps = Dependencies::with_content(
        pin,
        room,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;
    let published = super::npc_placement_fixtures::published(NPC)?.ok_or("published Neris Vale")?;
    let cell = &published["cell"];
    let neris = Position {
        x: u16::try_from(cell["x"].as_u64().ok_or("Neris x")?)?,
        y: u16::try_from(cell["y"].as_u64().ok_or("Neris y")?)?,
        floor: -i8::try_from(cell["floor"].as_u64().ok_or("Neris floor")?)?,
    };
    deps.runtime
        .lock()
        .await
        .initialize_pinned_test_position(deps.actor, start)
        .map_err(debug)?;

    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    let lowered = load_embedded_quest_state("content-1").map_err(debug)?;
    let catalogue = lowered.catalogue();
    let callbacks = reward_callbacks::load_for(catalogue)?;
    let accept = callbacks
        .iter()
        .find(|row| row.key == ACCEPT)
        .ok_or("Quarry acceptance")?;
    let report = callbacks
        .iter()
        .find(|row| row.key == REPORT)
        .ok_or("Quarry report")?;
    let [accepted] = accept.reply.as_slice() else {
        return Err("expected one Quarry acceptance line".into());
    };
    let [duplicate] = accept.failure_reply.as_slice() else {
        return Err("expected one Quarry duplicate acceptance line".into());
    };
    let [reported] = report.reply.as_slice() else {
        return Err("expected one Quarry report line".into());
    };
    let [premature] = report.failure_reply.as_slice() else {
        return Err("expected one Quarry early report line".into());
    };
    let world = world_callbacks::load_for(catalogue)?;
    let inspect = world
        .iter()
        .find(|row| row.key == INSPECT)
        .ok_or("Quarry inspection")?;
    let [storage] = inspect.storage.as_slice() else {
        return Err("expected one Quarry inspection stage track".into());
    };
    assert!(inspect.requires_world_admission);
    assert_eq!(storage.track, TRACK);
    assert_eq!((storage.minimum, storage.maximum, storage.set), (1, 1, 2));
    owner.quest_catalogue = Some(Arc::new(catalogue.clone()));

    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let session = admitted.game_session_id;
    let fence = super::death_ml_loss_composed_fixtures::current_fence(&owner, session).await?;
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
    assert!(native_dialogue_npcs()?.iter().any(|key| key == NPC));
    let [npc] = install_positions(&owner, &admitted, [NPC], [neris]).await?;
    super::qd_world_fixtures::select_talk_capabilities(
        &owner,
        &mut admitted,
        &[CAPABILITY_NPC_SERVICE_V1, CAPABILITY_WORLD_SPATIAL_ENTITIES],
    )?;
    assert!(
        admitted
            .continuity
            .selected_capabilities
            .command_selected(COMMAND_TYPE_NPC_TALK_INTENT),
        "the pinned World room must negotiate NPC_SERVICE_V1"
    );

    let character = fence.character_id.as_bytes().as_slice();
    assert_eq!(progress(h, character).await?, (0, 0, 0));
    let items_before = item_state(h).await?;
    let accept_command = admitted.continuity.next_command_id + 1; // Greeting precedes TALK.
    for (keyword, disposition, line, expected) in [
        (
            "quarry survey",
            NpcIntentDisposition::Ok,
            accepted,
            (1, 1, 0),
        ),
        (
            "quarry survey",
            NpcIntentDisposition::Rejected,
            duplicate,
            (1, 1, 0),
        ),
        (
            "quarry report",
            NpcIntentDisposition::Rejected,
            premature,
            (1, 1, 0),
        ),
    ] {
        framed_talk(
            &mut owner,
            &mut admitted,
            npc,
            keyword,
            disposition,
            Some(line),
        )
        .await?;
        assert_eq!(progress(h, character).await?, expected, "{keyword}");
    }

    // The movement case exercises the admitted inspection STEP. Seed its resulting
    // stage here while keeping Neris's actual acceptance receipt and quest state.
    seed_inspected_stage(h, character, session, accept_command).await?;
    owner.refresh_quest_session(session, false).await;
    assert_eq!(progress(h, character).await?, (2, 1, 0));

    let report_command = admitted.continuity.next_command_id + 1; // Greeting precedes each TALK.
    framed_talk(
        &mut owner,
        &mut admitted,
        npc,
        "quarry report",
        NpcIntentDisposition::Ok,
        Some(reported),
    )
    .await?;
    assert_eq!(progress(h, character).await?, (3, 2, 1));
    framed_talk(
        &mut owner,
        &mut admitted,
        npc,
        "quarry report",
        NpcIntentDisposition::Rejected,
        Some(premature),
    )
    .await?;
    assert_eq!(progress(h, character).await?, (3, 2, 1));

    let terminal: bool = sqlx::query_scalar(
        "SELECT EXISTS (
           SELECT 1 FROM game_character_quest_receipts r
           JOIN game_character_quest_states s USING (character_id,quest_key)
           WHERE r.character_id=encode($1,'hex')::uuid AND r.quest_key=$2
             AND r.transition_key=$3 AND r.completes
             AND r.cause_kind='command' AND r.cause_id=encode($4,'hex')::uuid
             AND r.cause_ordinal=$5::text::numeric
             AND r.track_keys=ARRAY[$6::text] AND r.values_before=ARRAY[2::bigint]
             AND r.values_after=ARRAY[3::bigint]
             AND s.completed_character_revision=r.committed_character_revision
         )",
    )
    .bind(character)
    .bind(QUEST)
    .bind(REPORT)
    .bind(session.as_bytes().as_slice())
    .bind(report_command.to_string())
    .bind(TRACK)
    .fetch_one(&h.pool)
    .await?;
    assert!(
        terminal,
        "Neris's report command must own the terminal receipt"
    );

    let reward_writes: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_quest_reward_sources
         WHERE character_id=encode($1,'hex')::uuid AND transition_key IN ($2,$3)
           AND (mint_transaction_id IS NOT NULL OR cardinality(grant_keys)>0
                OR plan->>'give' IS NOT NULL OR plan->>'experience' IS NOT NULL
                OR plan->>'fee' IS NOT NULL OR plan->'take'<>'[]'::jsonb)",
    )
    .bind(character)
    .bind(ACCEPT)
    .bind(REPORT)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(reward_writes, 0);
    assert_eq!(item_state(h).await?, items_before);
    Ok(())
}

async fn seed_inspected_stage(
    h: &Harness,
    character: &[u8],
    session: GameSessionId,
    accept_command: u64,
) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let changed = sqlx::query(
        "UPDATE game_character_quest_tracks t SET value=2
           FROM game_character_roots root
           JOIN game_character_quest_receipts r
             ON r.character_id=root.character_id
            AND r.committed_character_revision=root.character_revision
           JOIN game_character_quest_states s
             ON s.character_id=r.character_id AND s.quest_key=r.quest_key
            AND s.committed_character_revision=r.committed_character_revision
          WHERE t.character_id=encode($1,'hex')::uuid AND t.character_id=r.character_id
            AND t.quest_key=$2 AND t.quest_key=r.quest_key AND t.track_key=$3 AND t.value=1
            AND t.committed_character_revision=r.committed_character_revision
            AND s.completed_character_revision IS NULL
            AND r.transition_key=$4 AND r.cause_kind='command'
            AND r.cause_id=encode($5,'hex')::uuid AND r.cause_ordinal=$6::text::numeric
            AND r.track_keys=ARRAY[$3::text] AND r.values_before=ARRAY[0::bigint]
            AND r.values_after=ARRAY[1::bigint] AND NOT r.completes",
    )
    .bind(character)
    .bind(QUEST)
    .bind(TRACK)
    .bind(ACCEPT)
    .bind(session.as_bytes().as_slice())
    .bind(accept_command.to_string())
    .execute(&mut *tx)
    .await?;
    assert_eq!(
        changed.rows_affected(),
        1,
        "seed stage after Neris's acceptance"
    );
    tx.commit().await?;
    Ok(())
}

async fn progress(h: &Harness, character: &[u8]) -> TestResult<(i64, i64, i64)> {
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

// The harness owns a fresh database with no other gameplay writers.
async fn item_state(h: &Harness) -> TestResult<(i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT count(*), coalesce(sum(quantity::bigint),0)::bigint FROM game_item_instances",
    )
    .fetch_one(&h.pool)
    .await?)
}
