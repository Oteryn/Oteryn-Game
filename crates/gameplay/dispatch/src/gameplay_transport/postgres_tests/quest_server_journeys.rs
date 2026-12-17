//! Production quest bindings and standalone outfit journal projections.
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::WorldId;
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use crate::gameplay_transport::quest_log::{QuestLogLines, QuestLogObservation, QuestLogState};
use oteryn_gameplay_quests::quest::{loader::load_embedded_quest_state, log, world_callbacks};
use oteryn_protocol_oteryn::quest_log::{QuestLogView, decode_quest_log};
use std::sync::Arc;

#[test]
fn q240_falcon_key_claim_and_scythe_binding() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("q240-library", || {
        let callbacks = world_callbacks::load()?;
        let entry = callbacks
            .iter()
            .find(|row| row.key == "oteryn:quest-callback/secret-library/scythe-entry")
            .ok_or("monument callback")?;
        assert!(crate::gameplay_transport::mount_taming::quest_objects::accepts(entry));
        let tool = entry.item_on_target.as_ref().ok_or("selected scythe")?;
        assert!(tool.selected_instance && tool.reusable);
        assert_eq!(tool.item, "oteryn:item.tibia.i3453");
        let world = WorldId::decode(&id(42)).map_err(debug)?;
        let activation = super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world,
            "content-1",
        )?;
        let native = activation
            .0
            .active()
            .and_then(|g| g.native_gameplay())
            .ok_or("native")?;
        let cases = super::quest_catalogue_chests_fixtures::cases_including(|key| {
            key.ends_with(".key.id0909")
        })?;
        let claim = cases
            .iter()
            .find(|case| case.claim.ends_with(".key.id0909"))
            .ok_or("Falcon key")?;
        let (x, y, floor) = claim.position;
        let cell = crate::map::overlay::TilePos { x, y, floor };
        let approach = crate::map::overlay::TilePos { x: x - 1, ..cell };
        let crop = super::source_world_crop::world(approach, cell, approach, native)?;
        let report = crate::content::world_reward_claims::bind_embedded_reward_claims(
            crop.base().as_ref(),
            &|_| true,
        )?;
        assert!(
            report
                .served
                .iter()
                .any(|row| row.key.as_str() == claim.claim)
        );
        super::quest_container_chests_fixtures::catalogue_scenario(claim, &activation)?;
        Ok(())
    })
}

#[test]
fn q242_spirit_published_journal_opens_and_completes() -> TestResult {
    journal_case(
        "q242_spirit_journal",
        "oteryn:quest.the_spirit_will_get_you_quest",
        false,
    )
}

#[test]
fn q259_brandon_records_only_a_focused_ring_search_confirmation() -> TestResult {
    use crate::gameplay_transport::spell_premium_coordinator::{
        SpellPremiumCoordinator, purchase_fixture,
    };
    use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;

    pg_case("q259_brandon", |h| {
        Box::pin(async move {
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let world = WorldId::decode(&id(42)).map_err(debug)?;
            let (activation, pin) =
                super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                    world,
                    "content-1",
                )?;
            let d = Dependencies::with_content_and_capacity(
                pin.into_channel_pin(),
                crate::content::qualify_native_entry_room(world).map_err(debug)?,
                crate::spell::cast::v1_spell_book().map_err(debug)?,
                3,
            )?;
            let (consumer, clock, activation_window, _) = purchase_fixture::current(id(40));
            h.root
                .latch_premium_activation(
                    &activation_window.activation_id,
                    activation_window.switch_over_us,
                    activation_window.switch_over_us + 60_000_000,
                )
                .await
                .map_err(debug)?;
            let premium = SpellPremiumCoordinator::new(
                consumer,
                Some(clock),
                Some(activation_window),
                Some(h.root.clone()),
            );
            let mut owner = d.owner(h, &authority);
            owner.active_generation = Some(activation.active().ok_or("active content")?);
            owner.premium_coordinator = Some(&premium);
            let lowered = load_embedded_quest_state("content-1").map_err(debug)?;
            owner.quest_catalogue = Some(Arc::new(lowered.catalogue().clone()));
            owner.quest_log_content = Some(
                QuestLogLines::new(log::loader::load_embedded_quest_log(&lowered)?.content)
                    .ok_or("line bounds")?,
            );
            d.initialize(&owner).await;
            d.runtime
                .lock()
                .await
                .initialize_first_entry_position(d.actor)
                .map_err(debug)?;
            let mut admitted = d.admitted;
            owner.admit_premium(id(40), admitted.game_session_id);
            owner
                .refresh_quest_session(admitted.game_session_id, true)
                .await;
            super::qd_world_fixtures::select_talk_capabilities(&owner, &mut admitted, &[3, 6, 25])?;
            let [brandon] = super::classic_quests_fixtures::install(
                &owner,
                &admitted,
                ["oteryn:npc.mr_brandon"],
            )
            .await?;
            let talk = super::classic_quests_fixtures::talk;
            talk(&mut owner, &admitted, brandon, 1, "hi").await?;
            let offer = talk(&mut owner, &admitted, brandon, 2, "lost ring").await?;
            assert!(
                offer
                    .iter()
                    .any(|line| line.contains("would you go looking"))
            );
            let track = "oteryn:quest-progress/qc/twenty_miles/stage";
            let stored = || async {
                sqlx::query_scalar::<_, i64>("SELECT COALESCE((SELECT value FROM game_character_quest_tracks WHERE character_id=encode($1,'hex')::uuid AND track_key=$2),-1)")
                .bind(id(41).as_slice()).bind(track).fetch_one(&h.pool).await
            };
            assert_eq!(stored().await?, -1);
            super::classic_quests_fixtures::talk_expecting(
                &mut owner,
                &admitted,
                brandon,
                3,
                "yes",
                NpcIntentDisposition::Ok,
            )
            .await?;
            assert_eq!(stored().await?, 1);
            owner
                .refresh_quest_session(admitted.game_session_id, false)
                .await;
            let QuestLogObservation::Changed(source) = owner
                .observe_quest_log(d.actor, admitted.game_session_id, None)
                .await
            else {
                return Err("Quest log unavailable after Brandon's acceptance".into());
            };
            assert!(
                source
                    .titles()
                    .iter()
                    .any(|(_, title)| title == "Twenty Miles Beneath the Sea Quest")
            );
            Ok(())
        })
    })
}

