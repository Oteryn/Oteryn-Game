//! Time and native-death gated forms for Lokathmor and Mazzinor.
use super::{NativePhaseOwner, Plan, Role, health_floor, secret_library::spawn};
use oteryn_gameplay_entities::{
    CarrierError, ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementLocalPosition,
};

pub(super) const LOKATHMOR: &str = "oteryn:creature.lokathmor";
pub(super) const MAZZINOR: &str = "oteryn:creature.mazzinor";
const STUCK: &str = "oteryn:creature.lokathmor_stuck";
const SUPERCHARGED: &str = "oteryn:creature.supercharged_mazzinor";
pub(super) const WILD_KNOWLEDGE: &str = "oteryn:creature.wild_knowledge";
const DARK_KNOWLEDGE: &str = "oteryn:creature.dark_knowledge";
const LOKATHMOR_ROLES: &[Role] = &[Role {
    creature: LOKATHMOR,
    after: 0,
}];
const MAZZINOR_ROLES: &[Role] = &[Role {
    creature: MAZZINOR,
    after: 0,
}];
const VULNERABLE_US: u64 = 20_000_000;
const POWER_SURGE_US: u64 = 8_000_000;
const WRITING_DESK: MovementLocalPosition = at(32743, 32689);
const DARK_KNOWLEDGE_SPAWN: MovementLocalPosition = at(32751, 32683);

const fn at(x: i32, y: i32) -> MovementLocalPosition {
    MovementLocalPosition { x, y, floor: 10 }
}

#[derive(Debug)]
enum Form {
    Base,
    Surge {
        ends: u64,
    },
    Trap {
        dark_knowledge: Option<ExactActorRef>,
        ready: bool,
    },
}

#[derive(Debug)]
pub(super) struct FormFight {
    pub boss: ExactActorRef,
    lokathmor: bool,
    form: Form,
    charge_at: u64,
    wild_knowledge: Vec<ExactActorRef>,
    pub(super) vortexes: Vec<(MovementLocalPosition, u64)>,
}

impl FormFight {
    pub(super) fn bind(
        runtime: &mut ChannelRuntimeV1,
        boss: ExactActorRef,
        players: &[(ExactActorRef, GameSessionId)],
        now: u64,
        actors: &[ExactActorRef],
    ) -> Result<(NativePhaseOwner, Self), CarrierError> {
        let lokathmor = runtime.matches_live_creature_identity(boss, LOKATHMOR.as_bytes());
        let (roles, protected) = if lokathmor {
            runtime.companion_policy(DARK_KNOWLEDGE)?;
            (LOKATHMOR_ROLES, STUCK)
        } else {
            (MAZZINOR_ROLES, SUPERCHARGED)
        };
        let mut phase = NativePhaseOwner::bind(runtime, Plan { roles, terminal: 1 }, players)?;
        phase.attach(runtime, 0, boss)?;
        runtime.companion_policy(protected)?;
        // Lokathmor enters the trap before a burst can kill him. D25 gives
        // vulnerable Mazzinor ordinary, attributed damage.
        if lokathmor {
            let maximum = runtime.companion_policy(LOKATHMOR)?.maximum_health;
            runtime.set_encounter_damage_floor(boss, Some(health_floor(maximum, 75)))?;
        }
        Ok((
            phase,
            Self {
                boss,
                lokathmor,
                form: Form::Base,
                charge_at: now.saturating_add(VULNERABLE_US),
                wild_knowledge: actors
                    .iter()
                    .copied()
                    .filter(|actor| {
                        runtime.matches_live_creature_identity(*actor, WILD_KNOWLEDGE.as_bytes())
                    })
                    .collect(),
                vortexes: Vec::new(),
            },
        ))
    }

    pub(super) fn exit_position(&self) -> MovementLocalPosition {
        if self.lokathmor {
            MovementLocalPosition {
                x: 32466,
                y: 32654,
                floor: 12,
            }
        } else {
            MovementLocalPosition {
                x: 32616,
                y: 32531,
                floor: 13,
            }
        }
    }

    pub(super) fn knowledge(&self) -> Option<ExactActorRef> {
        match self.form {
            Form::Trap { dark_knowledge, .. } => dark_knowledge,
            _ => None,
        }
    }

    pub(super) fn tracks_wild_knowledge(&self, actor: ExactActorRef) -> bool {
        self.wild_knowledge.contains(&actor)
    }

    pub(super) fn note_wild_knowledge_death(
        &mut self,
        actor: ExactActorRef,
        at: MovementLocalPosition,
        now: u64,
    ) {
        self.wild_knowledge.retain(|member| *member != actor);
        let expires = now.saturating_add(60_000_000);
        if let Some(entry) = self.vortexes.iter_mut().find(|(pos, _)| *pos == at) {
            entry.1 = expires;
        } else {
            self.vortexes.push((at, expires));
        }
    }

    pub(super) fn note_knowledge_death(&mut self) {
        self.form = Form::Trap {
            dark_knowledge: None,
            ready: true,
        };
    }

    pub(super) fn waits_for_desk(&self) -> bool {
        matches!(self.form, Form::Trap { ready: true, .. })
    }

    pub(super) fn unleash(&mut self) -> bool {
        if !self.waits_for_desk() {
            return false;
        }
        // The next native cadence performs the atomic change.
        self.form = Form::Surge { ends: 0 };
        true
    }

    pub(super) fn desk() -> MovementLocalPosition {
        WRITING_DESK
    }

    pub(super) fn advance(
        &mut self,
        phase: &mut NativePhaseOwner,
        runtime: &mut ChannelRuntimeV1,
        now: u64,
        map_admits: impl Fn(&ChannelRuntimeV1, MovementLocalPosition) -> bool,
    ) -> Result<(), CarrierError> {
        match &mut self.form {
            Form::Base if now >= self.charge_at => {
                let key = if self.lokathmor { STUCK } else { SUPERCHARGED };
                // A lower-capacity temporary form must not subtract health
                // simply because its native type has a different maximum.
                let maximum = runtime.companion_policy(key)?.maximum_health;
                if runtime
                    .live_creature_health(self.boss)
                    .is_some_and(|health| health > maximum as u64)
                {
                    return Ok(());
                }
                self.boss = phase.replace_form(runtime, self.boss, key, Some(100), &map_admits)?;
                phase.actors[0] = None;
                self.form = if self.lokathmor {
                    Form::Trap {
                        dark_knowledge: None,
                        ready: false,
                    }
                } else {
                    Form::Surge {
                        ends: now.saturating_add(POWER_SURGE_US),
                    }
                };
            }
            Form::Surge { ends } if now >= *ends => {
                let key = if self.lokathmor { LOKATHMOR } else { MAZZINOR };
                self.boss = phase.replace_form(runtime, self.boss, key, None, &map_admits)?;
                phase.attach(runtime, 0, self.boss)?;
                self.charge_at = now.saturating_add(VULNERABLE_US);
                self.form = Form::Base;
            }
            Form::Trap {
                dark_knowledge,
                ready: false,
            } if dark_knowledge.is_none() => {
                *dark_knowledge = Some(spawn(
                    runtime,
                    DARK_KNOWLEDGE,
                    DARK_KNOWLEDGE_SPAWN,
                    &map_admits,
                )?);
            }
            _ => {}
        }
        Ok(())
    }
}
