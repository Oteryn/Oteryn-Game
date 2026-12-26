//! Core part of `gameplay_transport::tibiadrome::modifiers`, moved unchanged from `oteryn-gameplay-dispatch`.

#[cfg(any(test, feature = "test-support"))]
pub mod test_context;

use super::*;
use oteryn_gameplay_entities::runtime_actor_carrier::tibiadrome_modifiers::DromeModifier;
use oteryn_gameplay_entities::runtime_actor_carrier::tibiadrome_modifiers::DromeModifierEffect as Effect;
use oteryn_gameplay_entities::runtime_actor_carrier::tibiadrome_modifiers::DromeModifierState;
#[cfg(any(test, feature = "test-support"))]
pub use test_context::select as select_test_modifier;

pub struct ModifierOwner {
    pub state: DromeModifierState,
    pub pending: Vec<PendingEffect>,
    pub ordinal: u64,
    pub melee_ordinal: u64,
    pub admission_size: Option<usize>,
    pub hazards: Vec<wire::DromeHazard>,
}

pub struct PendingEffect {
    pub effect: Effect,
    pub death_source: Option<ExactActorRef>,
}

impl PendingEffect {
    pub fn ordinary(effect: Effect) -> Self {
        Self {
            effect,
            death_source: None,
        }
    }
}

impl ModifierOwner {
    pub fn begin_wave(&mut self, wave: u32, now: u64, players: usize) -> bool {
        let admission = *self.admission_size.get_or_insert(players);
        self.pending.clear();
        self.hazards.clear();
        self.state.begin_wave(wave, now, admission).is_ok()
    }
    pub fn settled(&self) -> bool {
        self.pending.is_empty()
    }
    pub fn selected(&self) -> [DromeModifier; 2] {
        self.state.selected()
    }
}
