//! Jimmy's first greeting at the end of the rooftop pursuit.
use std::sync::Mutex;

use oteryn_gameplay_content::content::NativeEntryMovementCells;
use oteryn_gameplay_content::content::{CollisionClass, LogicalCell};
use oteryn_gameplay_entities::{ChannelRuntimeV1, ExactActorRef, MovementLocalPosition};
use oteryn_gameplay_quests::quest::QuestStateCatalogue;
use oteryn_gameplay_quests::quest::top_of_the_city as quest;
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;

const ASSASSIN: &str = "oteryn:creature.assassin";

pub fn remaining(tracks: &std::collections::BTreeMap<String, i64>) -> Option<usize> {
    if tracks.get(quest::STAGE) != Some(&1)
        || tracks.get(quest::PURSUIT) != Some(&quest::PURSUIT_COMPLETE)
    {
        return None;
    }
    let kills = usize::try_from(*tracks.get(quest::ASSASSINS).unwrap_or(&0)).ok()?;
    3usize.checked_sub(kills).filter(|count| *count > 0)
}

pub fn greet(
    jimmy_assassins: &Mutex<Vec<ExactActorRef>>,
    quest_catalogue: Option<&QuestStateCatalogue>,
    movement_cells: &NativeEntryMovementCells,
    runtime: &mut ChannelRuntimeV1,
    remaining: usize,
) -> Result<&'static str, NpcIntentDisposition> {
    let Ok(mut roster) = jimmy_assassins.lock() else {
        return Err(NpcIntentDisposition::Rejected);
    };
    roster.retain(|actor| runtime.matches_live_creature_identity(*actor, ASSASSIN.as_bytes()));
    quest_catalogue
        .and_then(|catalogue| {
            oteryn_gameplay_quests::quest::native_kills::counter_for(
                catalogue,
                "oteryn:quest-transition/native-kills/top-of-the-city-assassins",
            )
        })
        .and_then(|counter| counter.death_area)
        .ok_or(NpcIntentDisposition::Rejected)?;
    let missing = remaining.saturating_sub(roster.len());
    if missing > 0 {
        let Ok(policy) = runtime.companion_policy(ASSASSIN) else {
            return Err(NpcIntentDisposition::Rejected);
        };
        let Ok(occupied) = runtime.positioned_melee_census() else {
            return Err(NpcIntentDisposition::Rejected);
        };
        let (_, jimmy) = runtime
            .npc_atlas_positions()
            .find(|(key, _)| *key == "oteryn:npc.jimmy")
            .ok_or(NpcIntentDisposition::Rejected)?;
        let mut placements = Vec::new();
        for y in 31379..=31384 {
            for x in 32857..=32858 {
                let cell = LogicalCell { x, y, z: 6 };
                let at = MovementLocalPosition { x, y, floor: 6 };
                if (x, y, at.floor) != (jimmy.x, jimmy.y, jimmy.floor)
                    && !occupied.iter().any(|(_, pos, _)| pos.position() == at)
                    && movement_cells.index().lookup(movement_cells.scope(), cell)
                        == Ok(CollisionClass::Walkable)
                {
                    placements.push((ASSASSIN, policy.maximum_health, at));
                }
            }
        }
        if placements.len() < missing {
            return Err(NpcIntentDisposition::Rejected);
        }
        let Ok(spawned) = runtime.commit_quest_creature_spawn(&placements[..missing]) else {
            return Err(NpcIntentDisposition::Rejected);
        };
        roster.extend(spawned);
    }
    Ok("Get him!!")
}
