//! Jimmy's first greeting at the end of the rooftop pursuit.
use super::*;
use crate::content::{CollisionClass, LogicalCell};
use crate::foundation::MovementLocalPosition;
use oteryn_gameplay_quests::quest::top_of_the_city as quest;

const ASSASSIN: &str = "oteryn:creature.assassin";

pub(in crate::gameplay_transport) fn remaining(
    tracks: &std::collections::BTreeMap<String, i64>,
) -> Option<usize> {
    if tracks.get(quest::STAGE) != Some(&1)
        || tracks.get(quest::PURSUIT) != Some(&quest::PURSUIT_COMPLETE)
    {
        return None;
    }
    let kills = usize::try_from(*tracks.get(quest::ASSASSINS).unwrap_or(&0)).ok()?;
    3usize.checked_sub(kills).filter(|count| *count > 0)
}

pub(in crate::gameplay_transport) fn greet(
    admission: &super::super::ComposedFreshAdmission<'_, '_, '_>,
    runtime: &mut ChannelRuntimeV1,
    remaining: usize,
) -> Result<&'static str, NpcIntentDisposition> {
    let Ok(mut roster) = admission.states.npc_conversations.jimmy_assassins.lock() else {
        return Err(NpcIntentDisposition::Rejected);
    };
    roster.retain(|actor| runtime.matches_live_creature_identity(*actor, ASSASSIN.as_bytes()));
    let area = admission
        .quest_catalogue
        .as_deref()
        .and_then(|catalogue| {
            oteryn_gameplay_quests::quest::native_kills::counter_for(
                catalogue,
                "oteryn:quest-transition/native-kills/top-of-the-city-assassins",
            )
        })
        .and_then(|counter| counter.death_area)
        .ok_or(NpcIntentDisposition::Rejected)?;
    let defenders = roster
        .iter()
        .filter(|actor| {
            runtime.read_actor_position(**actor).is_ok_and(|at| {
                let p = at.position();
                area.contains([p.x, p.y, i32::from(p.floor)])
            })
        })
        .count();
    let missing = remaining.saturating_sub(defenders);
    if missing > 0 {
        let Ok(policy) = runtime.companion_policy(ASSASSIN) else {
            return Err(NpcIntentDisposition::Rejected);
        };
        let Ok(occupied) = runtime.positioned_melee_census() else {
            return Err(NpcIntentDisposition::Rejected);
        };
        let mut placements = Vec::new();
        for y in 31379..=31384 {
            for x in 32857..=32858 {
                let cell = LogicalCell { x, y, z: 6 };
                let at = MovementLocalPosition { x, y, floor: 6 };
                if (x, y) != (32857, 31383)
                    && !occupied.iter().any(|(_, pos, _)| pos.position() == at)
                    && admission
                        .movement_cells
                        .index()
                        .lookup(admission.movement_cells.scope(), cell)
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

#[cfg(test)]
impl NpcConversations {
    pub(in crate::gameplay_transport) fn jimmy_roster_for_fixture(
        &self,
    ) -> Result<Vec<ExactActorRef>, &'static str> {
        self.jimmy_assassins
            .lock()
            .map(|actors| actors.clone())
            .map_err(|_| "Jimmy roster")
    }
}
