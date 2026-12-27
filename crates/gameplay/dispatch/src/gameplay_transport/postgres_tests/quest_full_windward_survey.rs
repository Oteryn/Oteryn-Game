//! Windward from the Stag hand-in. Only the earlier Court Warlock victory is
//! prepared through the revision sequencer. No Windward progress is prepared.
use super::classic_quest_native_fixtures::{expect_step, use_object};
use super::classic_quests_fixtures::install_positions;
use super::fixture::{Harness, debug, id, run};
use super::l6_paradox_native_fixtures::at;
use super::qd_world_fixtures::select_talk_capabilities;
use super::qh_authored_cases_fixtures::{framed_talk, framed_talk_with};
use super::quest_world_callbacks_fixtures::local;
use super::{Dependencies, TestResult};
use crate::content::{NativeEntryStart, channel_content_pin::ChannelContentPin};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use oteryn_gameplay_quests::quest::{
    QuestComparison, QuestEffect, QuestEffectKind, QuestTransition, loader,
    npc_rules::NpcRuleCatalog, reward_callbacks, world_callbacks,
};
use oteryn_protocol_oteryn::npc_service::{
    CAPABILITY_NPC_SERVICE_V1,
    NpcIntentDisposition::{Ok as Accepted, Rejected},
};
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_protocol_oteryn::world_spatial::{
    CAPABILITY_DIAGONAL_MOVEMENT_V1, CAPABILITY_PACED_MOVEMENT_V1,
    StepDirection::{East, North},
    StepDisposition::Moved,
};
use oteryn_protocol_oteryn::world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES;
use std::sync::Arc;
use std::time::Instant;

const NAME: &str = "windward_survey";

#[test]
fn windward_survey_from_eldoran_to_report() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(NAME, 256 << 20, journey);
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

