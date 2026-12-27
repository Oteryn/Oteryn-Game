//! Crystal 201189f8 henricus.lua and the five guards, Fandom Interrogation and Eclipse.
//! Stop at Uzon: the gated eclipse flight is retained as source evidence only.
use super::{
    TestResult,
    classic_quests_fixtures::{install_with_offsets, talk},
    fixture::{Harness, id},
    m39_bone_journey_fixtures::carried,
    qengine_rewards_fixtures::talk_outcome,
    quest_world_callbacks_fixtures::npc_scenario,
};
use oteryn_gameplay_quests::quest::{reward_callbacks, world_callbacks::Position};
use std::time::Instant;

async fn track(h: &Harness, quest: &str, suffix: &str) -> TestResult<i64> {
    let key = format!("oteryn:quest-progress/quest/u8_2/the_inquisition_quest/{suffix}");
    Ok(sqlx::query_scalar::<_,i64>(
        "SELECT value FROM game_character_quest_tracks WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2 AND track_key=$3"
    ).bind(id(41).as_slice()).bind(quest).bind(key).fetch_optional(&h.pool).await?.unwrap_or_default())
}

#[test]
fn inquisition_interrogation_to_eclipse_flight() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let name = "inquisition-interrogation-to-eclipse";
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(name, 256 << 20, || {
            // Ordinary NPC staging cell from acquisition_routes. Only NPC proximity is prepared.
            let at = Position {
                x: 33294,
                y: 31677,
                floor: -15,
            };
            npc_scenario(at, |owner, admitted, h| {
                Box::pin(async move {
                    let callbacks = reward_callbacks::load()?;
                    let eclipse = callbacks
                        .iter()
                        .find(|c| c.key == "oteryn:quest-reward/inquisition-eclipse-start")
                        .ok_or("Eclipse assignment")?;
                    let quest = eclipse.quest.as_str();
                    assert_eq!(quest, "oteryn:quest.the_inquisition_quest");
                    let [henricus, walter, kulag, grof, miles, tim, uzon] = install_with_offsets(
                        owner,
                        admitted,
                        [
                            &eclipse.npc,
                            "oteryn:npc.walter_the_guard",
                            "oteryn:npc.kulag_the_guard",
                            "oteryn:npc.grof_the_guard",
                            "oteryn:npc.miles_the_guard",
                            "oteryn:npc.tim_the_guard",
                            "oteryn:npc.uzon",
                        ],
                        Some([(-1, -1), (0, -1), (1, -1), (-1, 1), (0, 1), (1, 1), (1, 0)]),
                    )
                    .await?;
                    let mut command = admitted.continuity.next_command_id;
                    macro_rules! say {
                        ($npc:expr,$word:expr) => {{
                            let lines = talk(owner, admitted, $npc, command, $word).await?;
                            command += 1;
                            lines
                        }};
                    }
                    say!(henricus, "hi");
                    assert!(
                        say!(henricus, "mission")
                            .iter()
                            .any(|s| s.contains("join the inquisition"))
                    );
                    say!(henricus, "yes");
                    assert_eq!(track(h, quest, "questline").await?, 1);
                    assert!(
                        say!(henricus, "mission")
                            .iter()
                            .any(|s| s.contains("field guide"))
                    );
                    assert_eq!(track(h, quest, "mission01").await?, 1);
                    say!(henricus, "report");
                    assert!(
                        say!(henricus, "yes")
                            .iter()
                            .any(|s| s == "You haven't done your mission yet.")
                    );
                    assert_eq!(track(h, quest, "questline").await?, 2);
                    assert_eq!(track(h, quest, "mission01").await?, 1);
                    say!(henricus, "bye");

                    let long = &["authorities", "avoided", "gods would allow"][..];
                    let short = &["authorities"][..];
                    for (i, (npc, flag, questions)) in [
                        (walter, "walter_guard", long),
                        (kulag, "kulag_guard", short),
                        (grof, "grof_guard", short),
                        (
                            miles,
                            "miles_guard",
                            &[
                                "foresight of the authorities",
                                "also for the gods",
                                "trouble will arise in the near future",
                            ][..],
                        ),
                        (tim, "tim_guard", long),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        say!(npc, "hi");
                        say!(npc, "trouble");
                        for question in questions {
                            assert!(!say!(npc, question).is_empty(), "{flag}: {question}");
                        }
                        assert_eq!(track(h, quest, flag).await?, 1, "{flag}");
                        assert_eq!(track(h, quest, "mission01").await?, i64::try_from(i)? + 2);
                        say!(npc, "bye");
                    }
                    say!(henricus, "hi");
                    say!(henricus, "report");
                    say!(henricus, "yes");
                    assert_eq!(track(h, quest, "mission01").await?, 7);
                    assert_eq!(track(h, quest, "questline").await?, 3);
                    assert_eq!(carried(h, 133).await?, 0);
                    assert!(say!(henricus, "mission").iter().any(|s| s.contains("Uzon")));
                    assert_eq!(track(h, quest, "mission02").await?, 1);
                    assert_eq!(track(h, quest, "questline").await?, 4);
                    assert_eq!(carried(h, 133).await?, 1);
                    let replay =
                        talk_outcome(owner, admitted, henricus, command, "mission").await?;
                    command += 1;
                    assert!(!replay.inventory_changed);
                    assert_eq!(carried(h, 133).await?, 1);
                    assert_eq!(track(h, quest, "questline").await?, 4);
                    say!(henricus, "bye");
                    say!(uzon, "hi");
                    let flight = talk_outcome(owner, admitted, uzon, command, "eclipse").await?;
                    eprintln!(
                        "Uzon eclipse: {:?} {:?}",
                        flight.disposition,
                        flight.conversation.map(|c| c.lines)
                    );
                    assert_eq!(track(h, quest, "mission02").await?, 1);
                    Ok(())
                })
            })
        });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {name} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}
