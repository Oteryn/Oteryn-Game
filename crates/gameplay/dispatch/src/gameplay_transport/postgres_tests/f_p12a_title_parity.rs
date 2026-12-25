use super::fixture::{Harness, debug, id, run};
use super::quest_collect_owed_fixtures::legacy_commit;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::domain::cyclopedia::BasicArea;
use crate::durability::character_authority::CharacterAuthorityError;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::durability::quest_state::QuestTransitionOutcome;
use crate::foundation::{CommandId, CommandRef, GameSessionId};
use crate::gameplay_transport::item_fence_of;
use oteryn_gameplay_quests::quest::{
    QuestComparison, QuestEffect, QuestEffectKind, QuestStateCatalogue, QuestTrack, QuestTransition,
};
use oteryn_protocol_oteryn::character_info::CharacterTitle;
use serde_json::json;
use std::sync::Arc;

const MAIN_AREAS: u32 = 100;
const QUEST: &str = "oteryn:quest.opticording_sphere_quest";
const TRACK: &str = "oteryn:quest-progress/p12a/planegazer-stage";
const START: &str = "oteryn:quest-transition/p12a/planegazer-start";
const COMPLETE: &str = "oteryn:quest-transition/p12a/planegazer-complete";

#[test]
fn exploration_and_quest_milestones_unlock_exact_titles_and_restore_selection() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            run(async |admin| {
                let h = Harness::create_with_admission_seed(admin, "p12a_parity", true, false).await?;
                prepare_current_session(&h).await?;
                let session = GameSessionId::decode(&id(50)).map_err(debug)?;
                let current = FreshAdmissionStore::from_root(h.root.clone())
                    .current_session_at(session).await?.0;
                let fence = item_fence_of(current).ok_or("current title fence")?;
                let seal = h.recovery.seal_current().map_err(debug)?;
                let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
                let deps = Dependencies::new()?;
                let mut owner = deps.owner(&h, &authority);
                owner.quest_catalogue = Some(planegazer_catalogue()?);

                // Crystal 201189f8 src/game/game.cpp:405-406 assigns donor IDs
                // 74 and 75 to 50% and 100% exploration. Native wire IDs are 89 and 3.
                // Crystal data/scripts/discovery_system.lua:527-538 counts complete main areas.
                // Crystal src/game/game.cpp:424 assigns Planegazer donor ID 92 (native 91).
                // TibiaWiki https://tibia.fandom.com/wiki/Special:PermanentLink/1177498
                // requires the final Planestrider dialogue after the fight.
                let table = discovery_table()?;
                let roster: crate::durability::character_cyclopedia::DiscoveryRoster = table
                    .areas
                    .iter()
                    .filter_map(|area| area.parent.map(|main| (main, area.id)))
                    .collect();
                let titles = [CharacterTitle::Globetrotter, CharacterTitle::DedicatedEntrepreneur, CharacterTitle::Planegazer];
                assert_eq!(titles.map(CharacterTitle::id), [3, 89, 91]);
                let now = 1_800_000_000_000;
                for (stage, complete, eligible) in [
                    (0, 49, &[][..]),
                    (1, 50, &[89][..]),
                    (2, 99, &[89][..]),
                    (3, 100, &[3, 89, 91][..]),
                ] {
                    let mut discovered: Vec<_> = (1..=complete).flat_map(subareas).collect();
                    if complete < MAIN_AREAS {
                        // One subarea of the next main area and an unknown ID add no progress.
                        discovered.extend([subareas(complete + 1)[0], 9999]);
                    }
                    seed_exploration(&h, &discovered).await?;
                    // Persist the source through the quest owner, so both states have
                    // their own receipt. This case checks the title's read of that source.
                    if stage >= 2 {
                        let key = if stage == 2 { START } else { COMPLETE };
                        let cause = CommandRef::new(session, CommandId::new(1000 + stage).map_err(debug)?);
                        let outcome = legacy_commit(&owner, session, cause, key).await?.map_err(debug)?;
                        assert!(matches!(outcome, QuestTransitionOutcome::Committed(_)), "{outcome:?}");
                    }
                    for title in titles {
                        let outcome = h.root.qualify_and_unlock_character_title(
                            &authority, &h.node, fence, title, now, None, Some(roster.clone()),
                        ).await;
                        if eligible.contains(&title.id()) {
                            assert!(outcome.is_ok(), "stage {stage}, {title:?}: {outcome:?}");
                        } else {
                            assert!(matches!(outcome, Err(CharacterAuthorityError::Rejected)),
                                "stage {stage}, {title:?}: {outcome:?}");
                        }
                    }
                    if stage == 3 {
                        assert_eq!(h.root.select_character_title_at(
                            &authority, &h.node, fence, Some(CharacterTitle::Planegazer), now, Some(roster.clone()),
                        ).await.map_err(debug)?, 1);
                    }
                    let state = h.root.read_and_requalify_character_titles(
                        &authority, &h.node, fence, fence.character_id, now, None, Some(roster.clone()),
                    ).await.map_err(debug)?;
                    assert_eq!(state.earned.iter().map(|(title, _)| title.id()).collect::<Vec<_>>(), eligible);
                    assert_eq!(state.selected.map(CharacterTitle::id), (stage == 3).then_some(91));
                }
                drop(owner);
                drop(authority);
                drop(seal);
                h.cleanup().await?;
                eprintln!("POSTGRES_CASE_COMPLETED exploration_and_quest_milestones_unlock_exact_titles_and_restore_selection");
                Ok(())
            }).map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "title parity thread panicked")?
        .map_err(Into::into)
}

