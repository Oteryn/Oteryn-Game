use super::fixture::{Harness, debug, id, run};
use super::{TestResult, prepare_current_session};
use crate::domain::cyclopedia::BasicArea;
use crate::durability::character_authority::CharacterAuthorityError;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::GameSessionId;
use crate::gameplay_transport::item_fence_of;
use oteryn_protocol_oteryn::character_info::CharacterTitle;
use serde_json::json;

#[test]
fn exploration_and_quest_milestones_unlock_exact_titles_and_restore_selection() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            run(async |admin| {
                let h = Harness::create_with_admission_seed(admin, "p12a_parity", false, false).await?;
                prepare_current_session(&h).await?;
                let session = GameSessionId::decode(&id(50)).map_err(debug)?;
                let current = FreshAdmissionStore::from_root(h.root.clone())
                    .current_session_at(session).await?.0;
                let fence = item_fence_of(current).ok_or("current title fence")?;
                let seal = h.recovery.seal_current().map_err(debug)?;
                let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;

                // Crystal 201189f8 src/game/game.cpp:405-406 assigns donor IDs
                // 74 and 75 to 50% and 100% exploration. Native wire IDs are 89 and 3.
                // Crystal data/scripts/discovery_system.lua:527-538 counts complete main areas.
                // Crystal src/game/game.cpp:424 assigns Planegazer donor ID 92 (native 91).
                // TibiaWiki https://tibia.fandom.com/wiki/Special:PermanentLink/1177498
                // requires the final Planestrider dialogue after the fight.
                let table = discovery_table()?;
                let titles = [CharacterTitle::Globetrotter, CharacterTitle::DedicatedEntrepreneur, CharacterTitle::Planegazer];
                assert_eq!(titles.map(CharacterTitle::id), [3, 89, 91]);
                let now = 1_800_000_000_000;
                for (stage, discovered, eligible) in [
                    (0, &[11, 21, 999][..], &[][..]),
                    (1, &[11, 12, 21][..], &[89][..]),
                    (2, &[11, 12, 21, 31][..], &[89][..]),
                    (3, &[11, 12, 21, 31, 41][..], &[3, 89, 91][..]),
                ] {
                    seed_exploration(&h, discovered).await?;
                    if stage >= 2 {
                        let completed = (stage == 3).then_some(2_i32);
                        sqlx::query(
                            "INSERT INTO game_character_quest_states(character_id,quest_key,pinned_content_revision,definition_hash,started_character_revision,completed_character_revision,committed_character_revision)
                             VALUES(encode($1,'hex')::uuid,'oteryn:quest.opticording_sphere_quest','content-1',$2,2,$3::integer,2)
                             ON CONFLICT(character_id,quest_key) DO UPDATE SET completed_character_revision=EXCLUDED.completed_character_revision",
                        ).bind(id(41).as_slice()).bind([0_u8; 32].as_slice()).bind(completed)
                            .execute(&h.pool).await?;
                    }
                    for title in titles {
                        let outcome = h.root.qualify_and_unlock_character_title(
                            &authority, &h.node, fence, title, now, None, Some(&table),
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
                            &authority, &h.node, fence, Some(CharacterTitle::Planegazer), now,
                        ).await.map_err(debug)?, 1);
                    }
                    let state = h.root.read_and_requalify_character_titles(
                        &authority, &h.node, fence, fence.character_id, now, None, Some(&table),
                    ).await.map_err(debug)?;
                    assert_eq!(state.earned.iter().map(|(title, _)| title.id()).collect::<Vec<_>>(), eligible);
                    assert_eq!(state.selected.map(CharacterTitle::id), (stage == 3).then_some(91));
                }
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

fn discovery_table() -> TestResult<oteryn_world_bundle::subarea::Table> {
    let areas = [
        (1, None),
        (2, None),
        (3, None),
        (4, None),
        (11, Some(1)),
        (12, Some(1)),
        (21, Some(2)),
        (31, Some(3)),
        (41, Some(4)),
    ]
    .map(|(id, parent)| {
        json!({
            "id": id, "key": format!("p12a.{id}"), "name": format!("Area {id}"), "parent": parent,
            "source_record_sha256": "fixture", "town_id": null, "hometown": false, "temple": null
        })
    });
    Ok(serde_json::from_value(json!({
        "default_town": null, "client_version": "15.30", "candidate_sha256": "fixture",
        "masks": [], "runs": [], "areas": areas
    }))?)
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
