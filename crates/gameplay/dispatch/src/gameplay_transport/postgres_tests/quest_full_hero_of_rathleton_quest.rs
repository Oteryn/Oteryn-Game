//! Slice. The Pipe, shared chamber and personal investigation use separate maps
//! and fresh characters. Only the personal route reaches a chest in this test.
use super::classic_quests_fixtures::{install, talk};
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
    let [pipe] = install(owner, player, [PIPE]).await?;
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
    let rank = access
        .storage
        .iter()
        .find(|s| s.track.ends_with("/rathleton/rank"))
        .ok_or("Squire gate")?;
    assert!(door.read_only && rank.read_only);
    let grants = || {
        sqlx::query_scalar::<_,i64>("SELECT count(*) FROM game_character_quest_tracks WHERE character_id=encode($1,'hex')::uuid AND track_key=$2 AND value=1").bind(id(41).to_vec()).bind(&door.track).fetch_one(&h.pool)
    };
    assert_eq!(grants().await?, 0);
    for (i, (word, hint)) in [
        ("hi", "Greetings"),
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
        assert_eq!(grants().await?, 1);
    }
    // Probe the production selector independently of character state. No
    // Rathleton progress is installed on the test character.
    let mut eligible = access
        .storage
        .iter()
        .map(|s| (s.track.clone(), s.minimum))
        .collect::<std::collections::BTreeMap<_, _>>();
    assert!(unique_eligible([access], &eligible, None).is_some());
    eligible.insert(rank.track.clone(), 3);
    assert!(unique_eligible([access], &eligible, None).is_none());
    eligible.insert(rank.track.clone(), 4);
    eligible.remove(&door.track);
    assert!(unique_eligible([access], &eligible, None).is_none());
    Ok(())
}
