//! Wave admission and projection run in the ordinary serialized World callback turn.

use crate::content::ReferenceResistanceKind;
use crate::content::{CollisionClass, LogicalCell};
use crate::durability::quest_state::QuestCause;
use crate::foundation::owner_timer::SemanticTimeMicros;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementLocalPosition};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::map::boot::BundleMap;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::native;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::{local, tile};
use oteryn_gameplay_quests::quest::world_callbacks;
use oteryn_gameplay_quests::quest::world_callbacks::Callback;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_simulation_determinism::{
    DecisionOccurrenceId, GameplayDecisionRoot, deterministic_decision_u64,
};
use sha2::{Digest, Sha256};

#[derive(Default)]
pub struct PreparedWave<'a> {
    pub monsters: Vec<(&'a str, i64, MovementLocalPosition)>,
    pub damage: Option<u32>,
    pub cry: Option<&'a str>,
}

/// The rooms that call to the players around them, in Channel memory only: a restart starts
/// the interval again.
pub struct Lures<'a>(Vec<Calling<'a>>);

struct Calling<'a> {
    wave: &'a world_callbacks::Wave,
    lure: &'a world_callbacks::Lure,
    next: u64,
}

impl<'a> Lures<'a> {
    pub fn new(callbacks: &'a [Callback], now: u64) -> Self {
        let mut rooms: Vec<Calling<'a>> = Vec::new();
        for wave in callbacks
            .iter()
            .filter_map(|callback| callback.effects.wave.as_ref())
        {
            // Two phases of one entrance describe one room.
            if let Some(lure) = &wave.lure
                && !rooms.iter().any(|room| room.lure.at == lure.at)
            {
                rooms.push(Calling {
                    wave,
                    lure,
                    next: now.saturating_add(interval(lure)),
                });
            }
        }
        Self(rooms)
    }

    pub fn next_due(&self) -> Option<u64> {
        self.0.iter().map(|room| room.next).min()
    }

    /// The rooms whose interval ended. A late turn calls once and starts a new interval.
    fn take_due(
        &mut self,
        now: u64,
    ) -> Vec<(&'a world_callbacks::Wave, &'a world_callbacks::Lure)> {
        self.0
            .iter_mut()
            .filter(|room| room.next <= now)
            .map(|room| {
                room.next = now.saturating_add(interval(room.lure));
                (room.wave, room.lure)
            })
            .collect()
    }
}

fn interval(lure: &world_callbacks::Lure) -> u64 {
    u64::from(lure.every_ms).saturating_mul(1_000)
}

pub fn contains(wave: &world_callbacks::Wave, position: MovementLocalPosition) -> bool {
    native(position).is_some_and(|at| {
        wave.contains(Position {
            x: at.x,
            y: at.y,
            floor: at.floor,
        })
    })
}

