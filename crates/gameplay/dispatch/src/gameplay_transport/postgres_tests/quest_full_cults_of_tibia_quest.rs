//! Fandom's suggested opening up to Tigo's missing Barkless trial admission.
//! Prepare level 8, Premium and travel to Feyrist. No items or quest state are seeded.
use super::classic_quests_fixtures::{install_positions, talk};
use super::fixture::{Harness, id};
use super::quest_world_callbacks_fixtures::scenario::quest_npc_scenario;
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use serde_json::Value;
use std::{collections::BTreeMap, time::Instant};

const NAME: &str = "cults_of_tibia_assignments_before_barkless_trials";
const PREFIX: &str = super::questpc2_gerimor_fixtures::PREFIX;

async fn check_tracks(h: &Harness, expected: &BTreeMap<String, i64>) -> TestResult {
    let rows = sqlx::query_as::<_, (String, i64)>(
        "SELECT track_key,value FROM game_character_quest_tracks
         WHERE character_id=encode($1,'hex')::uuid AND starts_with(track_key,$2)",
    )
    .bind(id(41).as_slice())
    .bind(PREFIX)
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(&rows.into_iter().collect::<BTreeMap<_, _>>(), expected);
    Ok(())
}

fn contact() -> TestResult<(String, Position)> {
    let program: Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/dialogues/quest-rules-supplemental/questpc2-gerimor.json"
    )))?;
    let npc = program["rules"][0]["npc"]
        .as_str()
        .ok_or("assignment NPC")?;
    let placements: Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/world/npc-placements/placements-00000-00055.json"
    )))?;
    let row = placements["records"]
        .as_array()
        .ok_or("placements")?
        .iter()
        .find(|r| r["declaration"]["npc"] == npc)
        .ok_or("Gerimor placement")?;
    let mut at: Position = serde_json::from_value(row["declaration"]["cell"].clone())?;
    at.floor = -at.floor;
    Ok((npc.to_owned(), at))
}

async fn play(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    let (key, at) = contact()?;
    let [npc] = install_positions(owner, a, [&key], [at]).await?;
    let mut expected = BTreeMap::new();
    talk(owner, a, npc, 100, "hi").await?;
    super::questpc2_oldrak_fixtures::unoffered_yes(owner, a, npc, 101).await?;
    check_tracks(h, &expected).await?;

    // Crystal 201189f8 gerimor.lua:255-340, 411-425. Follow the spoiler's cult order.
    for (index, (word, track)) in [
        ("barkless", "barkless"),
        ("misguided", "misguided"),
        ("prosperity", "mot_a"),
        ("orcs", "orcs"),
        ("life", "life"),
        ("minotaurs", "minotaurs"),
        ("humans", "humans"),
    ]
    .into_iter()
    .enumerate()
    {
        let cmd = 110 + 3 * u64::try_from(index)?;
        let menu = talk(owner, a, npc, cmd, "mission").await?;
        assert!(
            menu.iter()
                .any(|s| s.to_lowercase().contains(&format!("{{{word}}}"))),
            "{menu:?}"
        );
        let offer = talk(owner, a, npc, cmd + 1, word).await?;
        assert!(!offer.is_empty(), "{word}");
        check_tracks(h, &expected).await?;
        let reply = talk(owner, a, npc, cmd + 2, "yes").await?;
        assert!(
            reply.iter().any(|s| s.starts_with("Very nice!")),
            "{word}: {reply:?}"
        );
        expected.insert(format!("{PREFIX}questline"), 1);
        expected.insert(format!("{PREFIX}{track}/mission"), 1);
        check_tracks(h, &expected).await?;
    }

    // Reporting without defeating Ravenous Hunger must neither pay nor advance the mission.
    talk(owner, a, npc, 140, "mission").await?;
    talk(owner, a, npc, 141, "barkless").await?;
    let reply = talk(owner, a, npc, 142, "yes").await?;
    assert!(
        reply
            .iter()
            .any(|s| s.starts_with("You have not finished your work yet.")),
        "{reply:?}"
    );
    check_tracks(h, &expected).await?;
    let receipts: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_quest_receipts")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(receipts, 7);
    Ok(())
}

#[test]
fn cults_of_tibia_assignments_before_barkless_trials() -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    let start = Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(NAME, 256 << 20, || {
            let (_, at) = contact()?;
            quest_npc_scenario(at, Some(8), true, 16, |owner, a, h| {
                Box::pin(play(owner, a, h))
            })
        });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}