fn planegazer_catalogue() -> TestResult<Arc<QuestStateCatalogue>> {
    let track = QuestTrack {
        key: TRACK.into(),
        quest: QUEST.into(),
        initial: 0,
        min: 0,
        max: 2,
    };
    let transitions = [(START, 1), (COMPLETE, 2)].map(|(key, stage)| QuestTransition {
        world_change: None,
        key: key.into(),
        quest: QUEST.into(),
        effects: vec![QuestEffect {
            track: TRACK.into(),
            from: QuestComparison::Any,
            effect: QuestEffectKind::Set(stage),
        }],
        completes: stage == 2,
        experience: None,
    });
    Ok(Arc::new(
        QuestStateCatalogue::new("content-1", vec![track], transitions.into()).map_err(debug)?,
    ))
}

fn discovery_table() -> TestResult<oteryn_world_bundle::subarea::Table> {
    let areas: Vec<_> = (1..=MAIN_AREAS)
        .flat_map(|main| {
            let [first, second] = subareas(main);
            [(main, None), (first, Some(main)), (second, Some(main))]
        })
        .map(|(id, parent)| json!({
            "id": id, "key": format!("p12a.{id}"), "name": format!("Area {id}"), "parent": parent,
            "source_record_sha256": "fixture", "town_id": null, "hometown": false, "temple": null
        }))
        .collect();
    Ok(serde_json::from_value(json!({
        "default_town": null, "client_version": "15.30", "candidate_sha256": "fixture",
        "masks": [], "runs": [], "areas": areas
    }))?)
}

fn subareas(main: u32) -> [u32; 2] {
    [1000 + main * 2, 1001 + main * 2]
}

async fn seed_exploration(h: &Harness, discovered: &[u32]) -> TestResult {
    let subareas: serde_json::Map<_, _> = discovered
        .iter()
        .map(|id| (id.to_string(), json!({"discovered": true})))
        .collect();
    // Seed the projection owned by Cyclopedia Discovery.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO game_character_cyclopedia(character_id,bundle_digest,catalogue_digest,progress,occurrence)
         VALUES(encode($1,'hex')::uuid,$2,$3,$4,encode($5,'hex')::uuid)
         ON CONFLICT(character_id) DO UPDATE SET progress=EXCLUDED.progress",
    ).bind(id(41).as_slice()).bind([7_u8; 32].as_slice())
        .bind(BasicArea::content_digest().as_slice())
        .bind(json!({"legacy": {"discovered": true, "exploration": null}, "subareas": subareas}))
        .bind(id(91).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}
