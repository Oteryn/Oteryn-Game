//! Ordered Library breaches. Room admission and settlement use the shared phase owner.
use super::{NativePhaseOwner, Plan, Role};
use oteryn_gameplay_entities::{
    CarrierError, ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementLocalPosition,
};

const SCOURGE: &str = "oteryn:creature.the_scourge_of_oblivion";
const ROLES: &[Role] = &[
    Role {
        creature: "oteryn:creature.the_spellstealer",
        after: 0,
    },
    Role {
        creature: "oteryn:creature.the_scion_of_havoc",
        after: 1,
    },
    Role {
        creature: "oteryn:creature.brother_chill",
        after: 3,
    },
    Role {
        creature: "oteryn:creature.brother_freeze",
        after: 3,
    },
    Role {
        creature: "oteryn:creature.the_devourer_of_secrets",
        after: 15,
    },
    Role {
        creature: SCOURGE,
        after: 31,
    },
];
const POSITIONS: [MovementLocalPosition; 6] = [
    room(32731, 32726),
    room(32731, 32735),
    room(32721, 32734),
    room(32721, 32735),
    room(32721, 32726),
    room(32726, 32727),
];
const RAID: &[&str] = &[
    "oteryn:creature.rift_spawn",
    "oteryn:creature.rift_minion",
    "oteryn:creature.imp_intruder",
    "oteryn:creature.ravenous_beyondling",
    "oteryn:creature.yalahari_despoiler",
    "oteryn:creature.invading_demon",
];
const CENTRAL_WAVE: [MovementLocalPosition; 6] = [
    room(32725, 32725),
    room(32726, 32725),
    room(32727, 32725),
    room(32729, 32725),
    room(32730, 32725),
    room(32731, 32725),
];
const RAID_DELAY_US: u64 = 30_000_000;
const BREACH_DELAY_US: u64 = 60_000_000;

const fn room(x: i32, y: i32) -> MovementLocalPosition {
    MovementLocalPosition { x, y, floor: 11 }
}

#[derive(Clone, Copy, Debug)]
enum ScourgeForm {
    Vulnerable,
    Reflective,
    Charging,
}

impl ScourgeForm {
    fn next(self) -> (Self, u64) {
        match self {
            Self::Vulnerable => (Self::Reflective, 8_000_000),
            Self::Reflective => (Self::Charging, 8_000_000),
            Self::Charging => (Self::Vulnerable, 20_000_000),
        }
    }
}

#[derive(Debug)]
pub(super) struct Finale {
    gate: u64,
    raid_at: Option<u64>,
    breach_at: Option<u64>,
    raids: Vec<ExactActorRef>,
    scourge_form: Option<(ScourgeForm, u64)>,
}

impl Finale {
    pub(super) fn bind(
        runtime: &ChannelRuntimeV1,
        players: &[(ExactActorRef, GameSessionId)],
        admitted_at: u64,
    ) -> Result<(NativePhaseOwner, Self), CarrierError> {
        for creature in ROLES
            .iter()
            .map(|role| role.creature)
            .chain(RAID.iter().copied())
        {
            runtime.companion_policy(creature)?;
        }
        let phase = NativePhaseOwner::bind(
            runtime,
            Plan {
                roles: ROLES,
                terminal: 1 << 5,
            },
            players,
        )?;
        Ok((
            phase,
            Self {
                gate: 0,
                raid_at: Some(admitted_at.saturating_add(RAID_DELAY_US)),
                breach_at: None,
                raids: Vec::with_capacity(RAID.len()),
                scourge_form: None,
            },
        ))
    }

    pub(super) fn terminal(phase: &NativePhaseOwner, actor: ExactActorRef) -> bool {
        phase.actors[5] == Some(actor)
    }

    pub(super) fn advance(
        &mut self,
        phase: &mut NativePhaseOwner,
        runtime: &mut ChannelRuntimeV1,
        now: u64,
        map_admits: impl Fn(&ChannelRuntimeV1, MovementLocalPosition) -> bool,
    ) -> Result<(), CarrierError> {
        if let Some(scourge) = phase.actors[5] {
            let (form, until) = *self
                .scourge_form
                .get_or_insert((ScourgeForm::Vulnerable, now.saturating_add(20_000_000)));
            if now >= until {
                let (next, duration) = form.next();
                let floor = if matches!(next, ScourgeForm::Charging) {
                    Some(runtime.companion_policy(SCOURGE)?.maximum_health)
                } else {
                    None
                };
                runtime.set_encounter_damage_floor(scourge, floor)?;
                runtime.set_encounter_reflection(
                    scourge,
                    if matches!(next, ScourgeForm::Reflective) {
                        100
                    } else {
                        0
                    },
                )?;
                self.scourge_form = Some((next, now.saturating_add(duration)));
            }
            return Ok(());
        }
        let gate = phase.progress.dead();
        if gate != self.gate && gate != 7 && gate != 11 {
            self.gate = gate;
            self.raid_at = Some(now);
            self.breach_at = None;
        }
        if self.raid_at.is_some_and(|due| now >= due) {
            // The Invading Demon joins the raid after the first wing falls.
            let count = RAID.len() - usize::from(self.gate == 0);
            let creatures: Vec<_> = RAID[..count]
                .iter()
                .enumerate()
                .map(|(i, &key)| {
                    let at = CENTRAL_WAVE[i];
                    if !map_admits(runtime, at) {
                        return Err(CarrierError::PlanConflict);
                    }
                    Ok((key, runtime.companion_policy(key)?.maximum_health, at))
                })
                .collect::<Result<_, CarrierError>>()?;
            let carrier = runtime.encounter_parts().0.clone();
            let next = self
                .retire_raids(runtime)
                .and_then(|()| runtime.commit_quest_creature_spawn(&creatures));
            self.raids = match next {
                Ok(next) => next,
                Err(error) => {
                    *runtime.encounter_parts_mut().0 = carrier;
                    return Err(error);
                }
            };
            self.raid_at = None;
            self.breach_at = Some(now.saturating_add(BREACH_DELAY_US));
        }
        if self.breach_at.is_some_and(|due| now >= due) {
            let roles: Vec<_> = phase.pending().map(|(index, _)| index).collect();
            for index in roles {
                let preferred = POSITIONS[index];
                let at = if index == 5 && !map_admits(runtime, preferred) {
                    room(32726, 32728)
                } else {
                    preferred
                };
                phase.spawn_role(runtime, index, at, &[], None, &map_admits)?;
            }
            self.breach_at = None;
        }
        Ok(())
    }

    pub(super) fn retire_raids(&self, runtime: &mut ChannelRuntimeV1) -> Result<(), CarrierError> {
        for &actor in &self.raids {
            if runtime.contains_live_creature(actor) {
                runtime.remove_encounter_actor(actor)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bosses::phase_controller::Progress;

    #[test]
    fn secret_library_finale_joins_both_brothers_before_the_last_wing() -> Result<(), CarrierError>
    {
        let mut progress = Progress::new(Plan {
            roles: ROLES,
            terminal: 1 << 5,
        })?;
        assert!(progress.record_death(5).is_err());
        for index in [0, 1, 3] {
            assert!(progress.record_death(index)?);
        }
        assert!(!progress.ready(4));
        assert!(progress.record_death(2)?);
        assert!(progress.record_death(4)?);
        assert!(progress.record_death(5)?);
        assert!(progress.completed());
        Ok(())
    }
}
