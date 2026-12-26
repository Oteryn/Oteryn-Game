//! Core part of `gameplay_transport::soul_war_callbacks::megalomania::phases`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod death;

use super::*;
use crate::movement::source_placement::SourcePlacementPlan;
pub use death::CopiedDeath;
use oteryn_gameplay_encounters::bosses::goshnars_megalomania::Effect;
use oteryn_gameplay_encounters::bosses::goshnars_megalomania::Megalomania;
use oteryn_gameplay_entities::carrier::native_source_death::SourceCreatureDeathSeal;
use std::collections::BTreeMap;
use std::collections::VecDeque;

pub const ASPECT: &str = "oteryn:creature.aspect_of_power";

#[derive(Debug)]
pub enum Capture {
    Aspect(SourcePlacementPlan),
    Boss(ExactActorRef),
}

#[derive(Debug)]
pub struct PendingAspect {
    pub begin: SourceCreatureDeathSeal,
    pub boss: Option<ExactActorRef>,
    pub green: bool,
}

#[derive(Debug, Default)]
pub struct Phases {
    pub clock: Megalomania,
    pub revision: u64,
    pub token: u64,
    pub captures: BTreeMap<u64, Capture>,
    pub pending: VecDeque<(u64, Effect)>,
    pub aspect: Option<PendingAspect>,
    pub completed_aspect: Option<SourceCreatureDeathSeal>,
    pub cleanup: Option<Vec<ExactActorRef>>,
    pub disappeared: bool,
}

impl Phases {
    pub(super) fn at_birth() -> Self {
        let mut owner = Self::default();
        owner.clock.spawned();
        owner
    }
    pub fn next_due_ms(&self) -> Option<u64> {
        self.pending
            .front()
            .map(|(due, _)| *due)
            .into_iter()
            .chain(self.clock.next_due_ms())
            .min()
    }
    pub fn next_token(&mut self, runtime: &ChannelRuntimeV1) -> Result<u64, ()> {
        if self.captures.len() >= runtime.actor_slot_capacity().checked_add(4).ok_or(())? {
            return Err(());
        }
        self.token = self.token.checked_add(1).ok_or(())?;
        Ok(self.token)
    }
    pub fn changed(&mut self) -> Result<(), ()> {
        self.revision = self.revision.checked_add(1).ok_or(())?;
        Ok(())
    }
}