fn journey() -> TestResult {
    run(async move |admin| {
        let h = Harness::create_with_admission_seed(admin, NAME, false, false).await?;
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

        let route = super::quest_journey_document_fixtures::load(NAME)?;
        let world = super::qc_pinned_world::world_near(native, &route.map_points()?)?;
        let cells = world
            .movement_cells(activated.qualified_room().movement_cells())
            .map_err(debug)?;
        let frame = activated.frame_binding().digest();
        let start = local(route.start);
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
        let mut deps = Dependencies::with_content_and_capacity(
            pin,
            room.clone(),
            crate::spell::cast::v1_spell_book().map_err(debug)?,
            3, // Player, Onfroi and Eldoran.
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
        let journal = oteryn_gameplay_quests::quest::log::loader::load_embedded_quest_log(&loaded)?;
        owner.quest_log_content = Some(
            crate::gameplay_transport::quest_log::QuestLogLines::new(journal.content)
                .ok_or("journal bounds")?,
        );
        let catalogue = loaded.catalogue();
        let registered = world_callbacks::load_for(catalogue)?;

        let entry = registered
            .iter()
            .find(|r| r.key.ends_with("/authored-windward-survey-entry"))
            .ok_or("entry")?;
        let wall = registered
            .iter()
            .find(|r| r.key.ends_with("/authored-windward-survey-return"))
            .ok_or("return")?;
        let inspect = registered
            .iter()
            .find(|r| r.quest == route.quest)
            .ok_or("inspection")?;
        let landing = entry.teleport.ok_or("landing")?;
        let exterior = wall.teleport.ok_or("exterior")?;
        let target = wall.selector.native.as_ref().ok_or("wall placement")?;
        let stance = world_callbacks::Position {
            y: target.position.y + 1,
            ..target.position
        };
        let rewards = reward_callbacks::load()?;
        let accept = rewards
            .iter()
            .find(|r| r.quest == route.quest && !r.completes)
            .ok_or("survey")?;
        let report = rewards
            .iter()
            .find(|r| r.quest == route.quest && r.completes)
            .ok_or("report")?;
        let guard = &accept.requires[0];
        let stage = &accept.storage[0].track;
        let rules = NpcRuleCatalog::runtime().map_err(debug)?;
        let finale = rules
            .program(&entry.quest)
            .ok_or("Stag")?
            .document
            .rules
            .iter()
            .find(|r| r.key.ends_with("/news-reward"))
            .ok_or("Eldoran")?;
        let prior = oteryn_gameplay_quests::quest::source_deaths::rules()?
            .iter()
            .filter(|rule| rule.quest == entry.quest)
            .flat_map(|rule| &rule.effects)
            .find(|effect| effect.track == guard.track)
            .and_then(|effect| effect.set)
            .ok_or("Court Warlock victory")?;
        const READY: &str = "oteryn:quest-transition/fixture/after-court-warlock";
        let prepared = catalogue
            .with_fixture_transition(QuestTransition {
                key: READY.into(),
                quest: entry.quest.clone(),
                effects: vec![QuestEffect {
                    track: guard.track.clone(),
                    from: QuestComparison::Any,
                    effect: QuestEffectKind::Set(prior),
                }],
                completes: false,
                experience: None,
                world_change: None,
            })
            .map_err(debug)?;
        assert_eq!(
            prepared.definition_hash(&route.quest),
            catalogue.definition_hash(&route.quest)
        );
        owner.quest_catalogue = Some(Arc::new(prepared));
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
        // Eldoran must be able to put the broken sword in the player's backpack.
        h.root
            .grant_starter_items(
                &authority,
                &h.node,
                &fence.item_fence(),
                &crate::gameplay_transport::item_ref_admission::NativeItemWeights(native),
                &crate::durability::starter_grant::StarterTemplate::main(),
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
                &[
                    4,
                    6,
                    11,
                    CAPABILITY_PACED_MOVEMENT_V1,
                    15,
                    18,
                    CAPABILITY_DIAGONAL_MOVEMENT_V1,
                ],
            )
            .ok_or("Windward movement and use capabilities")?;
        select_talk_capabilities(
            &owner,
            &mut admitted,
            &[CAPABILITY_NPC_SERVICE_V1, CAPABILITY_WORLD_SPATIAL_ENTITIES],
        )?;
        let character = fence.character_id.as_bytes().as_slice();
        let progress = || survey_progress(&h, character, &route.quest, stage);
        let stag = || {
            sqlx::query_scalar::<_, i64>(
                "SELECT value FROM game_character_quest_tracks
                 WHERE character_id=encode($1,'hex')::uuid AND track_key=$2",
            )
            .bind(character)
            .bind(&guard.track)
            .fetch_one(&h.pool)
        };
        expect_step(&mut owner, &mut admitted, East, Moved).await?;
        assert_eq!(at(&owner, &admitted).await?, exterior);
        // Bring the external hand-in NPC beside the player in the cropped map.
        let [onfroi, eldoran] = install_positions(
            &owner,
            &admitted,
            [&accept.npc, &finale.npc],
            [route.npc_cell(&accept.npc)?, route.start],
        )
        .await?;
        framed_talk(
            &mut owner,
            &mut admitted,
            onfroi,
            &accept.keywords[0],
            Rejected,
            Some(&accept.failure_reply[0]),
        )
        .await?;
        expect_step(&mut owner, &mut admitted, North, Moved).await?;
        assert_eq!(at(&owner, &admitted).await?, exterior);
        assert_eq!(progress().await?, (0, 0, 0));
        super::qengine_outfit_stories_fixtures::commit_fixture(&owner, &admitted, READY, 9000)
            .await?;
        owner.refresh_quest_session(session, false).await;
        assert_eq!(stag().await?, prior);
        framed_talk_with(
            &mut owner,
            &mut admitted,
            Some(eldoran),
            true,
            &finale.keywords[0],
            Accepted,
            None,
        )
        .await?;
        owner.refresh_quest_session(session, false).await;
        assert_eq!(stag().await?, guard.minimum);
        let items = live_items(&h).await?;
        let experience = || {
            sqlx::query_scalar::<_, String>(
                "SELECT total_experience::text FROM game_character_progression_state
             WHERE character_id=encode($1,'hex')::uuid",
            )
            .bind(character)
            .fetch_one(&h.pool)
        };
        let before_xp = experience().await?;
        assert_eq!(progress().await?, (0, 0, 0));
        framed_talk(
            &mut owner,
            &mut admitted,
            onfroi,
            &accept.keywords[0],
            Accepted,
            Some(&accept.reply[0]),
        )
        .await?;
        assert_eq!(progress().await?, (1, 1, 0));
        framed_talk(
            &mut owner,
            &mut admitted,
            onfroi,
            &report.keywords[0],
            Rejected,
            Some(&report.failure_reply[0]),
        )
        .await?;
        assert_eq!(progress().await?, (1, 1, 0));
        expect_step(&mut owner, &mut admitted, North, Moved).await?;
        assert_eq!(at(&owner, &admitted).await?, landing);
        assert_eq!(progress().await?, (1, 1, 0));
        expect_step(&mut owner, &mut admitted, North, Moved).await?;
        assert_eq!(
            Some(at(&owner, &admitted).await?),
            inspect.selector.position
        );
        assert_eq!(progress().await?, (2, 2, 0));
        // Follow the west side of the central pier, then stand south of the return wall.
        for direction in [North, North, East] {
            expect_step(&mut owner, &mut admitted, direction, Moved).await?;
        }
        assert_eq!(at(&owner, &admitted).await?, stance);
        assert_eq!(
            use_object(&mut owner, &mut admitted, target.position, target.ordinal).await?,
            UseDisposition::Committed
        );
        assert_eq!(at(&owner, &admitted).await?, exterior);
        owner.refresh_quest_session(session, false).await;
        assert_eq!(progress().await?, (2, 2, 0));
        assert!(
            report.give.is_none()
                && report.experience.is_none()
                && report.outfit.is_none()
                && report.achievement.is_none()
        );
        for (answer, line) in [
            (Accepted, &report.reply[0]),
            (Rejected, &report.failure_reply[0]),
        ] {
            framed_talk(
                &mut owner,
                &mut admitted,
                onfroi,
                &report.keywords[0],
                answer,
                Some(line),
            )
            .await?;
            owner.refresh_quest_session(session, false).await;
            assert_eq!(progress().await?, (3, 3, 1));
            assert_eq!(stag().await?, guard.minimum);
            assert_eq!(live_items(&h).await?, items);
            assert_eq!(experience().await?, before_xp);
            let (_, line) =
                super::full_world_support::journey_quest_line(&owner, &admitted, &route.quest)
                    .await?;
            let line = line.ok_or("completed survey journal")?;
            assert!(line.completed);
            let [mission] = line.missions.as_slice() else {
                return Err("expected a single survey mission".into());
            };
            assert!(mission.done);
            let saved = h
                .root
                .read_character_quest_state(&authority, fence.character_id)
                .await
                .map_err(debug)?;
            assert!(
                saved
                    .states()
                    .get(&route.quest)
                    .is_some_and(|s| s.completed)
            );
        }
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

async fn survey_progress(
    h: &Harness,
    character: &[u8],
    quest: &str,
    track: &str,
) -> TestResult<(i64, i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT coalesce((SELECT value FROM game_character_quest_tracks
                          WHERE character_id=encode($1,'hex')::uuid AND track_key=$3),0),
                count(*), count(*) FILTER (WHERE completes)
         FROM game_character_quest_receipts
         WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2",
    )
    .bind(character)
    .bind(quest)
    .bind(track)
    .fetch_one(&h.pool)
    .await?)
}

async fn live_items(h: &Harness) -> TestResult<Vec<(String, i64)>> {
    Ok(
        sqlx::query_as("SELECT item_instance_id::text,quantity FROM game_item_instances WHERE lifecycle = 1 ORDER BY item_instance_id")
            .fetch_all(&h.pool)
            .await?,
    )
}
