//! Shadows of Yalahar, TibiaWiki revisions 843939 and 1106237.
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
use oteryn_gameplay_quests::quest::{
    QuestComparison, QuestEffect, QuestEffectKind, QuestTransition,
};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use std::sync::Arc;

const MISSION: &str = "oteryn:quest-progress/crystalserver/quest/u8_5/shadows_of_yalahar/mission01";
const PREREQUISITE: &str = "oteryn:quest-progress/quest/u8_4/in_service_of_yalahar/mission03";

#[test]
fn telas_entry_gate_and_all_five_research_notes() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = std::time::Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run("qcx53-errand", || {
        run(async |admin| {
            let h = Harness::create_with_admission_seed(admin, "qcx53_errand", true, false).await?;
            let result = exercise(&h, false).await;
            h.cleanup().await?;
            result
        })
    });
    eprintln!(
        "POSTGRES_CASE_COMPLETED qcx53-errand duration={:?} success={}",
        started.elapsed(),
        result.is_ok()
    );
    result
}

#[test]
fn telas_disassembler_transforms_one_selected_corpse_and_replays_once() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("q115-disassembler", || {
        run(async |admin| {
            let h = Harness::create_with_admission_seed(admin, "q115_disassembler", true, false)
                .await?;
            let result = exercise(&h, true).await;
            h.cleanup().await?;
            result
        })
    })
}

