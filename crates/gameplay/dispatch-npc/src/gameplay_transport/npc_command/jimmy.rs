//! Jimmy's first greeting at the end of the rooftop pursuit.
use super::*;
use crate::content::{CollisionClass, LogicalCell};
use crate::foundation::MovementLocalPosition;
use oteryn_gameplay_dispatch_core::gameplay_transport::npc_command::jimmy::ROOFTOP;
pub use oteryn_gameplay_dispatch_core::gameplay_transport::npc_command::jimmy::npc;
use oteryn_gameplay_quests::quest::top_of_the_city as quest;

pub fn remaining(tracks: &std::collections::BTreeMap<String, i64>) -> Option<usize> {
    if tracks.get(quest::STAGE) != Some(&ROOFTOP.stage)
        || tracks.get(quest::PURSUIT) != Some(&quest::PURSUIT_COMPLETE)
    {
        return None;
    }
    let kills = usize::try_from(*tracks.get(quest::ASSASSINS).unwrap_or(&0)).ok()?;
    ROOFTOP.kills.checked_sub(kills).filter(|count| *count > 0)
}

pub fn greet<H: NpcHost>(
    admission: &super::host::NpcOwner<'_, '_, '_, '_, H>,
    runtime: &mut ChannelRuntimeV1,
    remaining: usize,
) -> Result<&'static str, NpcIntentDisposition> {
    let Ok(mut roster) = admission.host.npc_conversations().jimmy_assassins.lock() else {
        return Err(NpcIntentDisposition::Rejected);
    };
    roster.retain(|actor| {
        runtime.matches_live_creature_identity(*actor, ROOFTOP.assassin.as_bytes())
    });
    admission
        .quest_catalogue
        .as_deref()
        .and_then(|catalogue| {
            oteryn_gameplay_quests::quest::native_kills::counter_for(catalogue, ROOFTOP.transition)
        })
        .and_then(|counter| counter.death_area)
        .ok_or(NpcIntentDisposition::Rejected)?;
    let missing = remaining.saturating_sub(roster.len());
    if missing > 0 {
        let Ok(policy) = runtime.companion_policy(ROOFTOP.assassin) else {
            return Err(NpcIntentDisposition::Rejected);
        };
        let Ok(occupied) = runtime.positioned_melee_census() else {
            return Err(NpcIntentDisposition::Rejected);
        };
        let (_, jimmy) = runtime
            .npc_atlas_positions()
            .find(|(key, _)| *key == ROOFTOP.npc)
            .ok_or(NpcIntentDisposition::Rejected)?;
        let mut placements = Vec::new();
        for y in ROOFTOP.y.0..=ROOFTOP.y.1 {
            for x in ROOFTOP.x.0..=ROOFTOP.x.1 {
                let cell = LogicalCell {
                    x,
                    y,
                    z: i32::from(ROOFTOP.floor),
                };
                let at = MovementLocalPosition {
                    x,
                    y,
                    floor: ROOFTOP.floor,
                };
                if (x, y, at.floor) != (jimmy.x, jimmy.y, jimmy.floor)
                    && !occupied.iter().any(|(_, pos, _)| pos.position() == at)
                    && admission
                        .movement_cells
                        .index()
                        .lookup(admission.movement_cells.scope(), cell)
                        == Ok(CollisionClass::Walkable)
                {
                    placements.push((ROOFTOP.assassin, policy.maximum_health, at));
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
    Ok(ROOFTOP.greeting)
}
