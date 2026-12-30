//! Crystal 201189f8 king_zelos_hex_beam.lua and grave_danger_king_zelos.lua:374-391.
//! Range, duration and odds follow the donor's explicitly provisional tuning.
use super::{FACTS, KING_POST, KING_ROLE, KingZelosEncounter, nearby_cells, spawn};
use oteryn_gameplay_entities::{
    ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementFacing, MovementLocalPosition as Cell,
};

#[derive(Debug, Default)]
pub(super) struct Beam {
    next: u64,
    affected: Vec<(ExactActorRef, GameSessionId, u64)>,
    pub(super) summons: Vec<ExactActorRef>,
}

fn direction(from: Cell, target: Cell) -> Option<MovementFacing> {
    let dx = target.x - from.x;
    let dy = target.y - from.y;
    if from.floor != target.floor || dx.unsigned_abs().max(dy.unsigned_abs()) > FACTS.hex_range {
        return None;
    }
    match (dx, dy) {
        (0, 1..) => Some(MovementFacing::South),
        (0, ..=-1) => Some(MovementFacing::North),
        (1.., 0) => Some(MovementFacing::East),
        (..=-1, 0) => Some(MovementFacing::West),
        _ => None,
    }
}

impl KingZelosEncounter {
    pub fn health_limits(&self) -> impl Iterator<Item = (ExactActorRef, GameSessionId, u8)> + '_ {
        self.hex
            .affected
            .iter()
            .map(|&(actor, session, _)| (actor, session, FACTS.hex_percent))
    }

    /// Consume the condition on the committed step before the next movement.
    pub fn cleanse(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        now_ms: u64,
        admits: impl Fn(&ChannelRuntimeV1, Cell) -> bool,
    ) -> bool {
        if !self.is_current(runtime)
            || self.finished_ms.is_some()
            || runtime.player_control_facts(actor, session).is_err()
            || !runtime
                .read_actor_position(actor)
                .is_ok_and(|p| p.position() == KING_POST)
        {
            return false;
        }
        let Some(index) = self
            .hex
            .affected
            .iter()
            .position(|&(a, s, end)| (a, s) == (actor, session) && now_ms < end)
        else {
            return false;
        };
        let spot = nearby_cells(runtime, KING_POST, FACTS.hex_spawn_radius, &admits).next();
        let Some(at) = spot else {
            return false;
        };
        let Ok(summon) = spawn(runtime, FACTS.unleashed_hex, at, &admits) else {
            return false;
        };
        self.hex.summons.push(summon);
        self.hex.affected.swap_remove(index);
        true
    }

    pub fn advance_hex(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        now_ms: u64,
        draw: impl FnOnce() -> u8,
        admits: impl Fn(&ChannelRuntimeV1, Cell) -> bool,
    ) {
        if !self.opened || self.finished_ms.is_some() || !self.is_current(runtime) {
            self.hex.affected.clear();
            return;
        }
        self.hex
            .summons
            .retain(|a| runtime.contains_live_creature(*a));
        self.hex.affected.retain(|&(actor, session, end)| {
            end > now_ms && runtime.player_control_facts(actor, session).is_ok()
        });
        if now_ms < self.hex.next {
            return;
        }
        self.hex.next = now_ms.saturating_add(FACTS.hex_interval_ms);
        if draw() >= FACTS.hex_chance {
            return;
        }
        let Some(king) =
            self.owner.actors[KING_ROLE].filter(|a| runtime.contains_live_creature(*a))
        else {
            return;
        };
        let Ok(origin) = runtime.read_actor_position(king) else {
            return;
        };
        let from = origin.position();
        let targets = self
            .owner
            .participants
            .iter()
            .filter_map(|&(actor, session)| {
                runtime.player_control_facts(actor, session).ok()?;
                let at = runtime.read_actor_position(actor).ok()?.position();
                if at == KING_POST {
                    return None;
                }
                let facing = direction(from, at)?;
                let distance = (at.x - from.x).abs().max((at.y - from.y).abs());
                let clear = (1..distance).all(|n| {
                    admits(
                        runtime,
                        Cell {
                            x: from.x + n * (at.x - from.x).signum(),
                            y: from.y + n * (at.y - from.y).signum(),
                            floor: from.floor,
                        },
                    )
                });
                clear.then_some((actor, session, facing, distance))
            })
            .collect::<Vec<_>>();
        let facing = origin
            .facing()
            .or_else(|| targets.iter().min_by_key(|t| t.3).map(|t| t.2));
        for (actor, session, dir, _) in targets {
            if Some(dir) != facing {
                continue;
            }
            self.hex
                .affected
                .retain(|&(a, s, _)| (a, s) != (actor, session));
            self.hex
                .affected
                .push((actor, session, now_ms.saturating_add(FACTS.hex_duration_ms)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hex_beam_excludes_diagonals_and_stops_at_seven() {
        let mut target = KING_POST;
        target.y += 7;
        assert_eq!(direction(KING_POST, target), Some(MovementFacing::South));
        target.x += 1;
        assert_eq!(direction(KING_POST, target), None);
        target.x -= 1;
        target.y += 1;
        assert_eq!(direction(KING_POST, target), None);
    }
}
