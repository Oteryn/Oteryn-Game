//! Fandom's Gerimor-first route through the first local contact, Tigo.
//! Prepare minimum level, Premium and NPC proximity (skip travel to Feyrist
//! and Ab'Dendriel). No items, quest state or boss credits are prepared.
use super::{
    TestResult,
    classic_quests_fixtures::{install, talk},
    fixture::Harness,
    quest_world_callbacks_fixtures::scenario::quest_npc_scenario,
    rottin_rewards_fixtures::experience,
};
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use std::{collections::BTreeMap, time::Instant};

/// What a player says and every line of the answer, Crystal data-global/npc/tigo.lua:59-98.
const TIGO: &[(&str, &[&str])] = &[
    (
        "hi",
        &[
            "There, there initiate. You will now become one of us, as so many before you. One of the {Barkless}. Walk with us and you will walk tall my friend.",
        ],
    ),
    (
        "barkless",
        &[
            "You are now one of us. Learn to endure this world's suffering in every facet and take delight in the soothing eternity that waits for the {purest} of us on the other side.",
        ],
    ),
    (
        "purest",
        &[
            "Purification is but one of the difficult steps on your way to the other side. The {trial} of tar, sulphur and ice.",
        ],
    ),
    (
        "trial",
        &[
            "The trial consists of three steps. The trial of tar, where you will suffer unbearable heat and embrace the stigma of misfortune. ...",
            "The trial of sulphur, where you will bathe in burning sulphur and embrace the stigma of vanity. Then, there is the trial of purification. The truest of us will be purified to face judgement from the {Penitent}.",
            "To purge your soul, your body will have to be near absolute zero, the point where life becomes impossible. ...",
            "Something about you is different.  I know that you will find a way to return even if you should die during the purification. And if you do... Leiden will become aware of you and retreat. ...",
            "If he does, follow him into his own chambers. Barkless are neither allowed to go near the throne room, aside from being judged, nor can we actually enter it.",
            "He should be easy to defeat with his back to the wall, find him - and delvier us from whatever became of the Penitent.",
        ],
    ),
];

async fn progress(h: &Harness, quest: &str) -> TestResult<BTreeMap<String, i64>> {
    let rows = sqlx::query_as::<_, (String, i64)>(
        "SELECT track_key, value FROM game_character_quest_tracks
         WHERE quest_key=$1 AND character_id=encode($2,'hex')::uuid AND value<>0",
    )
    .bind(quest)
    .bind(super::fixture::id(41).as_slice())
    .fetch_all(&h.pool)
    .await?;
    Ok(rows.into_iter().collect())
}

#[test]
fn gerimor_to_barkless_trials() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    const NAME: &str = "gerimor-to-barkless-trials";
    let start = Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(NAME, 256 << 20, || {
            let placements: serde_json::Value = serde_json::from_str(include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../content/world/npc-placements/placements-00000-00055.json"
            )))?;
            let cell = placements["records"]
                .as_array()
                .ok_or("placements")?
                .iter()
                .map(|row| &row["declaration"])
                .find(|row| row["npc"] == "oteryn:npc.gerimor")
                .ok_or("Gerimor")?;
            let mut at: Position = serde_json::from_value(cell["cell"].clone())?;
            at.floor = -at.floor;
            at.y -= 1;
            quest_npc_scenario(at, Some(8), true, 16, |owner, a, h| {
                Box::pin(async move {
                    let facts: serde_json::Value = serde_json::from_str(include_str!(concat!(
                        env!("CARGO_MANIFEST_DIR"),
                        "/../../../content/quests/mechanic-facts/cults-of-tibia.json"
                    )))?;
                    let quest = facts["quest"].as_str().ok_or("quest")?;
                    let prefix = facts["mission"]
                        .as_str()
                        .and_then(|key| key.strip_suffix("barkless/mission"))
                        .ok_or("Barkless track")?;
                    let [gerimor, tigo] =
                        install(owner, a, ["oteryn:npc.gerimor", "oteryn:npc.tigo"]).await?;
                    let before = experience(h).await?;
                    let mut expected = BTreeMap::new();
                    talk(owner, a, gerimor, 100, "hi").await?;
                    super::questpc2_oldrak_fixtures::unoffered_yes(owner, a, gerimor, 101).await?;
                    assert_eq!(progress(h, quest).await?, expected);
                    let mut id = 110;
                    for (word, track) in [
                        ("barkless", "barkless"),
                        ("misguided", "misguided"),
                        ("prosperity", "mot_a"),
                        ("orcs", "orcs"),
                        ("life", "life"),
                        ("minotaurs", "minotaurs"),
                        ("humans", "humans"),
                    ] {
                        let menu = talk(owner, a, gerimor, id, "mission").await?;
                        assert!(menu.iter().any(|s| s.to_lowercase().contains(word)));
                        let offer = talk(owner, a, gerimor, id + 1, word).await?;
                        assert!(!offer.is_empty(), "{word}");
                        assert_eq!(progress(h, quest).await?, expected);
                        let reply = talk(owner, a, gerimor, id + 2, "yes").await?;
                        assert!(
                            reply.iter().any(|s| s.starts_with("Very nice!")),
                            "{word}: {reply:?}"
                        );
                        expected.insert(format!("{prefix}questline"), 1);
                        expected.insert(format!("{prefix}{track}/mission"), 1);
                        assert_eq!(progress(h, quest).await?, expected, "{word}");
                        id += 3;
                    }
                    // Reporting before killing Ravenous Hunger cannot settle the assignment.
                    talk(owner, a, gerimor, id, "mission").await?;
                    talk(owner, a, gerimor, id + 1, "barkless").await?;
                    let pending = talk(owner, a, gerimor, id + 2, "yes").await?;
                    assert!(
                        pending
                            .iter()
                            .any(|s| s.starts_with("You have not finished your work yet."))
                    );
                    assert_eq!(progress(h, quest).await?, expected);
                    let receipts: i64 = sqlx::query_scalar(
                        "SELECT count(*) FROM game_character_quest_receipts
                             WHERE quest_key=$1 AND character_id=encode($2,'hex')::uuid",
                    )
                    .bind(quest)
                    .bind(super::fixture::id(41).as_slice())
                    .fetch_one(&h.pool)
                    .await?;
                    assert_eq!(receipts, 7, "one receipt per confirmed assignment");
                    talk(owner, a, gerimor, id + 3, "bye").await?;
                    // Crystal 201189f8 data-global/npc/tigo.lua:58-100. Every line of his replies,
                    // and the trial door that the first word opens (tigo.lua:80-82).
                    for (offset, (word, lines)) in TIGO.iter().enumerate() {
                        let reply =
                            talk(owner, a, tigo, 200 + u64::try_from(offset)?, word).await?;
                        for line in *lines {
                            assert!(
                                reply.iter().any(|said| said == line),
                                "Tigo {word}: expected {line:?}, seen {reply:?}"
                            );
                        }
                        let door = progress(h, quest)
                            .await?
                            .get(&format!("{prefix}barkless/trial_access_door"))
                            .copied();
                        let expected = (offset > 0).then_some(1);
                        assert_eq!(door, expected, "trial access door after Tigo {word}");
                    }
                    assert_eq!(
                        experience(h).await?,
                        before,
                        "no XP before a completed report"
                    );
                    let state = progress(h, quest).await?;
                    assert_eq!(state.get(&format!("{prefix}barkless/mission")), Some(&1));
                    eprintln!(
                        "CULTS_POSTGRES assignments=7 trial_access_door={:?}",
                        state.get(&format!("{prefix}barkless/trial_access_door"))
                    );
                    Ok(())
                })
            })
        });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}
