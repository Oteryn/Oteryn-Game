//! The published world has no Party Skeleton spawn for the next lesson.
//! Keep this slice on the real map, without injecting a target or advancing a track.
use super::TestResult;
use super::classic_quest_native_fixtures::walkable;
use super::classic_quests_fixtures::install_positions;
use super::npc_placement_fixtures::published;
use super::qh_authored_cases_fixtures::framed_talk_with;
use super::the_way_of_the_monk_journey_fixtures::{self as journey, Journey};
use oteryn_gameplay_quests::quest::{
    authored_bindings::{Bindings, Trigger},
    world_callbacks::Position,
};
use oteryn_protocol_oteryn::npc_service::{CAPABILITY_NPC_SERVICE_V1, NpcIntentDisposition};

const QUEST: &str = "oteryn:quest.authored.child_of_destiny_quest";

fn placement(npc: &str) -> TestResult<Position> {
    let row = published(npc)?.ok_or("festival NPC placement")?;
    let part = |key: &str| row["cell"][key].as_i64().ok_or("festival coordinate");
    Ok(Position {
        x: u16::try_from(part("x")?)?,
        y: u16::try_from(part("y")?)?,
        floor: i8::try_from(-part("floor")?)?,
    })
}

async fn approach(j: &Journey<'_, '_, '_>, npc: Position) -> TestResult {
    use oteryn_protocol_oteryn::world_spatial::StepDirection::{East, North, South, West};
    let at = [South, North, East, West]
        .into_iter()
        .filter_map(|direction| super::quest_journey_document_fixtures::toward(npc, direction))
        .find(|p| walkable(&j.owner, *p))
        .ok_or("walkable festival approach")?;
    j.seat(at).await?;
    assert_eq!(j.position().await?, at);
    Ok(())
}

#[test]
fn child_of_destiny_starts_once_and_refuses_early_provisions() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let bindings = Bindings::parse(include_bytes!(
        "../../../../../../content/quests/authored-bindings/engenc-child-of-destiny.json"
    ))?;
    bindings.verify_embedded_recipe_evidence()?;
    let quest = bindings
        .quests
        .into_iter()
        .find(|q| q.quest == QUEST)
        .ok_or("training route")?;
    let Ok([start, kill, _, _, _, exit]) = <[_; 6]>::try_from(quest.stages) else {
        return Err("expected six training stages".into());
    };
    let (
        Trigger::NpcDialogue {
            callback: opening, ..
        },
        Trigger::Kill { counter },
        Trigger::NpcDialogue {
            callback: finish, ..
        },
    ) = (start.trigger, kill.trigger, exit.trigger)
    else {
        return Err("training start, kill and exit".into());
    };
    let neill = placement(&opening.npc)?;
    let seer = placement(&finish.npc)?;
    journey::run(
        "child_of_destiny_opening",
        QUEST,
        vec![(neill.x, neill.y), (seer.x, seer.y)],
        async move |j| {
            super::qd_world_fixtures::select_talk_capabilities(
                &j.owner,
                &mut j.admitted,
                &[CAPABILITY_NPC_SERVICE_V1],
            )?;
            let [trainer, exit] = install_positions(
                &j.owner,
                &j.admitted,
                [&opening.npc, &finish.npc],
                [neill, seer],
            )
            .await?;
            assert!(j.journal().await?.is_none());
            let before = j.inventory().await?;
            approach(j, neill).await?;
            framed_talk_with(
                &mut j.owner,
                &mut j.admitted,
                Some(trainer),
                true,
                &opening.keywords[0],
                NpcIntentDisposition::Ok,
                Some(&opening.reply[0]),
            )
            .await?;
            let line = j.journal().await?.ok_or("missing combat training")?;
            assert!(!line.completed);
            assert_eq!(line.missions.len(), 1);
            assert!(!line.missions[0].done);
            for (npc, at, words) in [
                (trainer, neill, &opening.keywords[0]),
                (exit, seer, &finish.keywords[0]),
            ] {
                if at != neill {
                    approach(j, at).await?;
                }
                framed_talk_with(
                    &mut j.owner,
                    &mut j.admitted,
                    Some(npc),
                    true,
                    words,
                    NpcIntentDisposition::Rejected,
                    None,
                )
                .await?;
                assert_eq!(j.journal().await?.as_ref(), Some(&line));
            }
            assert_eq!(j.inventory().await?, before);
            let receipts: Vec<(String, bool)> = sqlx::query_as(
                "SELECT transition_key, completes FROM game_character_quest_receipts
                 WHERE quest_key=$1",
            )
            .bind(QUEST)
            .fetch_all(&j.h.pool)
            .await?;
            assert_eq!(receipts, [(opening.key, false)]);
            let tracks: Vec<(String, i64)> = sqlx::query_as(
                "SELECT track_key, value FROM game_character_quest_tracks WHERE quest_key=$1",
            )
            .bind(QUEST)
            .fetch_all(&j.h.pool)
            .await?;
            assert_eq!(tracks, [(counter.gate, counter.gate_value)]);
            Ok(())
        },
    )
}
