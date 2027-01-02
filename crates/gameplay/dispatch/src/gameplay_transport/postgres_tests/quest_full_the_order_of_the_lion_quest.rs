//! Opening slice, from the daytime miller to the refusal without the ledger and the map.
//! Level 250 and Premium come from the Fandom quest infobox. No items or progress seeded.
use super::TestResult;
use super::classic_quests_fixtures::{install_positions, talk};
use super::fixture::{Harness, debug, id};
use super::quest_world_callbacks_fixtures::scenario::quest_npc_scenario;
use crate::content::{NpcDataCatalogue, npc_catalogue_preproduction_limits};
use crate::gameplay_transport::npc_talk::NpcTalkBook;
use oteryn_gameplay_quests::quest::{hero_of_bounac as lion, world_callbacks::Position};
use std::{sync::Arc, time::Instant};

fn miller() -> TestResult<(String, Position)> {
    let speaker: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/npcs/talk/r4_the_order_of_the_lion.json"
    ))?;
    let npc = speaker["npcs"][0]["npc"].as_str().ok_or("miller")?;
    let spawns: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/npcs/timed-spawns.json"
    ))?;
    let row = spawns["spawns"]
        .as_array()
        .ok_or("timed spawns")?
        .iter()
        .find(|row| row[0] == npc && row[2] == "Day")
        .ok_or("daytime miller")?;
    let (x, y, z): (u16, u16, i8) = serde_json::from_value(row[1]["Fixed"].clone())?;
    Ok((npc.to_owned(), Position { x, y, floor: -z }))
}

async fn assert_unstarted(h: &Harness) -> TestResult {
    let tracks: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_quest_tracks
         WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2",
    )
    .bind(id(41).as_slice())
    .bind(lion::QUEST)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(tracks, 0, "no eastern or southern access before acceptance");
    Ok(())
}

async fn progress(h: &Harness, name: &str) -> TestResult<Option<i64>> {
    let track =
        format!("oteryn:quest-progress/crystalserver/quest/u12_40/the_order_of_the_lion/{name}");
    Ok(sqlx::query_scalar(
        "SELECT value FROM game_character_quest_tracks
         WHERE character_id=encode($1,'hex')::uuid AND track_key=$2",
    )
    .bind(id(41).as_slice())
    .bind(track)
    .fetch_optional(&h.pool)
    .await?)
}

#[test]
fn lion_evrard_opening_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        lion::QUEST,
        256 << 20,
        || {
            quest_npc_scenario(miller()?.1, Some(250), true, 16, |owner, admitted, h| {
                Box::pin(async move {
                    let (npc, at) = miller()?;
                    let [evrard] = install_positions(owner, admitted, [&npc], [at]).await?;
                    // install_positions adds its keys to native NPCs. Require the real talk row
                    // to open focus even without the fixture's extra admission.
                    let catalogue = NpcDataCatalogue::load(
                        std::path::Path::new(concat!(
                            env!("CARGO_MANIFEST_DIR"),
                            "/../../../content"
                        )),
                        std::ffi::OsStr::new("world"),
                        npc_catalogue_preproduction_limits(),
                    )
                    .map_err(debug)?;
                    let model = catalogue.service_model_for_project().map_err(debug)?;
                    let book = NpcTalkBook::from_model(&model);
                    assert!(book.get(&npc).is_some());
                    owner.states.chat.install_npc_talk(Arc::new(book));
                    assert_unstarted(h).await?;
                    let greeting = talk(owner, admitted, evrard, 601, "hi").await?;
                    assert_eq!(greeting, ["Greetings. Can I help you, traveller?"]);
                    // A premature report without the assignment or documents must not open the south.
                    let report = talk(owner, admitted, evrard, 602, "news").await?;
                    assert!(report.is_empty(), "{report:?}");
                    assert_unstarted(h).await?;
                    talk(owner, admitted, evrard, 603, "bye").await?;
                    let again = talk(owner, admitted, evrard, 604, "hi").await?;
                    assert_eq!(again, greeting);
                    // Crystal evrard_the_miller.lua:64-83: the first yes only explains the errand.
                    let errand = talk(owner, admitted, evrard, 605, "yes").await?;
                    assert_eq!(errand.len(), 4, "{errand:?}");
                    assert!(errand[0].starts_with("Alright, look."), "{errand:?}");
                    assert_unstarted(h).await?;
                    let accepted = talk(owner, admitted, evrard, 606, "yes").await?;
                    assert_eq!(accepted.len(), 1, "{accepted:?}");
                    assert!(accepted[0].starts_with("Good, now go."), "{accepted:?}");
                    assert_eq!(progress(h, "evrard").await?, Some(1));
                    assert_eq!(progress(h, "access_eastern_side").await?, Some(1));
                    // Without the ledger and the map the southern route stays closed.
                    let news = talk(owner, admitted, evrard, 607, "news").await?;
                    assert_eq!(
                        news,
                        ["What about the small errand I mentioned? Did you get the stuff?"]
                    );
                    let missing = talk(owner, admitted, evrard, 608, "yes").await?;
                    assert_eq!(
                        missing,
                        [
                            "You haven't brought both items yet. I need the ledger AND the map from that camp."
                        ]
                    );
                    assert_eq!(progress(h, "evrard").await?, Some(1));
                    assert_ne!(progress(h, "access_southern_side").await?, Some(1));
                    eprintln!("LION_EVRARD_POSTGRES_REACHED {}", lion::QUEST);
                    Ok(())
                })
            })
        },
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED {} duration={:?} success={}",
        lion::QUEST,
        start.elapsed(),
        result.is_ok()
    );
    result
}
