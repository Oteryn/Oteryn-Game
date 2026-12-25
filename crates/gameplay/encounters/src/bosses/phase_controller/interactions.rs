//! Timed room objectives that unlock an encounter's protected actors.
use super::gates;
use oteryn_gameplay_entities::{CarrierError, ChannelRuntimeV1, ExactActorRef, GameSessionId};
use oteryn_gameplay_foundation::foundation::{RuntimeScopeRefV1, ScopeOwnershipGeneration};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Cut,
    Charge,
    Barrier(u8),
    Generator,
}

#[derive(Clone, Copy, Debug)]
pub struct Rules {
    pub cuts: u8,
    pub barriers: u8,
    pub window_us: u64,
    pub cut_interval_us: u64,
    pub duration_us: u64,
    pub charge_required: bool,
}

#[derive(Debug)]
struct Objectives {
    rules: Rules,
    deadline: u64,
    ready_at: Option<u64>,
    cuts: u8,
    next_cut: u64,
    barriers: u8,
    generator_destroyed: bool,
}

impl Objectives {
    fn allows(&self, action: Action, now: u64, charge: Option<u64>) -> bool {
        let Some(ready_at) = self.ready_at else {
            return false;
        };
        if now >= self.deadline || self.generator_destroyed {
            return false;
        }
        let window_open = now < ready_at.saturating_add(self.rules.window_us);
        match action {
            Action::Cut => window_open && self.cuts < self.rules.cuts && now >= self.next_cut,
            Action::Charge => self.rules.charge_required && charge.is_none(),
            Action::Barrier(index) => {
                index == self.barriers
                    && index < self.rules.barriers
                    && (!self.rules.charge_required || charge.is_some_and(|expires| now < expires))
            }
            Action::Generator => self.rules.cuts == 0 && self.barriers == self.rules.barriers,
        }
    }

    fn apply(&mut self, action: Action, now: u64, charge: &mut Option<u64>) {
        match action {
            Action::Cut => {
                self.cuts += 1;
                self.next_cut = now.saturating_add(self.rules.cut_interval_us);
            }
            Action::Charge => *charge = Some(now.saturating_add(self.rules.window_us)),
            Action::Barrier(_) => self.barriers += 1,
            Action::Generator => self.generator_destroyed = true,
        }
    }
}

#[derive(Debug)]
pub struct InteractionEncounter {
    objectives: Objectives,
    scope: (RuntimeScopeRefV1, ScopeOwnershipGeneration),
    activation: u64,
    pins: [[u8; 32]; 4],
    participants: Vec<(ExactActorRef, GameSessionId, Option<u64>)>,
    prerequisites: Vec<ExactActorRef>,
    protected: Vec<ExactActorRef>,
}

impl InteractionEncounter {
    pub fn bind(
        runtime: &mut ChannelRuntimeV1,
        players: &[(ExactActorRef, GameSessionId)],
        prerequisites: Vec<ExactActorRef>,
        protected: Vec<ExactActorRef>,
        rules: Rules,
        now: u64,
    ) -> Result<Self, CarrierError> {
        runtime.owner_fence()?;
        if !(1..=16).contains(&players.len())
            || prerequisites.is_empty()
            || prerequisites
                .iter()
                .chain(&protected)
                .any(|actor| !runtime.contains_live_creature(*actor))
        {
            return Err(CarrierError::PlanConflict);
        }
        if !protected.is_empty() {
            gates::protect(runtime, &protected)?;
        }
        let pin = runtime.content_pin();
        Ok(Self {
            objectives: Objectives {
                rules,
                deadline: now.saturating_add(rules.duration_us),
                ready_at: None,
                cuts: 0,
                next_cut: 0,
                barriers: 0,
                generator_destroyed: false,
            },
            scope: runtime.encounter_owner_scope(),
            activation: pin.activation_sequence(),
            pins: [
                pin.server_artifact_digest(),
                pin.client_artifact_digest(),
                pin.frame_binding_digest(),
                pin.map_revision_digest(),
            ],
            participants: players
                .iter()
                .map(|&(actor, session)| (actor, session, None))
                .collect(),
            prerequisites,
            protected,
        })
    }

    pub fn is_current(&self, runtime: &ChannelRuntimeV1) -> bool {
        let pin = runtime.content_pin();
        runtime.owner_fence().is_ok()
            && self.scope == runtime.encounter_owner_scope()
            && self.activation == pin.activation_sequence()
            && self.pins
                == [
                    pin.server_artifact_digest(),
                    pin.client_artifact_digest(),
                    pin.frame_binding_digest(),
                    pin.map_revision_digest(),
                ]
    }

    pub fn contains(&self, actor: ExactActorRef) -> bool {
        self.prerequisites.contains(&actor)
    }