impl PreparedWave<'_> {
    pub fn hit(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        actor: ExactActorRef,
        session: GameSessionId,
        now: SemanticTimeMicros,
    ) {
        let Some(raw) = self.damage else {
            return;
        };
        let damage = states
            .get(runtime, actor, session)
            .and_then(|state| state.equipped_element_protection(ReferenceResistanceKind::Earth))
            .and_then(|protection| {
                oteryn_gameplay_items::equipment_effects::apply_protection(
                    i64::from(raw),
                    protection,
                )
            })
            .and_then(|damage| u32::try_from(damage).ok())
            .unwrap_or(raw);
        let _ = states.apply_creature_damage_kind(
            runtime,
            actor,
            session,
            damage,
            crate::player_lethal::PlayerHitKind::Earth,
            now,
            oteryn_protocol_oteryn::analyser::AnalyserDamageSource::None,
        );
    }
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    /// Called by the source owner cycle. A room with a player in it is silent.
    pub async fn call_from_empty_rooms(&self, lures: &mut Lures<'_>) {
        let due = lures.take_due(self.owner_now().get());
        if due.is_empty() {
            return;
        }
        let runtime = self.runtime.lock().await;
        let Ok(players) = runtime.positioned_player_census() else {
            return;
        };
        for (wave, lure) in due {
            if players
                .iter()
                .any(|(_, at, _)| contains(wave, at.position()))
            {
                continue;
            }
            let draw =
                oteryn_gameplay_dispatch_core::gameplay_transport::SecureIdentifiers::random::<1>()
                    .map_or(0, |[byte]| usize::from(byte));
            if let Some(line) = draw
                .checked_rem(lure.lines.len())
                .and_then(|index| lure.lines.get(index))
            {
                self.states
                    .chat
                    .publish_place_cry(&runtime, None, local(lure.at), line);
            }
        }
    }

    /// The shout of the room and the sound of the blow at the struck object.
    pub fn cry_callback_wave(
        &self,
        runtime: &ChannelRuntimeV1,
        cause: (ExactActorRef, GameSessionId),
        callback: &Callback,
        cry: Option<&str>,
        struck: Position,
    ) {
        let Some(cries) = callback
            .effects
            .wave
            .as_ref()
            .and_then(|wave| wave.cries.as_ref())
        else {
            return;
        };
        for (at, line) in [(cries.at, cry), (struck, cries.blow.as_deref())] {
            if let Some(line) = line {
                self.states
                    .chat
                    .publish_place_cry(runtime, Some(cause), local(at), line);
            }
        }
    }

    pub fn prepare_callback_wave<'a>(
        &self,
        runtime: &mut ChannelRuntimeV1,
        map: &BundleMap,
        actor: ExactActorRef,
        session: GameSessionId,
        callback: &'a Callback,
        cause: QuestCause,
    ) -> Result<PreparedWave<'a>, UseDisposition> {
        let Some(wave) = callback.effects.wave.as_ref() else {
            return Ok(PreparedWave::default());
        };
        let census = runtime
            .positioned_melee_census()
            .map_err(|_| UseDisposition::Rejected)?;
        if !wave.entrance
            && !census.iter().any(|(who, at, owner)| {
                *who == actor && *owner == Some(session) && contains(wave, at.position())
            })
        {
            return Err(UseDisposition::NotPossible);
        }
        if census.iter().any(|(who, at, owner)| {
            contains(wave, at.position())
                && match owner {
                    Some(_) => *who != actor,
                    None => {
                        !wave.entrance
                            && runtime.native_summon_master(*who).is_none()
                            && !runtime
                                .companion_snapshot(*who)
                                .is_ok_and(|creature| creature.state.master.is_some())
                    }
                }
        }) {
            self.states
                .chat
                .push_quest_feedback(session, "The arena must be clear before you continue.");
            return Err(UseDisposition::Occupied);
        }
        if wave.entrance && wave.cries.is_none() {
            return Ok(PreparedWave::default());
        }
        let command = match cause {
            QuestCause::Use(command) if !wave.entrance => command,
            QuestCause::Step(command) if wave.entrance => command,
            _ => return Err(UseDisposition::Rejected),
        };
        let digest = Sha256::new()
            .chain_update(command.game_session_id().as_bytes())
            .chain_update(command.command_id().get().to_be_bytes())
            .chain_update(callback.key.as_bytes())
            .finalize();
        let mut occurrence = [0; 16];
        occurrence.copy_from_slice(&digest[..16]);
        let root = GameplayDecisionRoot::from_bytes(runtime.content_pin().server_artifact_digest());
        let draw = |purpose, index| {
            deterministic_decision_u64(
                &root,
                DecisionOccurrenceId::from_bytes(occurrence),
                purpose,
                index,
            )
            .map_err(|_| UseDisposition::Rejected)
        };
        let cry = if let Some(cries) = &wave.cries {
            let last = i64::try_from(cries.lines.len())
                .ok()
                .and_then(|count| count.checked_sub(1))
                .ok_or(UseDisposition::Rejected)?;
            let index = crate::spell::uniform_draw(draw("quest.wave.cry", 0)?, 0, last);
            usize::try_from(index)
                .ok()
                .and_then(|index| cries.lines.get(index))
                .map(String::as_str)
        } else {
            None
        };
        if wave.entrance {
            return Ok(PreparedWave {
                cry,
                ..PreparedWave::default()
            });
        }
        let damage = if let Some([min, max]) = wave.earth_damage {
            Some(
                crate::spell::uniform_draw(
                    draw("quest.wave.damage", 0)?,
                    i64::from(min),
                    i64::from(max),
                )
                .try_into()
                .map_err(|_| UseDisposition::Rejected)?,
            )
        } else {
            None
        };
        let mut monsters = Vec::new();
        if let Some(chance) = wave.chance_percent
            && crate::spell::uniform_draw(draw("quest.wave.chance", 0)?, 1, 100) > i64::from(chance)
        {
            return Ok(PreparedWave {
                monsters,
                damage,
                cry,
            });
        }
        let mut pads: Vec<_> = wave
            .positions
            .iter()
            .copied()
            .filter(|pos| {
                let at = local(*pos);
                self.movement_cells.index().lookup(
                    self.movement_cells.scope(),
                    LogicalCell {
                        x: at.x,
                        y: at.y,
                        z: i32::from(at.floor),
                    },
                ) == Ok(CollisionClass::Walkable)
                    && !map
                        .facts
                        .quest_callback_blocked(map.overlay.base(), tile(*pos), false)
                    && !census
                        .iter()
                        .any(|(_, occupied, _)| occupied.position() == at)
            })
            .collect();
        for (index, key) in wave.monsters.iter().enumerate() {
            let last = pads.len().checked_sub(1).ok_or(UseDisposition::Occupied)?;
            let roll = crate::spell::uniform_draw(
                draw("quest.wave.position", index as u64)?,
                0,
                last as i64,
            );
            let position = local(pads.swap_remove(roll as usize));
            let policy = runtime
                .companion_policy(key)
                .map_err(|_| UseDisposition::Rejected)?;
            monsters.push((key.as_str(), policy.maximum_health, position));
        }
        if !monsters.is_empty() {
            runtime
                .preflight_quest_creature_spawn(&monsters)
                .map_err(|_| UseDisposition::Occupied)?;
        }
        Ok(PreparedWave {
            monsters,
            damage,
            cry,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_room_calls_once_per_interval_and_late_turns_do_not_pile_up() -> Result<(), String> {
        let at = Position {
            x: 32716,
            y: 32349,
            floor: -7,
        };
        let mut callback = world_callbacks::load()?
            .into_iter()
            .find(|row| row.key == "oteryn:quest-callback/demon-oak/enter")
            .ok_or("entrance")?;
        callback.effects.wave.as_mut().ok_or("wave")?.lure = Some(world_callbacks::Lure {
            at,
            lines: vec!["free me".into()],
            every_ms: 15_000,
        });
        let callbacks = [callback.clone(), callback];
        let mut lures = Lures::new(&callbacks, 1_000_000);
        assert_eq!(lures.next_due(), Some(16_000_000));
        assert!(lures.take_due(15_999_999).is_empty());
        assert_eq!(
            lures.take_due(100_000_000).len(),
            1,
            "two phases are one room"
        );
        assert_eq!(lures.next_due(), Some(115_000_000));
        assert!(lures.take_due(100_000_001).is_empty());
        Ok(())
    }
}
