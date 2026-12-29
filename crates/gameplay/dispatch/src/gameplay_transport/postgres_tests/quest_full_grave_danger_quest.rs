//! Fandom Grave Danger Quest/Spoiler and Crystal 201189f8 jack_springer.lua.
//! Slice before the city graves. Jack's twelve individual tracks are distinct
//! from the selected spectral trail's survey counter.
use super::{
    AdmittedSession, ComposedFreshAdmission, TestResult,
    classic_quests_fixtures::{install_positions, talk},
    fixture::Harness,
    m39_bone_journey_fixtures::carried,
    quest_world_callbacks_fixtures::{callback, scenario::quest_npc_scenario},
    questpc7_ferumbras_fixtures::value,
    questpc8_trader::{prepare_item, trade_intent},
};
use oteryn_gameplay_quests::quest::{grave_danger as grave, world_callbacks::Position};
use oteryn_protocol_oteryn::npc_service::{NpcIntentDisposition, NpcTradeSide};
use std::time::Instant;

fn jack_position() -> TestResult<Position> {
    let row = super::npc_placement_fixtures::published(grave::NPC)?.ok_or("Jack Springer")?;
    let part = |key: &str| row["cell"][key].as_i64().ok_or("NPC coordinate");
    Ok(Position {
        x: u16::try_from(part("x")?)?,
        y: u16::try_from(part("y")?)?,
        floor: i8::try_from(-part("floor")?)?,
    })
}

#[test]
fn jack_springer_to_potent_holy_water_slice() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "grave-danger-start",
        256 << 20,
        || {
            let entry = callback("questpc7-grave-entry")?;
            let gate = entry.requirements.as_ref().ok_or("grave eligibility")?;
            assert_eq!((gate.min_level, gate.premium), (250, true));
            // Prepare level, Premium and the tile north of Jack.
            let mut at = jack_position()?;
            at.y -= 1;
            quest_npc_scenario(at, Some(gate.min_level), gate.premium, 16, |owner, a, h| {
                Box::pin(play(owner, a, h))
            })
        },
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED grave-danger-start duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn play(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    super::qd_world_fixtures::select_talk_capabilities(owner, a, &[3, 4, 6, 11, 15, 18, 25])?;
    let [jack] = install_positions(owner, a, [grave::NPC], [jack_position()?]).await?;
    assert_eq!(value(owner, a, grave::QUESTLINE).await?, -1);
    talk(owner, a, jack, 70, "hi").await?;
    // Follow the Lich Knights transcript through the highlighted topics.
    let mut more = None;
    let mut topic = String::from("discuss");
    for command in 71..=93 {
        let lines = talk(owner, a, jack, command, &topic).await?;
        if topic == "more" {
            more = lines.first().cloned();
        }
        let last = lines.last().ok_or("missing Jack reply")?;
        topic = last
            .rsplit_once('{')
            .and_then(|(_, tail)| tail.split_once('}'))
            .ok_or_else(|| format!("missing next topic after {topic}"))?
            .0
            .to_owned();
    }
    assert_eq!(topic, "late");
    let start = talk(owner, a, jack, 101, "late").await?;
    assert!(start.iter().any(|s| s.contains("very potent holy water")));
    assert_eq!(value(owner, a, grave::QUESTLINE).await?, 1);
    let report = talk(owner, a, jack, 102, "report").await?;
    assert!(
        report
            .iter()
            .any(|s| s.contains("Sadly, I have no news yet"))
    );
    let locations = talk(owner, a, jack, 103, "locations").await?;
    assert!(locations.iter().any(|s| s.contains("twelve graves")));
    talk(owner, a, jack, 104, "late").await?;
    let receipts: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_quest_receipts WHERE transition_key=$1",
    )
    .bind(grave::START)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(receipts, 1, "repeating late cannot restart the quest");
    let tracks: Vec<i64> = sqlx::query_scalar(
        "SELECT value FROM game_character_quest_tracks
         WHERE track_key LIKE 'oteryn:quest-progress/quest/u12_20/grave_danger/graves/%'",
    )
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(tracks, vec![1; 12]);
    assert_eq!(value(owner, a, grave::QUESTLINE).await?, 1);
    assert_ne!(value(owner, a, grave::DOOR).await?, 1);
    assert_ne!(value(owner, a, grave::OUTFIT).await?, 1);
    let grants: (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_account_appearance_unlocks
                 WHERE unlock_key LIKE 'oteryn:outfit.hand_of_the_inquisition/quest-grant/%'),
                (SELECT count(*) FROM game_account_achievements
                 WHERE achievement_key='oteryn:achievement/inquisition_s_hand')",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(grants, (0, 0), "early report must grant neither reward");
    // Supply just one platinum coin. The production shop must deliver the vial.
    prepare_item(owner, a, 3035, 1, 610).await?;
    let intent = trade_intent(
        owner,
        jack,
        grave::NPC,
        "oteryn:item.tibia.i31612",
        NpcTradeSide::Buy,
    )
    .await?;
    assert_eq!((intent.quantity, intent.expected_unit_price), (1, 100));
    assert_eq!(carried(h, 31612).await?, 0);
    let next = a.continuity.next_command_id;
    assert_eq!(
        super::grizzly_npc_fixtures::wire::trade(owner, a, h, next, &intent, None, false).await?,
        [NpcIntentDisposition::Ok]
    );
    assert_eq!(carried(h, 3035).await?, 0);
    assert_eq!(carried(h, 31612).await?, 1);
    assert!(
        more.ok_or("missing more reply")?
            .ends_with("recruit this creature. ...")
    );
    Ok(())
}
