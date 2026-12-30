//! Crystal ff7ede59 svargrond_arena.lua: pillar=1841, teleport=5022. The portal of those who
//! give up: movements_arena_pit.lua:10-25, action 25300.

use crate::durability::arena_match as durable;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::{ExactActorRef, GameSessionId, MovementLocalPosition};
use crate::gameplay_transport::arena_match::{ARENA, ArenaCaller, center};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::map::overlay::TilePos;
use oteryn_protocol_oteryn::arena as wire;
use oteryn_protocol_oteryn::arena::ArenaAction as A;
use std::time::Instant;

pub fn pillar(pit: u8) -> Option<TilePos> {
    let at = center(pit)?;
    Some(TilePos {
        x: (at.x - 6).try_into().ok()?,
        y: at.y.try_into().ok()?,
        floor: -7,
    })
}

/// The portal in the south wall of a pit, one tile below the middle of the arena floor.
pub fn surrender(pit: u8) -> Option<TilePos> {
    let layout = oteryn_gameplay_quests::quest::barbarian_arena::Pit::new(pit)?.layout();
    let ([west, _, floor], [east, south, _]) = (layout.reset_from, layout.reset_to);
    Some(TilePos {
        x: ((west + east) / 2).try_into().ok()?,
        y: (south + 1).try_into().ok()?,
        floor: floor.try_into().ok()?,
    })
}

/// What the match of this player does when he steps on this tile: the pillar of a won pit
/// leads on, the portal in the wall ends the match, won or not.
pub fn step_action(
    owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
    actor: ExactActorRef,
    session: GameSessionId,
    at: MovementLocalPosition,
) -> Option<A> {
    let matches = owner.states.arena_matches.live.lock().ok()?;
    let live = matches.get(&session)?;
    if live.actor != actor || live.deadline <= Instant::now() {
        return None;
    }
    door(live.state.phase, live.state.pit, at)
}

fn door(phase: u8, pit: u8, at: MovementLocalPosition) -> Option<A> {
    let here = |tile: Option<TilePos>| {
        tile.is_some_and(|tile| {
            at.x == i32::from(tile.x)
                && at.y == i32::from(tile.y)
                && at.floor == -i16::from(tile.floor)
        })
    };
    match phase {
        2 if here(pillar(pit)) => Some(A::Advance),
        1 | 2 if here(surrender(pit)) => Some(A::Leave),
        _ => None,
    }
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    pub async fn step_arena_exit(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
        entered: crate::foundation::MovementPositionSnapshot,
    ) -> crate::foundation::MovementPositionSnapshot {
        let Some(action) = step_action(self, actor, session, entered.position()) else {
            return entered;
        };
        let Some(command) = crate::gameplay_transport::quest_callbacks::step_command(
            actor,
            session,
            entered.revision(),
            self.reset_epoch,
        ) else {
            return entered;
        };
        let Ok(Some(fence)) = self.current_quest_fence(session).await else {
            return entered;
        };
        let caller = {
            let runtime = self.runtime.lock().await;
            let binding = runtime.binding();
            let Some(channel) = binding.channel_id() else {
                return entered;
            };
            ArenaCaller {
                actor,
                supplied: fence.item_fence(),
                world: binding.world_id(),
                channel,
                issued: std::sync::Arc::default(),
            }
        };
        let cause = durable::MatchCause::Step {
            command,
            actor: actor.placement_identity(),
            revision: entered.revision(),
            epoch: self.reset_epoch,
        };
        let Ok(payload) = wire::encode_match_request(action) else {
            return entered;
        };
        let reply = self
            .arena_match_native(caller, cause, action, &payload, Some(entered), Some(permit))
            .await;
        let arrived = self
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .unwrap_or(entered);
        let gave_up = action == A::Leave
            && reply
                .and_then(|bytes| wire::decode_match_result(&bytes).ok())
                .is_some_and(|result| result.disposition == wire::ArenaDisposition::Applied);
        if gave_up {
            self.shame(actor, session, arrived.position()).await;
        }
        arrived
    }

    /// The look and the word that follow the one who gave up.
    async fn shame(&self, actor: ExactActorRef, session: GameSessionId, at: MovementLocalPosition) {
        let surrender = &ARENA.surrender;
        {
            let (runtime, mut states) = self.lock_callback_guards().await;
            let look = Some((surrender.look, surrender.look_for_ms));
            self.disguise((&*runtime, &mut *states), (actor, session), look);
        }
        let place = (at.x.try_into(), at.y.try_into(), at.floor.try_into());
        if let (Some(map), (Ok(x), Ok(y), Ok(depth))) = (self.bundle_map(), place) {
            let depth: i8 = depth;
            map.facts
                .emit_movement_speech(crate::map::facts::MovementSpeech {
                    speaker: actor,
                    position: TilePos {
                        x,
                        y,
                        floor: -depth,
                    },
                    talk_type: 36,
                    text: surrender.say.clone(),
                    captured_name: None,
                });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tiles of item 1949 with action 25300 on the donor map.
    const PORTALS: [(u16, u16); 10] = [
        (32209, 31104),
        (32195, 31104),
        (32181, 31104),
        (32167, 31104),
        (32174, 31090),
        (32188, 31090),
        (32202, 31090),
        (32195, 31076),
        (32181, 31076),
        (32188, 31062),
    ];

    fn at(tile: TilePos) -> MovementLocalPosition {
        MovementLocalPosition {
            x: tile.x.into(),
            y: tile.y.into(),
            floor: -i16::from(tile.floor),
        }
    }

    #[test]
    fn every_pit_has_its_portal_in_the_south_wall() {
        for (pit, (x, y)) in (1..).zip(PORTALS) {
            assert_eq!(surrender(pit), Some(TilePos { x, y, floor: -7 }));
        }
        assert_eq!(surrender(0), None);
        assert_eq!(surrender(11), None);
    }

    #[test]
    fn the_portal_ends_a_match_and_only_the_pillar_of_a_won_pit_leads_on()
    -> Result<(), &'static str> {
        for pit in 1..=10 {
            let portal = at(surrender(pit).ok_or("portal")?);
            let passage = at(pillar(pit).ok_or("pillar")?);
            for (phase, by_portal, by_pillar) in [
                (0, None, None),
                (1, Some(A::Leave), None),
                (2, Some(A::Leave), Some(A::Advance)),
                (3, None, None),
            ] {
                assert_eq!(door(phase, pit, portal), by_portal);
                assert_eq!(door(phase, pit, passage), by_pillar);
            }
            let other = surrender(pit % 10 + 1).ok_or("another portal")?;
            assert_eq!(door(1, pit, at(other)), None);
        }
        Ok(())
    }

    #[test]
    fn todays_access_record_keeps_the_donor_shame() {
        let surrender = &ARENA.surrender;
        assert_eq!((surrender.look, surrender.look_for_ms), (111, 120_000));
        assert_eq!(surrender.say, "Coward!");
    }
}
