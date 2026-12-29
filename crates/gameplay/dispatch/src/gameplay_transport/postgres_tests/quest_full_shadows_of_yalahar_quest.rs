//! Fandom 1106237, missions 1–4 via Black Bert's supplies and the mission 5 assignment.
//! Only the earlier In Service prerequisite is prepared by a fixture transition.
use super::fixture::{Harness, debug, id, run};
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult, prepare_current_session,
};
use crate::durability::quest_state::{QuestCause, QuestTransitionOutcome, QuestTransitionRequest};
use crate::foundation::{CommandId, CommandRef, WorldId};
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use oteryn_gameplay_quests::quest::loader::load_embedded_quest_state;
use oteryn_gameplay_quests::quest::npc_rules::{NpcRuleCatalog, NpcRuleEffect};
use oteryn_gameplay_quests::quest::{
    QuestComparison, QuestEffect, QuestEffectKind, QuestTransition,
};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use std::sync::Arc;

use oteryn_gameplay_quests::quest::reward_callbacks::{self, RewardCallback};

#[test]
fn telas_errand_through_six_golem_parts() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = std::time::Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "shadows_slice",
        256 << 20,
        || {
            run(async |admin| {
                let h = Harness::create_with_admission_seed(admin, "shadows_slice", true, false)
                    .await?;
                let result = journey(&h).await;
                h.cleanup().await?;
                result
            })
        },
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED shadows_slice duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn journey(h: &Harness) -> TestResult {
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, activated) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(world, "content-1")?;
    let generation = controller.active().ok_or("active generation")?;
    let native = generation.native_gameplay().ok_or("native profiles")?;

    let source = super::qc_pinned_world::world_near(native, &[])?;
    let (pin, room) = {
        let start = source.start();
        let start = crate::content::NativeEntryStart {
            x: i32::from(start.x),
            y: i32::from(start.y),
            floor: -i16::from(start.floor),
        };
        let frame = source.frame_binding_digest(world);
        let map = source.map_revision_digest();
        let cells = source
            .movement_cells(activated.qualified_room().movement_cells())
            .map_err(debug)?;
        let room = activated
            .qualified_room()
            .bundle_view(cells, frame, map, start)
            .ok_or("bundle room")?;
        let pin = crate::content::channel_content_pin::ChannelContentPin::from_activation(
            world,
            1,
            generation.identity().server_artifact_digest(),
            generation.identity().client_artifact_digest(),
            frame,
            map,
            (start.x, start.y, start.floor),
        );
        sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice())
            .bind(generation.identity().server_artifact_digest().as_slice())
            .bind(generation.identity().client_artifact_digest().as_slice())
            .bind(frame.as_slice()).execute(&h.pool).await?;
        (pin, room)
    };
    let mut deps = Dependencies::with_content_and_capacity(
        pin,
        room,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
        16,
    )?;

    deps.combat_room = Some(deps.room.clone());
    deps.runtime
        .lock()
        .await
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.quest_catalogue = Some(Arc::new(
        load_embedded_quest_state("content-1")
            .map_err(debug)?
            .catalogue()
            .clone(),
    ));
    let mut admitted = deps.admitted;

    let catalogue = owner.quest_catalogue.as_ref().ok_or("catalogue")?;
    let rows = reward_callbacks::load_for(catalogue)?;
    let callback = |suffix: &str| {
        rows.iter()
            .find(|r| r.key == format!("oteryn:quest-reward/shadows-of-yalahar/{suffix}"))
            .ok_or("missing Shadows callback")
    };
    let entry = callback("errand-start")?;
    let report = callback("errand-report")?;
    let notes = [
        "notes-milos",
        "notes-scutty",
        "notes-boveas",
        "notes-dreadeye",
        "notes-cerdras",
    ]
    .map(callback);
    let [m, s, b, d, c] = notes;
    let notes = [m?, s?, b?, d?, c?];
    let prerequisite = &entry.requires[0];
    let earlier = catalogue
        .track(&prerequisite.track)
        .ok_or("earlier quest")?
        .quest
        .clone();
    admitted.first_entry = super::FirstEntryOutcome::Positioned;
    level(h, i64::from(entry.minimum_level.ok_or("level gate")?)).await?;
    super::qengine_outfit_stories_fixtures::seed_production_progression_context(
        h,
        &owner,
        admitted.game_session_id,
    )
    .await?;
    owner.admit_progression_session(&mut admitted).await;
    deps.initialize(&owner).await;
    owner.admit_premium(id(40), admitted.game_session_id);
    owner
        .refresh_quest_session(admitted.game_session_id, true)
        .await;

    // Place the six catalogue NPCs within speaking range in the pinned room.
    let [telas, researchers @ ..] = super::classic_quests_fixtures::install_with_offsets(
        &owner,
        &admitted,
        [
            &entry.npc,
            &notes[0].npc,
            &notes[1].npc,
            &notes[2].npc,
            &notes[3].npc,
            &notes[4].npc,
        ],
        Some([(1, 1), (2, 1), (1, 2), (2, 2), (0, 2), (2, 0)]),
    )
    .await?;
    super::qd_world_fixtures::select_talk_capabilities(&owner, &mut admitted, &[3, 6, 25])?;
    let mut command = 1000;
    let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
    h.root
        .latch_premium_activation(
            &activation.activation_id,
            activation.switch_over_us,
            activation.switch_over_us + 60_000_000,
        )
        .await
        .map_err(debug)?;
    let premium = SpellPremiumCoordinator::new(
        consumer,
        Some(clock),
        Some(activation),
        Some(h.root.clone()),
    );

    owner.premium_coordinator = Some(&premium);
    let mission = &report.storage[0].track;
    converse(&mut owner, &mut admitted, telas, &mut command, "mission").await?;
    assert_eq!(progress(h, mission).await?, 0, "In Service M03 required");
    start_prerequisite(
        &mut owner,
        &admitted,
        earlier,
        &prerequisite.track,
        prerequisite.minimum,
    )
    .await?;
    converse(&mut owner, &mut admitted, telas, &mut command, "mission").await?;
    check_stage(h, entry).await?;
    for (npc, note) in researchers.into_iter().zip(notes) {
        converse(
            &mut owner,
            &mut admitted,
            npc,
            &mut command,
            "research notes",
        )
        .await?;
        check_stage(h, note).await?;
    }
    converse(&mut owner, &mut admitted, telas, &mut command, "mission").await?;
    check_stage(h, report).await?;

    let mut supplies = Vec::new();
    for step in ["m02-finish", "m03-finish"] {
        let item = &callback(step)?.take[0];
        supplies.push((item.item.as_str(), i64::from(item.count)));
    }
    super::item_look_fixtures::seed_main_backpack(h, &supplies).await?;
    for step in [
        "m02-start",
        "m02-finish",
        "m03-start",
        "m03-finish",
        "m04-start",
    ] {
        let row = callback(step)?;
        for item in &row.take {
            assert_eq!(quantity(h, &item.item).await?, i64::from(item.count));
        }
        converse(&mut owner, &mut admitted, telas, &mut command, "mission").await?;
        check_stage(h, row).await?;
        for item in &row.take {
            assert_eq!(quantity(h, &item.item).await?, 0);
        }
    }
    let tool = callback("m04-start")?.give.as_ref().ok_or("tool issue")?;
    let finish = callback("m04-finish")?;
    let parts = &finish.take[0];
    assert_eq!(quantity(h, &tool.item).await?, i64::from(tool.count));
    converse(&mut owner, &mut admitted, telas, &mut command, "mission").await?;
    check_stage(h, callback("m04-start")?).await?;
    assert_eq!(
        quantity(h, &tool.item).await?,
        i64::from(tool.count),
        "no second tool"
    );
    salvage(
        h,
        &mut owner,
        &mut admitted,
        callback("m04-disassemble")?,
        finish,
    )
    .await?;
    converse(&mut owner, &mut admitted, telas, &mut command, "mission").await?;
    check_stage(h, finish).await?;
    assert_eq!(quantity(h, &parts.item).await?, 0);
    assert_eq!(quantity(h, &tool.item).await?, i64::from(tool.count));
    let programme = NpcRuleCatalog::runtime()
        .map_err(debug)?
        .program(&entry.quest)
        .ok_or("Telas programme")?;
    let assignment = programme
        .document
        .rules
        .iter()
        .find(|rule| rule.key.ends_with("/m05-start"))
        .ok_or("charge assignment")?;
    let [
        NpcRuleEffect::Set {
            track: mission,
            value: active,
        },
        NpcRuleEffect::Set {
            track: door,
            value: open,
        },
    ] = assignment.effects.as_slice()
    else {
        return Err("expected mission and door assignments".into());
    };
    // Ask again without a charge. Neither the mission nor the door should advance.
    for _ in 0..2 {
        converse(&mut owner, &mut admitted, telas, &mut command, "mission").await?;
        assert_eq!(progress(h, mission).await?, *active);
        assert_eq!(progress(h, door).await?, *open);
    }
    eprintln!(
        "SHADOWS_POSTGRES verified notes, core, crystals, disassembler, six recovered parts and charge assignment"
    );
    Ok(())
}

