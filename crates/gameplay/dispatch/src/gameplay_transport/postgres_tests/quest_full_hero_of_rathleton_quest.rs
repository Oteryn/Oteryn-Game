//! Slice. The Pipe, shared chamber and personal investigation use separate maps
//! and fresh characters. Only the personal route reaches a chest in this test.
use super::classic_quests_fixtures::{install_with_offsets, talk};
use super::fixture::{Harness, debug, id};
use super::quest_world_callbacks_fixtures as world;
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::unique_eligible;
use oteryn_gameplay_quests::quest::world_callbacks::{self, Position};
use std::time::Instant;

const PIPE: &str = "oteryn:npc.strange_pipe";
const NAME: &str = "hero-of-rathleton-slice";

#[test]
fn hero_of_rathleton_pipe_and_investigation_slice() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(NAME, 256 << 20, || {
            let pipe = super::npc_placement_fixtures::published(PIPE)?.ok_or("Pipe placement")?;
            let cell = |key: &str| pipe["cell"][key].as_u64().ok_or("Pipe cell");
            let at = Position {
                x: cell("x")?.try_into()?,
                y: cell("y")?.try_into()?,
                floor: -i8::try_from(cell("floor")?)?,
            };
            world::scenario::quest_npc_scenario(at, None, true, 16, |owner, player, h| {
                Box::pin(opening(owner, player, h))
            })?;
            let entry = world_callbacks::load()
                .map_err(debug)?
                .into_iter()
                .find(|row| row.key == "oteryn:quest-callback/questpc7-hero-entry")
                .and_then(|row| row.selector.position)
                .ok_or("investigation entry")?;
            // Both exercise the evidence and dungeon steps. The first refuses an
            // unpowered portal, then powers all eight machines and enters.
            world::scenario("questpc7-hero-shared", entry, false)?;
            // Premature chest, ten kills, Maxxen, Premium refusal, exact loot,
            // achievement, completion and rejected replay.
            world::scenario("questpc7-hero", entry, false)
        });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn opening(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    player: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    let [pipe, second, third, fourth] = install_with_offsets(
        owner,
        player,
        [
            PIPE,
            "oteryn:npc.strange_pipe_1",
            "oteryn:npc.strange_pipe_2",
            "oteryn:npc.strange_pipe_3",
        ],
        Some([(0, 1), (1, 0), (0, -1), (-1, 0)]),
    )
    .await?;
    let callbacks = world_callbacks::load().map_err(debug)?;
    let access = callbacks
        .iter()
        .find(|row| row.key == "oteryn:quest-callback/hero-shared-access")
        .ok_or("shared access")?;
    let door = access
        .storage
        .iter()
        .find(|s| s.track.ends_with("/access_door"))
        .ok_or("Pipe door")?;
    let state = || async {
        let tracks = sqlx::query_as::<_, (String, i64)>(
            "SELECT track_key, value FROM game_character_quest_tracks
             WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2",
        )
        .bind(id(41).as_slice())
        .bind(&access.quest)
        .fetch_all(&h.pool)
        .await?;
        Ok::<std::collections::BTreeMap<_, _>, sqlx::Error>(tracks.into_iter().collect())
    };
    use super::full_world_support::journey_quest_line;
    use oteryn_gameplay_quests::quest::{
        loader::load_embedded_quest_state, log::loader::load_embedded_quest_log,
    };
    let lowered = load_embedded_quest_state("content-1").map_err(debug)?;
    let journal = load_embedded_quest_log(&lowered)?.content;
    owner.quest_log_content = Some(
        crate::gameplay_transport::quest_log::QuestLogLines::new(journal)
            .ok_or("journal bounds")?,
    );
    assert!(
        journey_quest_line(owner, player, &access.quest)
            .await?
            .1
            .is_none()
    );
    let before = state().await?;
    assert!(
        unique_eligible([access], &before, None).is_none(),
        "door before greeting"
    );
    for (i, (word, hint)) in [
        ("hi", "Greeting, adventurers."),
        ("importance", "madman"),
        ("madman", "laboratory"),
        ("laboratory", "years"),
        ("years", "way"),
        ("way", "machines"),
        ("allies", "guardian"),
        ("guardian", "plan"),
        ("plan", "enraged"),
        ("enraged", "tentacles"),
    ]
    .into_iter()
    .enumerate()
    {
        let lines = talk(owner, player, pipe, 1 + u64::try_from(i)?, word).await?;
        assert!(
            lines.iter().any(|line| line.contains(hint)),
            "{word}: {lines:?}"
        );
        let tracks = state().await?;
        assert_eq!(tracks.get(&door.track), Some(&1));
        assert!(
            unique_eligible([access], &tracks, None).is_some(),
            "Pipe opens the quest door without the alternate investigation"
        );
    }
    let (_, line) = journey_quest_line(owner, player, &access.quest).await?;
    let line = line.ok_or("Pipe must start the journal")?;
    assert!(!line.completed);
    assert_eq!(line.missions[0].text, "A voice in the darkness");
    talk(owner, player, pipe, 11, "bye").await?;
    for (i, (npc, hint)) in [
        (second, "Defeating that beast"),
        (third, "impressed by your progress"),
        (fourth, "Maxxen's lair"),
    ]
    .into_iter()
    .enumerate()
    {
        let command = 20 + u64::try_from(i)? * 10;
        let greeting = talk(owner, player, npc, command, "hi").await?;
        assert!(
            greeting.iter().any(|line| line.contains(hint)),
            "{greeting:?}"
        );
        talk(owner, player, npc, command + 1, "bye").await?;
        assert_eq!(talk(owner, player, npc, command, "hi").await?, greeting);
        talk(owner, player, npc, command + 2, "bye").await?;
    }
    assert_eq!(
        journey_quest_line(owner, player, &access.quest).await?.1,
        Some(line)
    );
    Ok(())
}
