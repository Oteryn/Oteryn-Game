//! Crystal 9f5a72c: cults_of_tibia/creaturescripts_destroyed_pillar.lua and
//! creaturescripts_essence_of_malice.lua. Five independent pillar/guardian branches
//! join before Essence. Spawn/removal positions remain with the source map hook.
type Key = &'static str;
oteryn_gameplay_world::map::content_constants! {
    "../../../../../../content/encounters/bosses/cults.json",
    stops: [Key; 5],
    pillar_of_summoning: (Key,u64),
    pillar_of_death: (Key,u64),
    pillar_of_protection: (Key,u64),
    pillar_of_healing: (Key,u64),
    pillar_of_draining: (Key,u64),
    eshtaba_the_conjurer: (Key,u64),
    malkhar_deathbringer: (Key,u64),
    eliz_the_unyielding: (Key,u64),
    mezlon_the_defiler: (Key,u64),
    dorokoll_the_mystic: (Key,u64),
    essence_of_malice: (Key,u64),
    destroyed_pillar: Key,
}

use super::{Plan, Role};

const ROLES: [Role; 11] = [
    Role {
        creature: FACTS.pillar_of_summoning.0,
        after: FACTS.pillar_of_summoning.1,
    },
    Role {
        creature: FACTS.pillar_of_death.0,
        after: FACTS.pillar_of_death.1,
    },
    Role {
        creature: FACTS.pillar_of_protection.0,
        after: FACTS.pillar_of_protection.1,
    },
    Role {
        creature: FACTS.pillar_of_healing.0,
        after: FACTS.pillar_of_healing.1,
    },
    Role {
        creature: FACTS.pillar_of_draining.0,
        after: FACTS.pillar_of_draining.1,
    },
    Role {
        creature: FACTS.eshtaba_the_conjurer.0,
        after: FACTS.eshtaba_the_conjurer.1,
    },
    Role {
        creature: FACTS.malkhar_deathbringer.0,
        after: FACTS.malkhar_deathbringer.1,
    },
    Role {
        creature: FACTS.eliz_the_unyielding.0,
        after: FACTS.eliz_the_unyielding.1,
    },
    Role {
        creature: FACTS.mezlon_the_defiler.0,
        after: FACTS.mezlon_the_defiler.1,
    },
    Role {
        creature: FACTS.dorokoll_the_mystic.0,
        after: FACTS.dorokoll_the_mystic.1,
    },
    Role {
        creature: FACTS.essence_of_malice.0,
        after: FACTS.essence_of_malice.1,
    },
];
pub fn plan() -> Plan {
    Plan {
        roles: &ROLES,
        terminal: 1 << 10,
    }
}

use super::NativePhaseOwner;
use oteryn_gameplay_entities::{
    CarrierError, ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementLocalPosition,
};

const STOPS: [&str; 5] = FACTS.stops;

/// Small source hook on the shared phase owner: destroyed pillars replace the five
/// stationary guardians; only those five exact replacement deaths release Essence.
#[derive(Debug)]
pub struct CultsEncounter {
    phase: NativePhaseOwner,
    stops: [ExactActorRef; 5],
    pillars_at: [MovementLocalPosition; 5],
    guardians_at: [MovementLocalPosition; 5],
    essence_at: MovementLocalPosition,
}
impl CultsEncounter {
    pub fn bind(
        runtime: &mut ChannelRuntimeV1,
        participants: &[(ExactActorRef, GameSessionId)],
        pillars: [ExactActorRef; 5],
        stops: [ExactActorRef; 5],
        essence_at: MovementLocalPosition,
    ) -> Result<Self, CarrierError> {
        let mut phase = NativePhaseOwner::bind(runtime, plan(), participants)?;
        let mut pillars_at = [essence_at; 5];
        let mut guardians_at = [essence_at; 5];
        for i in 0..5 {
            phase.attach(runtime, i, pillars[i])?;
            if !runtime.matches_live_creature_identity(stops[i], STOPS[i].as_bytes())
                || stops[..i].contains(&stops[i])
                || pillars.contains(&stops[i])
            {
                return Err(CarrierError::CreatureTargetMismatch);
            }
            pillars_at[i] = runtime.read_actor_position(pillars[i])?.position();
            guardians_at[i] = runtime.read_actor_position(stops[i])?.position();
        }
        super::gates::protect(runtime, &stops)?;
        Ok(Self {
            phase,
            stops,
            pillars_at,
            guardians_at,
            essence_at,
        })
    }
    pub fn is_current(&self, runtime: &ChannelRuntimeV1) -> bool {
        self.phase.current(runtime).is_ok()
    }
    pub fn contains(&self, actor: ExactActorRef) -> bool {
        self.phase.actors.contains(&Some(actor))
    }
    pub fn contains_terminal(&self, actor: ExactActorRef) -> bool {
        self.phase.actors[10] == Some(actor)
    }
    pub fn projected_death(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        actor: ExactActorRef,
    ) -> Result<bool, CarrierError> {
        self.phase.projected_death(runtime, actor)
    }
    /// The caller keeps the current map/owner turn across this operation. Failed
    /// replacements remain pending and can retry without recounting any death.
    pub fn advance(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        map_admits: impl Fn(&ChannelRuntimeV1, MovementLocalPosition) -> bool,
    ) -> Result<(), CarrierError> {
        self.phase.current(runtime)?;
        if self.phase.progress.completed() {
            // Retire only this encounter's exact decorations, including on a retry.
            for decoration in &mut self.phase.decorations {
                if let Some(actor) = *decoration {
                    if runtime.contains_live_creature(actor) {
                        runtime.remove_encounter_actor(actor)?;
                    }
                    *decoration = None;
                }
            }
        }
        let pending: Vec<_> = self.phase.pending().map(|(role, _)| role).collect();
        for role in pending {
            match role {
                5..=9 => {
                    let i = role - 5;
                    // A recycled or unrelated actor must never be removed as the guardian.
                    if !runtime.matches_live_creature_identity(self.stops[i], STOPS[i].as_bytes()) {
                        return Err(CarrierError::StaleActorGeneration);
                    }
                    self.phase.spawn_role(
                        runtime,
                        role,
                        self.guardians_at[i],
                        &[self.stops[i]],
                        Some((FACTS.destroyed_pillar, self.pillars_at[i])),
                        &map_admits,
                    )?;
                }
                10 => {
                    if !runtime.native_summon_cell_free(self.essence_at) {
                        return Err(CarrierError::PlanConflict);
                    }
                    self.phase.spawn_role(
                        runtime,
                        role,
                        self.essence_at,
                        &[],
                        None,
                        &map_admits,
                    )?;
                }
                _ => return Err(CarrierError::PlanConflict),
            }
        }
        Ok(())
    }
    pub fn victors(
        &self,
        runtime: &ChannelRuntimeV1,
    ) -> Result<Option<&[(ExactActorRef, GameSessionId)]>, CarrierError> {
        self.phase.victors(runtime)
    }
}
