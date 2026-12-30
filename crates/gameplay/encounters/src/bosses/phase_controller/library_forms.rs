//! Time and native-death gated forms for Lokathmor and Mazzinor.
use super::{
    NativePhaseOwner, Plan, Role, health_floor,
    secret_library::{EXITS, LIBRARY, position, spawn},
};
use oteryn_gameplay_entities::{
    CarrierError, ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementLocalPosition,
};

use std::sync::LazyLock;
static LOKATHMOR_ROLES: LazyLock<[Role; 1]> = LazyLock::new(|| {
    [Role {
        creature: LIBRARY.lokathmor,
        after: 0,
    }]
});
static MAZZINOR_ROLES: LazyLock<[Role; 1]> = LazyLock::new(|| {
    [Role {
        creature: LIBRARY.mazzinor,
        after: 0,
    }]
});

#[derive(Debug)]
enum Form {
    Base,
    Prepared,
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
        let lokathmor = runtime.matches_live_creature_identity(boss, LIBRARY.lokathmor.as_bytes());
        let (roles, protected) = if lokathmor {
            runtime.companion_policy(LIBRARY.dark_knowledge)?;
            (&*LOKATHMOR_ROLES, LIBRARY.stuck)
        } else {
            (&*MAZZINOR_ROLES, LIBRARY.supercharged)
        };
        let mut phase = NativePhaseOwner::bind(runtime, Plan { roles, terminal: 1 }, players)?;
        phase.attach(runtime, 0, boss)?;
        runtime.companion_policy(protected)?;
        // Lokathmor enters the trap before a burst can kill him. D25 gives
        // vulnerable Mazzinor ordinary, attributed damage.
        if lokathmor {
            let maximum = runtime.companion_policy(LIBRARY.lokathmor)?.maximum_health;
            runtime.set_encounter_damage_floor(
                boss,
                Some(health_floor(maximum, LIBRARY.trap_health_percent)),
            )?;
        }
        Ok((
            phase,
            Self {
                boss,
                lokathmor,
                form: Form::Base,
                charge_at: now.saturating_add(LIBRARY.vulnerable_us),
                wild_knowledge: actors
                    .iter()
                    .copied()
                    .filter(|actor| {
                        runtime.matches_live_creature_identity(
                            *actor,
                            LIBRARY.wild_knowledge.as_bytes(),
                        )
                    })
                    .collect(),
                vortexes: Vec::new(),
            },
        ))
    }

    pub(super) fn exit_position(&self) -> MovementLocalPosition {
        if self.lokathmor {
            EXITS.lokathmor
        } else {
            EXITS.mazzinor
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
        let expires = now.saturating_add(LIBRARY.vortex_us);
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

    pub(super) fn use_desk(&mut self, applying: bool) -> bool {
        if applying && self.waits_for_desk() {
            self.form = Form::Prepared;
            return true;
        }
        if applying || !matches!(self.form, Form::Prepared) {
            return false;
        }
        // The next native cadence performs the atomic change.
        self.form = Form::Surge { ends: 0 };
        true
    }

    pub(super) fn desk() -> MovementLocalPosition {
        position(LIBRARY.writing_desk)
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
                let key = if self.lokathmor {
                    LIBRARY.stuck
                } else {
                    LIBRARY.supercharged
                };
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
                        ends: now.saturating_add(LIBRARY.power_surge_us),
                    }
                };
            }
            Form::Surge { ends } if now >= *ends => {
                let key = if self.lokathmor {
                    LIBRARY.lokathmor
                } else {
                    LIBRARY.mazzinor
                };
                self.boss = phase.replace_form(runtime, self.boss, key, None, &map_admits)?;
                phase.attach(runtime, 0, self.boss)?;
                self.charge_at = now.saturating_add(LIBRARY.vulnerable_us);
                self.form = Form::Base;
            }
            Form::Trap {
                dark_knowledge,
                ready: false,
            } if dark_knowledge.is_none() => {
                *dark_knowledge = Some(spawn(
                    runtime,
                    LIBRARY.dark_knowledge,
                    position(LIBRARY.dark_knowledge_spawn),
                    &map_admits,
                )?);
            }
            _ => {}
        }
        Ok(())
    }
}
