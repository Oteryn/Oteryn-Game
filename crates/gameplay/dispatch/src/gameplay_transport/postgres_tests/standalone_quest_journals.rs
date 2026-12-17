//! Standalone journals for playable quests without a donor quest-log record.
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::WorldId;
use crate::gameplay_transport::quest_log::{QuestLogLines, QuestLogObservation, QuestLogState};
use oteryn_gameplay_quests::quest::{loader::load_embedded_quest_state, log};
use oteryn_protocol_oteryn::quest_log::{QuestLogView, decode_quest_log};
use std::sync::Arc;

#[test]
fn q242_spirit_published_journal_lists_and_completes() -> TestResult {
    journal_case(
        "q242_spirit_journal",
        "oteryn:quest.the_spirit_will_get_you_quest",
        false,
    )
}

#[test]
fn q261_warmaster_standalone_journal_lists_and_completes() -> TestResult {
    journal_case(
        "q261_warmaster_journal",
        "oteryn:quest.warmaster_outfits_quest",
        true,
    )
}

#[test]
fn q262_wayfarer_standalone_journal_lists_and_completes() -> TestResult {
    journal_case(
        "q262_wayfarer_journal",
        "oteryn:quest.wayfarer_outfits_quest",
        true,
    )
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
                .catalogues()
                .next()
                .ok_or("quest catalogue")?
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
