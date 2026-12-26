//! Linked deaths in the selected Ferumbras guardian fight.
//! Crystal 201189f8: rift_invader_death, ferumbras_soul_splinter and
//! ferumbras_mortal_shell_death in scripts/quests/ferumbras_ascension.
type Key = &'static str;
oteryn_gameplay_world::map::content_constants! {
    "../../../../../../content/encounters/bosses/ferumbras.json",
    splinter: Key,
    essence: Key,
    destabilized: Key,
    shell: Key,
    splinter_count: usize,
}

use super::{NativePhaseOwner, Plan, Role};
use oteryn_gameplay_entities::{
    CarrierError, ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementLocalPosition,
};

pub const SPLINTER: &str = FACTS.splinter;
pub const ESSENCE: &str = FACTS.essence;
pub const DESTABILIZED: &str = FACTS.destabilized;
pub const SHELL: &str = FACTS.shell;

pub(super) const SPLINTER_COUNT: usize = FACTS.splinter_count;
pub(super) const DESTABILIZED_ROLE: usize = 2 * SPLINTER_COUNT;
const SHELL_ROLE: usize = DESTABILIZED_ROLE + 1;
const ROLES: [Role; SHELL_ROLE + 1] = {
    let mut roles = [Role {
        creature: SPLINTER,
        after: 0,
    }; SHELL_ROLE + 1];
    let mut i = 0;
    while i < SPLINTER_COUNT {
        roles[SPLINTER_COUNT + i] = Role {
            creature: ESSENCE,
            after: 1 << i,
        };
        i += 1;
    }
    roles[DESTABILIZED_ROLE] = Role {
        creature: DESTABILIZED,
        after: (1 << SPLINTER_COUNT) - 1,
    };
    roles[SHELL_ROLE] = Role {
        creature: SHELL,
        after: 1 << DESTABILIZED_ROLE,
    };
    roles
};

pub(super) const fn plan() -> Plan {
    Plan {
        roles: &ROLES,
        terminal: 1 << SHELL_ROLE,
    }
}

#[derive(Debug)]
pub struct FerumbrasEncounter {
    pub(super) phase: NativePhaseOwner,
    anchor: MovementLocalPosition,
}

impl FerumbrasEncounter {
    pub fn bind(
        runtime: &mut ChannelRuntimeV1,
        player: (ExactActorRef, GameSessionId),
        anchor: MovementLocalPosition,
        map_admits: impl Fn(&ChannelRuntimeV1, MovementLocalPosition) -> bool,
    ) -> Result<Self, CarrierError> {
        let mut phase = NativePhaseOwner::bind(runtime, plan(), &[player])?;
        if !map_admits(runtime, anchor) {
            return Err(CarrierError::PlanConflict);
        }
        let health = runtime.companion_policy(SPLINTER)?.maximum_health;
        // The source forces all eight splinters onto the boss anchor.
        let spawned =
            runtime.commit_quest_creature_spawn(&[(SPLINTER, health, anchor); SPLINTER_COUNT])?;
        for (role, actor) in spawned.into_iter().enumerate() {
            phase.attach(runtime, role, actor)?;
        }
        Ok(Self { phase, anchor })
    }

    pub fn contains(&self, actor: ExactActorRef) -> bool {
        self.phase.actors.contains(&Some(actor))
    }

    pub fn terminal(&self) -> Option<ExactActorRef> {
        self.phase.actors[SHELL_ROLE]
    }

    pub fn is_current(&self, runtime: &ChannelRuntimeV1) -> bool {
        self.phase.current(runtime).is_ok()
    }

    pub fn completed(&self, runtime: &ChannelRuntimeV1) -> bool {
        self.phase
            .victors(runtime)
            .is_ok_and(|victors| victors.is_some())
    }

    pub fn projected_death(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        actor: ExactActorRef,
    ) -> Result<bool, CarrierError> {
        self.phase.projected_death(runtime, actor)
    }

    pub fn advance(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        map_admits: impl Fn(&ChannelRuntimeV1, MovementLocalPosition) -> bool,
    ) -> Result<(), CarrierError> {
        self.phase.current(runtime)?;
        let pending: Vec<_> = self.phase.pending().map(|(role, _)| role).collect();
        for role in pending {
            match role {
                DESTABILIZED_ROLE => {
                    // The selected route joins the Splinter phase on its deaths.
                    // Retire its exact protected Essences as the next form enters.
                    let essences: Vec<_> = self.phase.actors[SPLINTER_COUNT..DESTABILIZED_ROLE]
                        .iter()
                        .flatten()
                        .copied()
                        .filter(|actor| runtime.contains_live_creature(*actor))
                        .collect();
                    self.phase.spawn_role(
                        runtime,
                        role,
                        self.anchor,
                        &essences,
                        None,
                        &map_admits,
                    )?;
                }
                SHELL_ROLE => {
                    self.phase
                        .spawn_role(runtime, role, self.anchor, &[], None, &map_admits)?;
                }
                _ => {
                    self.phase.spawn_role_at_death(
                        runtime,
                        role,
                        role - SPLINTER_COUNT,
                        true,
                        &map_admits,
                    )?;
                }
            }
        }
        Ok(())
    }

    pub fn retire_unpinned_deaths(&self, runtime: &mut ChannelRuntimeV1) {
        if self.phase.current(runtime).is_err() {
            return;
        }
        for (role, actor) in self.phase.actors.iter().copied().enumerate() {
            if self.phase.progress.dead() & (1 << role) != 0
                && let Some(actor) = actor
                && !runtime.corpse_projection_pinned(actor)
                && runtime.source_creature_death_pending(actor) == Ok(false)
                && runtime.read_actor_position(actor).is_ok()
            {
                let _ = runtime.remove_encounter_actor(actor);
            }
        }
    }
}
