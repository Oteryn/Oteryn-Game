use super::TestResult;
use super::fixture::debug;
use super::mintwallin_cyclops_quest_journey_fixtures::{Journey, Route, cell, run_journey};
use super::qengine_rewards_fixtures::{talk, talk_outcome};
use crate::durability::quest_state::{QuestCause, QuestTransitionOutcome, QuestTransitionRequest};
use crate::foundation::{CommandId, CommandRef};
use crate::map::overlay::TilePos;
use oteryn_gameplay_quests::quest::{
    QuestComparison, QuestEffect, QuestEffectKind, QuestTransition,
    reward_callbacks::{self, RewardCallback},
};
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use oteryn_protocol_oteryn::world_object::UseDisposition::{Committed, Locked, NothingToUse};
use oteryn_protocol_oteryn::world_spatial::StepDirection::{East, North, South, West};
use std::{sync::Arc, time::Instant};

const NAME: &str = "vampire_hunter_quest";
const CLAIM: &str = "oteryn:reward-claim.quest.u8_2.vampire_hunter_quest.blood_skull";
const SKULL: &str = "oteryn:item.tibia.i8532";
const TOKEN: &str = "oteryn:item.tibia.i8192";
const DOLL: &str = "oteryn:item.tibia.i8191";
const RAZING: &str = "oteryn:achievement/razing";

// The same JSON binding that the durable quest copy consults for door USE.
#[derive(serde::Deserialize)]
struct Door {
    position: (u16, u16, i8),
    track: String,
    item: u16,
    action: u16,
}

fn door() -> TestResult<Door> {
    let bindings: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../tools/content-schema/world-authoring/samples/quest-door-bindings.json"
    )))?;
    let row = bindings["bindings"]
        .as_array()
        .ok_or("door bindings")?
        .iter()
        .find(|row| {
            row["track"]
                .as_str()
                .is_some_and(|key| key.ends_with("/vampire_hunter_quest/door"))
        })
        .ok_or("Vengoth door")?;
    Ok(serde_json::from_value(row.clone())?)
}

#[test]
fn storkus_to_blood_skull() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    let start = Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(NAME, 256 << 20, || {
            let door = door()?;
            let (x, y, z) = door.position;
            let skull = super::quest_catalogue_chests_fixtures::cases()?
                .into_iter()
                .find(|case| case.claim == CLAIM)
                .ok_or("Blood Skull placement")?;
            let (cx, cy, floor) = skull.position;
            assert_eq!((skull.root.as_str(), skull.quantity), (SKULL, 1));
            run_journey(
                Route {
                    name: NAME,
                    quest: "oteryn:quest.vampire_hunter_quest",
                    claim: CLAIM,
                    reward: (SKULL, 1),
                    bounds: [cell(x - 8, y - 2, floor), cell(cx + 2, cy + 3, -z)],
                    start: cell(x + 1, y, -z),
                    ground_loot: &[],
                    level: None,
                    // Fandom explicitly allows buying all tokens from other players.
                    tools: &[(TOKEN, 100)],
                },
                async move |j| {
                    let gate = cell(x, y, -z);
                    let chest = cell(cx, cy, floor);
                    let ordinal = |at: TilePos, appearance, uid| {
                        let tile = j
                            .world
                            .base()
                            .tile(at.x, at.y, at.floor)
                            .ok_or("Vengoth tile")?;
                        super::qc_pinned_world::ordinal(tile, appearance, uid)
                    };
                    let gate_index = ordinal(gate, door.item, None)?;
                    let chest_index = ordinal(chest, skull.appearance, Some(skull.unique))?;
                    let key =
                        crate::map::view::placement_key(gate, gate_index).ok_or("door key")?;
                    assert_eq!(
                        j.world.facts().doors().opening_requirement(key),
                        Some(crate::map::door::DoorEntryRequirement::Storage(door.action))
                    );
                    j.use_at(gate, gate_index, Locked).await?;
                    j.assert_at(cell(x + 1, y, -z)).await?;
                    ranks(j, &door.track).await?;
                    j.use_at(gate, gate_index, Committed).await?;
                    j.assert_at(gate).await?;
                    j.walk(&[West, West]).await?;
                    // The east-facing stairs land one tile west of the return step.
                    // Circle the stairwell's south wall before walking east.
                    j.assert_at(cell(x - 3, y, floor)).await?;
                    j.walk(&[West; 4]).await?;
                    j.walk(&[South; 3]).await?;
                    j.walk(&[East; 6]).await?;
                    j.walk(&[North; 3]).await?;
                    j.assert_at(cell(x - 1, y, floor)).await?;
                    for _ in x - 1..cx - 1 {
                        j.walk(&[East]).await?;
                    }
                    j.assert_at(cell(cx - 1, y, floor)).await?;
                    j.use_at(chest, chest_index, Committed).await?;
                    assert_eq!(quantity(j, SKULL).await?, 1);
                    j.use_at(chest, chest_index, NothingToUse).await?;
                    assert_eq!(quantity(j, SKULL).await?, 1);
                    Ok(())
                },
            )
        });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