async fn exercise(h: &Harness, through_disassembly: bool) -> TestResult {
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
    let source = through_disassembly
        .then(|| super::qc_pinned_world::world_near(native, &[]))
        .transpose()?;
    let (pin, room) = if let Some(source) = &source {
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
    } else {
        (
            activated.into_channel_pin(),
            crate::content::qualify_native_entry_room(world).map_err(debug)?,
        )
    };
    let mut deps = Dependencies::with_content_and_capacity(
        pin,
        room,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
        16,
    )?;
    if through_disassembly {
        deps.combat_room = Some(deps.room.clone());
    }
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
    if through_disassembly {
        admitted.first_entry = super::FirstEntryOutcome::Positioned;
        level(h, 75).await?;
        super::qengine_outfit_stories_fixtures::seed_production_progression_context(
            h,
            &owner,
            admitted.game_session_id,
        )
        .await?;
        owner.admit_progression_session(&mut admitted).await;
        deps.initialize(&owner).await;
    }
    owner.admit_premium(id(40), admitted.game_session_id);
    owner
        .refresh_quest_session(admitted.game_session_id, true)
        .await;
    let [telas, boveas, cerdras, dreadeye, milos, scutty] =
        super::classic_quests_fixtures::install_with_offsets(
            &owner,
            &admitted,
            [
                "oteryn:npc.telas",
                "oteryn:npc.boveas",
                "oteryn:npc.cerdras",
                "oteryn:npc.dreadeye",
                "oteryn:npc.milos",
                "oteryn:npc.scutty",
            ],
            Some([(0, 1), (1, 1), (2, 1), (0, 2), (1, 2), (2, 2)]),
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
    if through_disassembly {
        owner.premium_coordinator = Some(&premium);
        super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
            h,
            &owner,
            &admitted,
            &[(MISSION.to_owned(), 2)],
            92,
        )
        .await?;
        owner
            .refresh_quest_session(admitted.game_session_id, false)
            .await;
        return exercise_disassembler(h, &mut owner, &mut admitted, telas, &mut command).await;
    }

    converse(
        &mut owner,
        &mut admitted,
        scutty,
        &mut command,
        "research notes",
    )
    .await?;
    assert_eq!(
        progress(
            h,
            "oteryn:quest-progress/crystalserver/quest/u8_5/shadows_of_yalahar/research_scutty"
        )
        .await?,
        0,
        "research notes require the errand to be active",
    );

    level(h, 75).await?;
    owner.premium_coordinator = Some(&premium);
    converse(&mut owner, &mut admitted, telas, &mut command, "mission").await?;
    assert_eq!(
        progress(h, MISSION).await?,
        0,
        "Mission 3 must be started first"
    );

    start_prerequisite(&mut owner, &admitted).await?;
    level(h, 74).await?;
    converse(&mut owner, &mut admitted, telas, &mut command, "mission").await?;
    assert_eq!(progress(h, MISSION).await?, 0, "level 74 is too low");

    level(h, 75).await?;
    owner.premium_coordinator = None;
    converse(&mut owner, &mut admitted, telas, &mut command, "mission").await?;
    assert_eq!(progress(h, MISSION).await?, 0, "Premium is required");

    owner.premium_coordinator = Some(&premium);
    converse(&mut owner, &mut admitted, telas, &mut command, "mission").await?;
    assert_eq!(
        progress(h, MISSION).await?,
        1,
        "level 75, Premium and mission 3 unlock the errand"
    );

    assert_eq!(
        progress(
            h,
            "oteryn:quest-progress/crystalserver/quest/u8_5/shadows_of_yalahar/questline"
        )
        .await?,
        1,
        "acceptance opens the quest journal",
    );
    for npc in [scutty, boveas, milos, dreadeye, scutty] {
        converse(
            &mut owner,
            &mut admitted,
            npc,
            &mut command,
            "research notes",
        )
        .await?;
    }
    converse(&mut owner, &mut admitted, telas, &mut command, "mission").await?;
    assert_eq!(
        progress(h, MISSION).await?,
        1,
        "four researchers plus a repeat do not suffice"
    );

    converse(
        &mut owner,
        &mut admitted,
        cerdras,
        &mut command,
        "research notes",
    )
    .await?;
    converse(&mut owner, &mut admitted, telas, &mut command, "mission").await?;
    assert_eq!(
        progress(h, MISSION).await?,
        2,
        "five distinct researchers finish the errand"
    );
    Ok(())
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
) -> TestResult {
    let key = "oteryn:quest-transition/fixture/qcx53-in-service-mission-three";
    let catalogue = owner.quest_catalogue.as_ref().ok_or("quest catalogue")?;
    let fixture = Arc::new(
        catalogue
            .with_fixture_transition(QuestTransition {
                key: key.into(),
                quest: "oteryn:quest.in_service_of_yalahar_quest".into(),
                effects: vec![QuestEffect {
                    track: PREREQUISITE.into(),
                    from: QuestComparison::Eq(0),
                    effect: QuestEffectKind::Set(1),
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

async fn exercise_disassembler(
    h: &Harness,
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    telas: EntityRef,
    npc_command: &mut u64,
) -> TestResult {
    use crate::gameplay_transport::{connection::UseCommand, item_view::ItemKey};
    use oteryn_gameplay_quests::quest::{reward_callbacks, world_callbacks::Position};
    use oteryn_protocol_oteryn::world_object::{
        MapUseTarget, UseDisposition, UseIntent, UseTarget,
    };
    use std::num::NonZeroU64;

    let catalogue = owner.quest_catalogue.as_deref().ok_or("quest catalogue")?;
    let callbacks = reward_callbacks::load_for(catalogue).map_err(debug)?;
    let callback = |suffix: &str| {
        callbacks
            .iter()
            .find(|row| row.key == format!("oteryn:quest-reward/shadows-of-yalahar/{suffix}"))
            .ok_or("Telas callback")
    };
    let rule = callback("m04-disassemble")?;
    let corpse_target = rule.corpse_target.as_ref().ok_or("corpse rule")?;
    let replacement = corpse_target
        .transform
        .as_ref()
        .ok_or("corpse transform")?
        .replacement;
    let tool = rule.carried_item.as_deref().ok_or("disassembler")?;
    let race = rule.creature_target.as_deref().ok_or("corpse race")?;
    let part = callback("m04-finish")?.take.first().ok_or("part hand-in")?;
    let mut supplies = vec![(part.item.as_str(), i64::from(part.count) - 1)];
    for finish in ["m02-finish", "m03-finish"] {
        let part = callback(finish)?.take.first().ok_or("hand-in")?;
        supplies.push((part.item.as_str(), i64::from(part.count)));
    }
    // Seed Black Bert's supplies. All stage changes and the tool issue go through Telas's TALK.
    super::item_look_fixtures::seed_main_backpack(h, &supplies).await?;
    for step in [
        "m02-start",
        "m02-finish",
        "m03-start",
        "m03-finish",
        "m04-start",
    ] {
        converse(owner, admitted, telas, npc_command, "mission").await?;
        let changed = callback(step)?
            .storage
            .iter()
            .find(|s| !s.preserve)
            .ok_or("stage change")?;
        assert_eq!(progress(h, &changed.track).await?, changed.set, "{step}");
    }
    converse(owner, admitted, telas, npc_command, "mission").await?;
    assert_eq!(
        progress(h, &rule.storage[0].track).await?,
        1,
        "a short hand-in keeps the mission open"
    );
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
    super::questpc7_goblin_fixtures::stalker_death(owner, admitted, race, target, 7800).await?;
    let other = Position {
        x: (at.x + 1).try_into()?,
        ..target
    };
    super::questpc7_goblin_fixtures::stalker_death(owner, admitted, race, other, 7801).await?;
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
    assert_eq!(bodies.len(), 2);
    for (body, duration) in bodies {
        super::corpse_decay_fixtures::set_corpse_age(h, *body.as_bytes(), duration).await?;
    }
    owner.drain_source_item_deadlines().await;

    let ids: Vec<sqlx::types::Uuid> = sqlx::query_scalar(
        "SELECT item_instance_id FROM game_item_instances WHERE definition_production_key=$1 ORDER BY item_instance_id",
    ).bind(&original).fetch_all(&h.pool).await?;
    let [selected, adjacent] = ids.as_slice() else {
        return Err("expected two golem bodies".into());
    };

    // Pin the first percentile of the part outcome inside this test database only.
    let draw = (0..100).find(|roll| {
        matches!(rule.corpse_transform().and_then(|spec| spec.outcome(*roll)).map(|row| &row.effect),
            Some(oteryn_gameplay_quests::quest::world_callbacks::CorpseOutcomeEffect::Item { reward }) if reward.item == part.item)
    }).ok_or("golem part percentile")?;
    sqlx::raw_sql(
        "CREATE TABLE q115_fixture_draw (percentile smallint NOT NULL);
         GRANT SELECT ON q115_fixture_draw TO oteryn_game_runtime;
         CREATE FUNCTION q115_part_draw() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN SELECT percentile INTO STRICT NEW.percentile FROM q115_fixture_draw; RETURN NEW; END $$;
         CREATE TRIGGER q115_part_draw BEFORE INSERT ON game_quest_corpse_transforms
             FOR EACH ROW EXECUTE FUNCTION q115_part_draw();",
    ).execute(&h.pool).await?;
    sqlx::query("INSERT INTO q115_fixture_draw VALUES($1)")
        .bind(i16::from(draw))
        .execute(&h.pool)
        .await?;

    let intent = UseIntent {
        target: UseTarget::Item(NonZeroU64::MIN),
        use_with_map_item: Some(MapUseTarget::Item(NonZeroU64::MIN)),
        use_with: None,
        use_with_position: None,
    };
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
    assert_eq!(use_tool(7810).await?, UseDisposition::Committed);
    assert_eq!(
        use_tool(7810).await?,
        UseDisposition::Committed,
        "identical ingress replays"
    );
    assert_eq!(
        use_tool(7811).await?,
        UseDisposition::Rejected,
        "a fresh command cannot reuse the transformed body"
    );
    let bodies: Vec<(sqlx::types::Uuid, String)> = sqlx::query_as(
        "SELECT i.item_instance_id,i.definition_production_key FROM game_item_instances i
          JOIN game_item_ground_locations g USING(item_instance_id) WHERE i.item_instance_id IN ($1,$2) ORDER BY i.item_instance_id",
    ).bind(selected).bind(adjacent).fetch_all(&h.pool).await?;
    assert_eq!(
        bodies,
        [
            (*selected, format!("oteryn:item.tibia.i{replacement}")),
            (*adjacent, original)
        ]
    );
    let receipt: (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_quest_corpse_transforms),
                (SELECT count(*) FROM game_item_instances WHERE item_instance_id=$1 AND lifecycle=1),
                (SELECT coalesce(sum(quantity),0)::bigint FROM game_item_instances WHERE definition_production_key=$2 AND lifecycle=1)",
    ).bind(tool_id).bind(&part.item).fetch_one(&h.pool).await?;
    assert_eq!(receipt, (1, 1, i64::from(part.count)));
    converse(owner, admitted, telas, npc_command, "mission").await?;
    let finish = &callback("m04-finish")?.storage[0];
    assert_eq!(progress(h, &finish.track).await?, finish.set);
    let remaining: i64 = sqlx::query_scalar(
        "SELECT coalesce(sum(quantity),0)::bigint FROM game_item_instances
         WHERE definition_production_key=$1 AND lifecycle=1",
    )
    .bind(&part.item)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(remaining, 0, "Telas consumes the exact hand-in");
    let (next, next_due): (String, i64) = sqlx::query_as(
        "SELECT p.target_production_key,p.expires_at_unix_ms-m.materialized_at
         FROM game_spell_field_temporal_schedules p JOIN game_item_mint_receipts m
           ON m.transaction_id=p.source_transaction_id AND m.item_instance_id=p.item_instance_id
         WHERE p.item_instance_id=$1 AND p.definition_production_key=$2",
    )
    .bind(selected)
    .bind(format!("oteryn:item.tibia.i{replacement}"))
    .fetch_one(&h.pool)
    .await?;
    super::corpse_decay_fixtures::set_corpse_age(h, *selected.as_bytes(), next_due).await?;
    owner
        .states
        .spell_states
        .lock()
        .await
        .next_item_deadline_pass_us = 0;
    owner.drain_source_item_deadlines().await;
    assert_eq!(
        super::corpse_decay_fixtures::current_definition(h, *selected.as_bytes()).await?,
        next
    );

    Ok(())
}