    pub fn projected_death(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        actor: ExactActorRef,
        now: u64,
    ) -> Result<bool, CarrierError> {
        if !self.is_current(runtime) || !self.contains(actor) {
            return Err(CarrierError::CreatureTargetMismatch);
        }
        runtime.borrow_combat_death().projected_death(actor)?;
        self.prerequisites.retain(|target| *target != actor);
        if self.prerequisites.is_empty() {
            self.objectives.ready_at = Some(now);
        }
        Ok(true)
    }

    pub fn allows(
        &self,
        runtime: &ChannelRuntimeV1,
        player: (ExactActorRef, GameSessionId),
        action: Action,
        now: u64,
    ) -> bool {
        self.is_current(runtime)
            && self.participants.iter().any(|&(actor, session, charge)| {
                (actor, session) == player && self.objectives.allows(action, now, charge)
            })
    }

    /// Called in the same runtime turn as publication of the admitted interaction.
    pub fn apply(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        player: (ExactActorRef, GameSessionId),
        action: Action,
        now: u64,
    ) -> Result<(), CarrierError> {
        if !self.allows(runtime, player, action, now) {
            return Err(CarrierError::PlanConflict);
        }
        let (_, _, charge) = self
            .participants
            .iter_mut()
            .find(|(actor, session, _)| (*actor, *session) == player)
            .ok_or(CarrierError::PlanConflict)?;
        if action == Action::Generator && !self.protected.is_empty() {
            gates::unprotect(runtime, &self.protected)?;
        }
        self.objectives.apply(action, now, charge);
        Ok(())
    }

    pub fn finished(&self, runtime: &ChannelRuntimeV1, now: u64) -> bool {
        now >= self.objectives.deadline
            || (self.objectives.rules.cuts != 0
                && self.objectives.ready_at.is_some_and(|ready| {
                    now >= ready.saturating_add(self.objectives.rules.window_us)
                }))
            || (self.objectives.generator_destroyed
                && self
                    .protected
                    .first()
                    .is_none_or(|actor| !runtime.contains_live_creature(*actor)))
    }

    pub fn retire(&self, runtime: &mut ChannelRuntimeV1) -> Result<(), CarrierError> {
        for &actor in self.prerequisites.iter().chain(&self.protected) {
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

    #[test]
    fn podzilla_window_and_sequential_generator_guards() {
        let mut objectives = Objectives {
            rules: Rules {
                cuts: 0,
                barriers: 2,
                window_us: 45,
                cut_interval_us: 0,
                duration_us: 1000,
                charge_required: true,
            },
            deadline: 1000,
            ready_at: None,
            cuts: 0,
            next_cut: 0,
            barriers: 0,
            generator_destroyed: false,
        };
        let mut charge = None;
        assert!(!objectives.allows(Action::Charge, 10, charge));
        objectives.ready_at = Some(10);
        assert!(!objectives.allows(Action::Generator, 10, charge));
        assert!(objectives.allows(Action::Charge, 10, charge));
        objectives.apply(Action::Charge, 10, &mut charge);
        assert!(!objectives.allows(Action::Charge, 55, charge));
        assert!(!objectives.allows(Action::Barrier(0), 55, charge));
        assert!(!objectives.allows(Action::Barrier(0), 54, None));
        assert!(!objectives.allows(Action::Barrier(1), 54, charge));
        for index in 0..2 {
            assert!(objectives.allows(Action::Barrier(index), 54, charge));
            objectives.apply(Action::Barrier(index), 54, &mut charge);
            assert!(!objectives.allows(Action::Barrier(index), 54, charge));
        }
        assert!(objectives.allows(Action::Generator, 55, None));
        objectives.apply(Action::Generator, 55, &mut charge);
        assert!(!objectives.allows(Action::Generator, 56, None));
    }

    #[test]
    fn podzilla_root_window_is_bounded_and_rejects_repeated_use() {
        let mut objectives = Objectives {
            rules: Rules {
                cuts: 2,
                barriers: 0,
                window_us: 45,
                cut_interval_us: 3,
                duration_us: 1000,
                charge_required: false,
            },
            deadline: 1000,
            ready_at: Some(10),
            cuts: 0,
            next_cut: 0,
            barriers: 0,
            generator_destroyed: false,
        };
        assert!(objectives.allows(Action::Cut, 10, None));
        objectives.apply(Action::Cut, 10, &mut None);
        assert!(!objectives.allows(Action::Cut, 12, None));
        assert!(objectives.allows(Action::Cut, 13, None));
        assert!(!objectives.allows(Action::Cut, 55, None));
        objectives.apply(Action::Cut, 13, &mut None);
        assert!(!objectives.allows(Action::Cut, 16, None));
    }
}
