//! Mimar's two independent cannon banks and the bounded exposure after firing.
use std::time::Duration;

use crate::foundation::{CommandRef, ExactActorRef};

const CHARGE_PER_CRYSTAL: u16 = 10;
const FULL_CHARGE: u16 = 100;
const EXPOSURE: Duration = Duration::from_secs(40);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Charge {
    Loading(u16),
    Firing,
}

#[derive(Clone)]
pub(super) struct Battery {
    cannons: [ExactActorRef; 2],
    charge: [u16; 2],
    exposed_through: Option<u64>,
    /// Every command that loaded a cannon of this fight.
    loaded: Vec<CommandRef>,
}

impl Battery {
    pub(super) fn new(cannons: [ExactActorRef; 2]) -> Self {
        Self {
            cannons,
            charge: [0; 2],
            exposed_through: None,
            loaded: Vec::new(),
        }
    }

    fn index(&self, cannon: ExactActorRef) -> Option<usize> {
        self.cannons.iter().position(|actor| *actor == cannon)
    }

    /// Whether the cannon still takes a Crystal after the loads that wait for their answer.
    pub(super) fn can_load(&self, cannon: ExactActorRef, waiting: usize) -> bool {
        self.exposed_through.is_none()
            && self.index(cannon).is_some_and(|index| {
                usize::from(self.charge[index]) + waiting * usize::from(CHARGE_PER_CRYSTAL)
                    < usize::from(FULL_CHARGE)
            })
    }

    pub(super) fn has_loaded(&self, command: CommandRef) -> bool {
        self.loaded.contains(&command)
    }

    /// The active encounter calls this only after a selected unexpired Crystal
    /// has been spent by the fenced Item writer. A recovered receipt is idempotent.
    pub(super) fn load(
        &mut self,
        cannon: ExactActorRef,
        command: CommandRef,
        now: u64,
    ) -> Option<Charge> {
        let index = self.index(cannon)?;
        if self.has_loaded(command) || !self.can_load(cannon, 0) {
            return None;
        }
        self.loaded.push(command);
        self.charge[index] = (self.charge[index] + CHARGE_PER_CRYSTAL).min(FULL_CHARGE);
        if self.charge == [FULL_CHARGE; 2] {
            self.exposed_through = Some(now.saturating_add(EXPOSURE.as_micros() as u64));
            Some(Charge::Firing)
        } else {
            Some(Charge::Loading(self.charge[index]))
        }
    }

    /// The shared encounter clock first re-arms protection and then resets both bars.
    pub(super) const fn deadline(&self) -> Option<u64> {
        self.exposed_through
    }

    pub(super) fn reset_due(&self, now: u64) -> bool {
        self.exposed_through.is_some_and(|deadline| deadline <= now)
    }

    pub(super) fn reset(&mut self) {
        self.charge = [0; 2];
        self.exposed_through = None;
    }

    pub(super) const fn cannons(&self) -> [ExactActorRef; 2] {
        self.cannons
    }
}
