//! A chamber seal only affects further entrances from the hall. Standing in
//! the chamber and leaving it remain possible until the next wave.
use super::{
    ChannelRuntimeV1, Event, Fight, GameSessionId, MovementLocalPosition, Player, Registry,
    RoomFight, between,
};
use std::collections::BTreeSet;

#[derive(Debug, Default)]
pub(super) struct Seals {
    blocked: BTreeSet<GameSessionId>,
    cleared: bool,
}

impl RoomFight {
    pub(super) fn update_seals(&mut self, players: &[Player]) {
        let Some(fight) = self.room.current().filter(|f| !f.annexes.is_empty()) else {
            return;
        };
        let live = self
            .members
            .iter()
            .any(|m| fight.annexes.iter().any(|room| room.guardian == m.creature));
        if self.seals.cleared && live {
            self.seals.blocked.clear();
        }
        self.seals.cleared = !live;
        for room in &fight.annexes {
            if self.events.iter().any(|event| matches!(event,Event::Death(name,at) if room.guardian==*name && between(*at,room.min,room.max))) {
                for (_, at, session) in players {
                    if let Some(id)=session && between(at.position(),room.min,room.max){
                        self.seals.blocked.insert(*id);
                    }
                }
            }
        }
    }
}

impl Registry {
    pub fn annex_blocked(
        &self,
        runtime: &ChannelRuntimeV1,
        session: GameSessionId,
        origin: MovementLocalPosition,
        (dx, dy): (i32, i32),
    ) -> bool {
        let Ok(active) = self.active.lock() else {
            return true;
        };
        active.iter().any(|phase| {
            let Fight::BossRoom(fight) = &phase.fight else {
                return false;
            };
            fight.seals.blocked.contains(&session)
                && fight.is_current(runtime)
                && fight.room.current().is_some_and(|row| {
                    row.annexes.iter().any(|room| {
                        let entry = super::super::opposed_forces::local(room.entry);
                        origin.floor == entry.floor
                            && origin.x.checked_add(dx) == Some(entry.x)
                            && origin.y.checked_add(dy) == Some(entry.y)
                    })
                })
        })
    }
}