async fn check_stage(h: &Harness, row: &RewardCallback) -> TestResult {
    for write in &row.storage {
        assert_eq!(
            progress(h, &write.track).await?,
            write.set,
            "{} {}",
            row.key,
            write.track
        );
    }
    Ok(())
}

async fn quantity(h: &Harness, item: &str) -> TestResult<i64> {
    Ok(sqlx::query_scalar("SELECT coalesce(sum(quantity),0)::bigint FROM game_item_instances WHERE definition_production_key=$1 AND lifecycle=1").bind(item).fetch_one(&h.pool).await?)
}

async fn converse(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    npc: EntityRef,
    command: &mut u64,
    keyword: &str,
) -> TestResult {
    super::classic_quests_fixtures::talk(owner, admitted, npc, *command, "hi").await?;
    super::qengine_rewards_fixtures::talk(owner, admitted, npc, *command + 1, keyword).await?;
    super::classic_quests_fixtures::talk(owner, admitted, npc, *command + 2, "bye").await?;
    *command += 3;
    Ok(())
}

async fn progress(h: &Harness, track: &str) -> TestResult<i64> {
    Ok(sqlx::query_scalar("SELECT coalesce((SELECT value FROM game_character_quest_tracks WHERE character_id=encode($1,'hex')::uuid AND track_key=$2),0)")
        .bind(id(41).as_slice()).bind(track).fetch_one(&h.pool).await?)
}

