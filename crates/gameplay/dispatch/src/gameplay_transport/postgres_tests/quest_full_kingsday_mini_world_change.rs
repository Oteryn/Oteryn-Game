//! Kingsday attendance opens the royal offer. The greeting pays its award exactly once.
use super::classic_quests_fixtures::{install_positions, talk, talk_expecting};
use super::engworldchg_journals_fixtures::{scene, step, value};
use super::fixture::{Harness, debug, id};
use super::quest_world_callbacks_fixtures::local;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority as _};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::world_callbacks::{self, Position};
use oteryn_gameplay_world_change::seasonal::at_save;
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use oteryn_protocol_oteryn::world_spatial::StepDirection;
use std::time::Instant;

#[test]
fn kingsday_active_royal_visit_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = Instant::now();
    super::kill_reward_e2e_fixtures::scenario_thread::run_async_with_stack(
        256 << 20,
        async move |admin| {
            let h =
                Harness::create_with_admission_seed(admin, "kingsday_visit", false, false).await?;
            let result = visit(&h).await;
            h.cleanup().await?;
            result?;
            eprintln!(
                "POSTGRES_CASE_COMPLETED kingsday_active_royal_visit duration={:?}",
                started.elapsed()
            );
            Ok(())
        },
    )
}

async fn visit(h: &Harness) -> TestResult {
    let journals: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/quests/world-change-journals.json"
    ))?;
    let program = journals["programs"]
        .as_array()
        .ok_or("programs")?
        .iter()
        .find(|p| p["key"] == "kingsday")
        .ok_or("Kingsday")?;
    let quest = program["quest"].as_str().ok_or("quest")?;
    let phase = program["phase_track"].as_str().ok_or("phase")?;
    let achievement = program["achievement"].as_str().ok_or("achievement")?;
    assert_eq!(achievement, "oteryn:achievement/loyal_subject");
    let reward = &program["npc_callbacks"][0];
    let king = reward["npc"].as_str().ok_or("king")?;
    let keyword = reward["keywords"][0].as_str().ok_or("claim")?;
    let placement = super::npc_placement_fixtures::published(king)?.ok_or("royal placement")?;
    let cell = &placement["cell"];
    let position = Position {
        x: serde_json::from_value(cell["x"].clone())?,
        y: serde_json::from_value(cell["y"].clone())?,
        floor: -serde_json::from_value::<i8>(cell["floor"].clone())?,
    };
    let entry = world_callbacks::load()?
        .into_iter()
        .find(|c| c.quest == quest)
        .ok_or("royal visit")?;
    assert_eq!(entry.world_change.as_deref(), Some("kingsday"));
    let world = scene(&entry, &entry, None)?;
    let visit = entry.selector.position.ok_or("visit")?;
    let origin = local(Position {
        x: visit.x + 1,
        ..visit
    });
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut deps = Dependencies::new()?;
    let wid = deps.admitted.world_id;
    let (controller, activated) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(wid, "content-1")?;
    let generation = controller.active().ok_or("generation")?;
    let native = generation.native_gameplay().ok_or("native")?;

    // world_journey_day publishes the January 1 save through the reset owner.
    let epoch = (1..1000)
        .find(|e| {
            at_save(wid.as_bytes(), *e, 1970, 1, 1)
                .iter()
                .any(|o| program["key"] == o.key)
        })
        .ok_or("festival save")?;
    let cells = world
        .movement_cells(activated.qualified_room().movement_cells())
        .map_err(debug)?;
    let room = super::rust_lottery_fixtures::bundle_action_room(
        activated.qualified_room(),
        &world,
        deps.admitted.world_id,
        &cells,
    )?;
    let bundle_frame = room.frame_binding().digest();
    let pin = ChannelContentPin::from_activation(
        deps.admitted.world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        bundle_frame,
        room.map_revision_digest(),
        (origin.x, origin.y, origin.floor),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        deps.admitted.world_id,
        deps.admitted.channel_id,
        crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        64,
        pin,
    )
    .map_err(debug)?;
    // This generic bundle view has no qualified native onDeath source room.
    runtime.use_classic_creature_deaths().map_err(debug)?;
    let reservation = runtime
        .reserve_fresh_session(deps.admitted.game_session_id)
        .map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_pinned_test_position(deps.actor, origin)
        .map_err(debug)?;
    deps.runtime = tokio::sync::Mutex::new(runtime);
    deps.combat_room = Some(room);
    let mut owner = deps.owner(h, &authority);
    owner.reset_epoch = epoch;
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    let lowered = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
        .map_err(debug)?;
    let offered =
        oteryn_gameplay_quests::quest::reward_callbacks::offered_rows(lowered.catalogue())?;
    assert!(
        offered
            .iter()
            .any(|row| row.quest == quest && reward["key"] == row.key && row.npc == king)
    );
    owner.quest_catalogue = Some(std::sync::Arc::new(lowered.catalogue().clone()));
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "fence")?
        .ok_or("fence")?;
    admitted.item_fence = Some(fence.item_fence());
    deps.bind_lease(fence.item_fence()).await?;
    admitted.runtime_actor = Some(deps.actor);
    // Admission and carried starter bag as in engworldchg_journals.rs:242-287.
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice())
            .bind(generation.identity().server_artifact_digest().as_slice())
            .bind(generation.identity().client_artifact_digest().as_slice())
            .bind(bundle_frame.as_slice()).execute(&h.pool).await?;
    super::world_journey_day::publish(h, wid, epoch).await?;
    assert!(h.root.world_change_active(wid, "kingsday").await?);
    let fresh = super::fresh_fixture::fresh::Source::new(0)?.request()?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence.item_fence(),
            generation.identity().server_artifact_digest(),
            fresh.operation(),
        )
        .await
        .map_err(debug)?;

    h.root
        .grant_starter_items(
            &authority,
            &h.node,
            &fence.item_fence(),
            &crate::gameplay_transport::item_ref_admission::NativeItemWeights(native),
            &crate::durability::starter_grant::StarterTemplate {
                definition: crate::durability::item_mint::TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: "oteryn:item.tibia.i2854".into(),
                    revision_ref: "definition-r1".into(),
                },
                ..crate::durability::starter_grant::StarterTemplate::main()
            },
        )
        .await
        .map_err(debug)?;
    owner.admit_progression_session(&mut admitted).await;
    deps.initialize(&owner).await;
    owner.admit_quest_session(&admitted).await;
    native
        .install_companion_policies(&mut *owner.runtime.lock().await)
        .map_err(debug)?;
    let mut supported = admitted
        .continuity
        .selected_capabilities
        .as_slice()
        .to_vec();
    supported.push(oteryn_protocol_oteryn::npc_service::CAPABILITY_NPC_SERVICE_V1);
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            owner.offered_capabilities(),
            &supported,
        )
        .ok_or("NPC capability selection")?;

    let [npc] = install_positions(&owner, &admitted, [king], [position]).await?;
    for (id, text) in [(100, "hi"), (101, "Salutations King")] {
        assert!(
            talk_expecting(
                &mut owner,
                &admitted,
                npc,
                id,
                text,
                NpcIntentDisposition::NoConversation
            )
            .await?
            .is_empty()
        );
    }
    assert_unawarded(h, quest, phase, 0, achievement).await?;
    step(&owner, &mut admitted, 1, StepDirection::West).await?;
    assert_eq!(
        super::l6_paradox_native_fixtures::at(&owner, &admitted).await?,
        visit
    );
    assert_unawarded(h, quest, phase, 1, achievement).await?;
    step(&owner, &mut admitted, 2, StepDirection::East).await?;
    for (id, text) in [(102, "Hello King"), (105, "Hail King!")] {
        owner.open_npc_session(admitted.game_session_id).await;
        assert_eq!(
            talk(&mut owner, &admitted, npc, id, text).await?,
            ["I greet thee, my loyal subject."]
        );
        assert_unawarded(h, quest, phase, 1, achievement).await?;
        let lines = talk(&mut owner, &admitted, npc, id + 1, "celebration").await?;
        assert!(!lines.iter().any(|line| reward["reply"][0] == *line));
        assert_unawarded(h, quest, phase, 1, achievement).await?;
    }
    // The first respectful request records attendance; asking again pays nothing more.
    let lines = talk(&mut owner, &admitted, npc, 108, keyword).await?;
    assert!(lines.iter().any(|line| reward["reply"][0] == *line));
    assert_awarded_once(h, quest, phase, achievement).await?;
    owner.open_npc_session(admitted.game_session_id).await;
    talk(&mut owner, &admitted, npc, 109, "Hail King!").await?;
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(2))
        .ok_or("clock")?;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "fence")?
        .ok_or("fence")?;
    let again = owner
        .npc_talk(
            admitted.runtime_actor.ok_or("actor")?,
            crate::gameplay_transport::connection::UseCommand {
                game_session_id: admitted.game_session_id,
                command_id: 110,
                item_fence: Some(fence.item_fence()),
            },
            oteryn_protocol_oteryn::npc_service::NpcTalkIntent {
                npc_actor: npc,
                text: keyword.into(),
            },
        )
        .await;
    assert!(
        !again.unknown,
        "the repeated greeting has a definite answer"
    );
    assert_awarded_once(h, quest, phase, achievement).await
}

async fn assert_awarded_once(
    h: &Harness,
    quest: &str,
    phase: &str,
    achievement: &str,
) -> TestResult {
    assert_eq!(value(h, phase).await?, 3);
    let counts: (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_account_achievements WHERE achievement_key=$1),
                (SELECT count(*) FROM game_character_quest_receipts WHERE quest_key=$2 AND completes)",
    )
    .bind(achievement)
    .bind(quest)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(counts, (1, 1), "one Loyal Subject and one completion");
    Ok(())
}

async fn assert_unawarded(
    h: &Harness,
    quest: &str,
    phase: &str,
    expected_phase: i64,
    achievement: &str,
) -> TestResult {
    assert_eq!(value(h, phase).await?, expected_phase);
    let granted: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_account_achievements WHERE achievement_key=$1)
             OR EXISTS(SELECT 1 FROM game_character_quest_receipts WHERE quest_key=$2 AND completes)",
    )
    .bind(achievement)
    .bind(quest)
    .fetch_one(&h.pool)
    .await?;
    assert!(!granted, "no Loyal Subject or personal completion binding");
    Ok(())
}