// Prepare only the earlier quest's save immediately before the mission 3 report.
// The report itself and every Vampire Hunter transition use the live NPC commands.
async fn before_report(j: &mut Journey<'_, '_, '_>, report: &RewardCallback) -> TestResult {
    let setup = "oteryn:quest-transition/fixture-before-vampire-hunt-report";
    let owner = &mut j.owner;
    let catalogue = Arc::new(
        owner
            .quest_catalogue
            .as_ref()
            .ok_or("catalogue")?
            .with_fixture_transition(QuestTransition {
                key: setup.into(),
                quest: report.quest.clone(),
                world_change: None,
                effects: report
                    .storage
                    .iter()
                    .map(|s| QuestEffect {
                        track: s.track.clone(),
                        from: QuestComparison::Any,
                        effect: QuestEffectKind::Set(s.minimum),
                    })
                    .collect(),
                completes: false,
                experience: None,
            })
            .map_err(debug)?,
    );
    owner.quest_catalogue = Some(Arc::clone(&catalogue));
    let session = j.admitted.game_session_id;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(debug)?
        .ok_or("quest fence")?;
    let mut slot = owner.revision_sequencer.acquire(fence.character_id).await;
    let outcome = slot
        .commit_quest_transition(
            owner.root,
            owner.character,
            owner.holder,
            fence,
            QuestTransitionRequest {
                transition_key: setup.into(),
                cause: QuestCause::Command(CommandRef::new(
                    session,
                    CommandId::new(8000).map_err(debug)?,
                )),
            },
            catalogue,
        )
        .await
        .map_err(debug)?;
    assert!(matches!(outcome, QuestTransitionOutcome::Committed(_)));
    drop(slot);
    owner.refresh_quest_session(session, false).await;
    Ok(())
}

async fn quantity(j: &Journey<'_, '_, '_>, item: &str) -> TestResult<i64> {
    Ok(sqlx::query_scalar("SELECT COALESCE(sum(quantity),0)::bigint FROM game_item_instances WHERE lifecycle=1 AND definition_production_key=$1")
        .bind(item).fetch_one(&j.h.pool).await?)
}

async fn track(j: &Journey<'_, '_, '_>, key: &str) -> TestResult<Option<i64>> {
    Ok(
        sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE track_key=$1")
            .bind(key)
            .fetch_optional(&j.h.pool)
            .await?,
    )
}

async fn ranks(j: &mut Journey<'_, '_, '_>, door: &str) -> TestResult {
    let rows = reward_callbacks::load()?;
    let report = rows
        .iter()
        .find(|r| r.key.ends_with("/inquisition-vampire-hunt-report"))
        .ok_or("Henricus report")?;
    let first = rows
        .iter()
        .find(|r| r.key.ends_with("/vampire-hunter-rank-1"))
        .ok_or("Storkus rank")?;
    let rank = &first.storage.first().ok_or("rank track")?.track;
    before_report(j, report).await?;
    // Place both contacts beside the player to omit travel to and from Kazordoon.
    let [storkus, henricus] =
        super::classic_quests_fixtures::install(&j.owner, &j.admitted, [&first.npc, &report.npc])
            .await?;
    let mut commands = 8100..;
    let mut next = || commands.next().ok_or("command id");
    let token = "vampire lord token";
    for (npc, word) in [
        (storkus, "hi"),
        (storkus, token),
        (storkus, "yes"),
        (storkus, "bye"),
        (henricus, "hi"),
        (henricus, "mission"),
        (henricus, "yes"),
        (henricus, "bye"),
        (storkus, "hi"),
    ] {
        let reply = talk_outcome(&mut j.owner, &mut j.admitted, npc, next()?, word).await?;
        if word == token {
            assert!(reply.conversation.is_none());
        } else if npc == storkus && word == "yes" {
            assert!(!reply.inventory_changed);
            assert_eq!(track(j, rank).await?, None);
            assert_eq!(quantity(j, TOKEN).await?, 100);
        } else {
            assert_eq!(reply.disposition, NpcIntentDisposition::Ok, "{word}");
        }
    }
    for state in &report.storage {
        assert_eq!(track(j, &state.track).await?, Some(state.set));
    }
    let experience = || {
        sqlx::query_scalar::<_, i64>(
            "SELECT total_experience::bigint FROM game_character_progression_state",
        )
        .fetch_one(&j.h.pool)
    };
    let base = experience().await?;
    let mut paid = 0;
    let mut earned = 0;
    for (index, (cost, xp)) in [
        (1, 1000),
        (4, 5000),
        (5, 10000),
        (10, 20000),
        (30, 50000),
        (50, 100000),
    ]
    .into_iter()
    .enumerate()
    {
        let stage = i64::try_from(index + 1)?;
        let offer = talk_outcome(&mut j.owner, &mut j.admitted, storkus, next()?, token).await?;
        assert_eq!(offer.disposition, NpcIntentDisposition::Ok);
        assert!(offer.conversation.is_some());
        assert_eq!(
            talk(&mut j.owner, &mut j.admitted, storkus, next()?, "yes").await?,
            NpcIntentDisposition::Ok
        );
        paid += cost;
        earned += xp;
        assert_eq!(track(j, rank).await?, Some(stage));
        assert_eq!(track(j, door).await?, (stage == 6).then_some(1));
        assert_eq!(quantity(j, TOKEN).await?, 100 - paid);
        assert_eq!(experience().await?, base + earned);
        assert_eq!(quantity(j, DOLL).await?, i64::from(stage == 6));
        let awarded: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_account_achievements WHERE achievement_key=$1",
        )
        .bind(RAZING)
        .fetch_one(&j.h.pool)
        .await?;
        assert_eq!(awarded, i64::from(stage == 6));
        let completed: bool = sqlx::query_scalar("SELECT completed_character_revision IS NOT NULL FROM game_character_quest_states WHERE quest_key=$1")
            .bind(&first.quest).fetch_one(&j.h.pool).await?;
        assert_eq!(completed, stage == 6);
    }
    let replay = talk_outcome(&mut j.owner, &mut j.admitted, storkus, next()?, token).await?;
    assert!(replay.conversation.is_none());
    let confirm = talk_outcome(&mut j.owner, &mut j.admitted, storkus, next()?, "yes").await?;
    assert!(!confirm.inventory_changed);
    assert_eq!(experience().await?, base + 186000);
    assert_eq!(quantity(j, DOLL).await?, 1);
    Ok(())
}