async fn level(h: &Harness, level: i64) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    let updated = sqlx::query("UPDATE game_character_progression_state SET level=$1 WHERE character_id=encode($2,'hex')::uuid")
        .bind(level).bind(id(41).as_slice()).execute(&mut *tx).await?;
    assert_eq!(updated.rows_affected(), 1);
    tx.commit().await?;
    Ok(())
}

async fn start_prerequisite(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    earlier: String,
    track: &str,
    required: i64,
) -> TestResult {
    let key = "oteryn:quest-transition/fixture/shadows-in-service-mission-three";
    let catalogue = owner.quest_catalogue.as_ref().ok_or("quest catalogue")?;
    let fixture = Arc::new(
        catalogue
            .with_fixture_transition(QuestTransition {
                key: key.into(),
                quest: earlier,
                effects: vec![QuestEffect {
                    track: track.into(),
                    from: QuestComparison::Eq(0),
                    effect: QuestEffectKind::Set(required),
                }],
                completes: false,
                experience: None,
                world_change: None,
            })
            .map_err(debug)?,
    );
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("fence")?;
    let result = owner
        .revision_sequencer
        .acquire(fence.character_id)
        .await
        .commit_quest_transition(
            owner.root,
            owner.character,
            owner.holder,
            fence,
            QuestTransitionRequest {
                transition_key: key.into(),
                cause: QuestCause::Command(CommandRef::new(
                    admitted.game_session_id,
                    CommandId::new(900).map_err(debug)?,
                )),
            },
            fixture,
        )
        .await
        .map_err(debug)?;
    assert!(matches!(result, QuestTransitionOutcome::Committed(_)));
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    Ok(())
}