#[test]
fn q261_warmaster_exchanges_and_standalone_journal() -> TestResult {
    journal_case(
        "q261_warmaster_journal",
        "oteryn:quest.warmaster_outfits_quest",
        true,
    )?;
    super::qengine_rewards_fixtures::scenario("qengine-rewards-l1-warmaster")?;
    super::qengine_rewards_fixtures::scenario("qengine-rewards-l1-warmaster-tribal")
}

#[test]
fn q262_wayfarer_exchanges_and_standalone_journal() -> TestResult {
    journal_case(
        "q262_wayfarer_journal",
        "oteryn:quest.wayfarer_outfits_quest",
        true,
    )?;
    super::qengine_rewards_fixtures::scenario("qengine-rewards-l1-wayfarer")?;
    super::qengine_rewards_fixtures::scenario("qengine-rewards-l1-wayfarer-hat")
}

fn pg_case(
    name: &'static str,
    exercise: impl for<'a> Fn(
        &'a Harness,
    )
        -> std::pin::Pin<Box<dyn std::future::Future<Output = TestResult> + 'a>>
    + Send
    + 'static,
) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run(name, move || {
        run(async |admin| {
            let h = Harness::create_with_admission_seed(admin, name, true, false).await?;
            prepare_current_session(&h).await?;
            let result = exercise(&h).await;
            h.cleanup().await?;
            result
        })
    })
}

fn journal_case(name: &'static str, key: &'static str, outfit: bool) -> TestResult {
    pg_case(name, move |h| {
        Box::pin(async move {
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let world = WorldId::decode(&id(42)).map_err(debug)?;
            let (activation, pin) =
                super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                    world,
                    "content-1",
                )?;
            let d = Dependencies::with_content(
                pin.into_channel_pin(),
                crate::content::qualify_native_entry_room(world).map_err(debug)?,
                crate::spell::cast::v1_spell_book().map_err(debug)?,
            )?;
            let mut owner = d.owner(h, &authority);
            owner.active_generation = Some(activation.active().ok_or("active content")?);
            let lowered = load_embedded_quest_state("content-1").map_err(debug)?;
            let loaded = log::loader::load_embedded_quest_log(&lowered)?;
            let (index, journal) = loaded
                .content
                .active()
                .quests()
                .iter()
                .enumerate()
                .find(|(_, quest)| quest.key == key)
                .ok_or(key)?;
            let index = u32::try_from(index)?;
            let (start, first) = journal.start.clone().ok_or("journal start")?;
            let finale = journal
                .missions
                .iter()
                .map(|mission| (mission.track.clone(), mission.end_value))
                .collect::<Vec<_>>();
            assert!(!finale.is_empty());
            owner.quest_catalogue = Some(Arc::new(lowered.catalogue().clone()));
            owner.quest_log_content =
                Some(QuestLogLines::new(loaded.content).ok_or("line bounds")?);
            d.initialize(&owner).await;
            d.runtime
                .lock()
                .await
                .initialize_first_entry_position(d.actor)
                .map_err(debug)?;
            let mut admitted = d.admitted;
            super::qengine_outfit_stories_fixtures::seed_production_progression_context(
                h,
                &owner,
                admitted.game_session_id,
            )
            .await?;
            owner.admit_progression_session(&mut admitted).await;
            owner
                .refresh_quest_session(admitted.game_session_id, true)
                .await;
            let listed = || async {
                let observation = owner
                    .observe_quest_log(d.actor, admitted.game_session_id, None)
                    .await;
                assert!(matches!(observation, QuestLogObservation::Changed(_)));
                let bytes = QuestLogState::list_only(observation, false).ok_or("wire list")?;
                let Some(QuestLogView::List(entries)) =
                    decode_quest_log(&bytes).map_err(debug)?.view
                else {
                    return Err::<Option<bool>, Box<dyn std::error::Error>>("missing list".into());
                };
                Ok(entries
                    .iter()
                    .find(|entry| entry.quest_index == index)
                    .map(|entry| entry.completed))
            };
            assert_eq!(listed().await?, None);
            super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
                h,
                &owner,
                &admitted,
                &[(start, first)],
                100,
            )
            .await?;
            owner
                .refresh_quest_session(admitted.game_session_id, false)
                .await;
            assert_eq!(listed().await?, Some(false));
            let receipts = if outfit {
                Vec::new()
            } else {
                vec![key.to_owned()]
            };
            super::qengine_outfit_stories_fixtures::seed_quest_prerequisites_and_completions(
                h, &owner, &admitted, &finale, &receipts, 200,
            )
            .await?;
            owner
                .refresh_quest_session(admitted.game_session_id, false)
                .await;
            assert_eq!(listed().await?, Some(true));
            Ok(())
        })
    })
}