async fn salvage(
    h: &Harness,
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    rule: &RewardCallback,
    finish: &RewardCallback,
) -> TestResult {
    use crate::gameplay_transport::{connection::UseCommand, item_view::ItemKey};
    use oteryn_gameplay_quests::quest::world_callbacks::Position;
    use oteryn_protocol_oteryn::world_object::{
        MapUseTarget, UseDisposition, UseIntent, UseTarget,
    };
    use std::num::NonZeroU64;

    let part = &finish.take[0];
    let corpse_target = rule.corpse_target.as_ref().ok_or("corpse rule")?;
    let tool = rule.carried_item.as_deref().ok_or("disassembler")?;
    let race = rule.creature_target.as_deref().ok_or("corpse race")?;
    let tool_id: sqlx::types::Uuid = sqlx::query_scalar(
        "SELECT item_instance_id FROM game_item_instances WHERE definition_production_key=$1 AND lifecycle=1",
    ).bind(tool).fetch_one(&h.pool).await?;

    super::questpc7_native_deaths_fixtures::prepare_native_hunter(owner, admitted).await?;
    let actor = admitted.runtime_actor.ok_or("player")?;
    let at = owner
        .runtime
        .lock()
        .await
        .read_actor_position(actor)
        .map_err(debug)?
        .position();
    let target = Position {
        x: at.x.try_into()?,
        y: (at.y + 1).try_into()?,
        floor: -i8::try_from(at.floor)?,
    };

    for index in 0..u64::from(part.count) {
        super::questpc7_goblin_fixtures::stalker_death(owner, admitted, race, target, 7800 + index)
            .await?;
    }
    let original = format!("oteryn:item.tibia.i{}", corpse_target.appearance);
    let bodies: Vec<(sqlx::types::Uuid, i64)> = sqlx::query_as(
        "SELECT p.item_instance_id,p.duration_millis FROM game_spell_field_temporal_schedules p
         JOIN game_corpse_source_races source USING(item_instance_id)
         WHERE source.race_key=$1 AND p.source_stage=1 AND p.target_production_key=$2",
    )
    .bind(race)
    .bind(&original)
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(bodies.len(), usize::from(part.count));
    for &(body, duration) in &bodies {
        super::corpse_decay_fixtures::set_corpse_age(h, *body.as_bytes(), duration).await?;
    }
    owner.drain_source_item_deadlines().await;

    let ids: Vec<sqlx::types::Uuid> = sqlx::query_scalar(
        "SELECT item_instance_id FROM game_item_instances WHERE definition_production_key=$1 ORDER BY item_instance_id",
    ).bind(&original).fetch_all(&h.pool).await?;

    assert_eq!(ids.len(), bodies.len());
    // Pin the first percentile of the part outcome inside this test database only.
    let draw = (0..100).find(|roll| {
        matches!(rule.corpse_transform().and_then(|spec| spec.outcome(*roll)).map(|row| &row.effect),
            Some(oteryn_gameplay_quests::quest::world_callbacks::CorpseOutcomeEffect::Item { reward }) if reward.item == part.item)
    }).ok_or("golem part percentile")?;
    sqlx::raw_sql(
        "CREATE TABLE shadows_fixture_draw (percentile smallint NOT NULL);
         GRANT SELECT ON shadows_fixture_draw TO oteryn_game_runtime;
         CREATE FUNCTION shadows_part_draw() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN SELECT percentile INTO STRICT NEW.percentile FROM shadows_fixture_draw; RETURN NEW; END $$;
         CREATE TRIGGER shadows_part_draw BEFORE INSERT ON game_quest_corpse_transforms
             FOR EACH ROW EXECUTE FUNCTION shadows_part_draw();",
    ).execute(&h.pool).await?;
    sqlx::query("INSERT INTO shadows_fixture_draw VALUES($1)")
        .bind(i16::from(draw))
        .execute(&h.pool)
        .await?;

    let intent = UseIntent {
        target: UseTarget::Item(NonZeroU64::MIN),
        use_with_map_item: Some(MapUseTarget::Item(NonZeroU64::MIN)),
        use_with: None,
        use_with_position: None,
    };

    assert_eq!(quantity(h, &part.item).await?, 0);
    for (index, selected) in ids.iter().enumerate() {
        let use_tool = async |command_id| -> TestResult<UseDisposition> {
            let fence = owner
                .current_quest_fence(admitted.game_session_id)
                .await
                .map_err(debug)?
                .ok_or("quest fence")?;
            let outcome = owner
                .use_carried_quest_item(
                    actor,
                    UseCommand {
                        game_session_id: admitted.game_session_id,
                        command_id,
                        item_fence: Some(fence.item_fence()),
                    },
                    &intent,
                    Some(ItemKey::Instance(*tool_id.as_bytes())),
                    Some(*selected.as_bytes()),
                    None,
                    false,
                )
                .await
                .map_err(debug)?
                .ok_or("corpse USE outcome")?;
            Ok(outcome.disposition)
        };

        let command = 8000 + 2 * u64::try_from(index)?;
        assert_eq!(use_tool(command).await?, UseDisposition::Committed);
        if index == 0 {
            assert_eq!(
                use_tool(command + 1).await?,
                UseDisposition::Rejected,
                "cannot salvage twice"
            );
        }
        assert_eq!(quantity(h, &part.item).await?, i64::try_from(index + 1)?);
    }
    Ok(())
}
