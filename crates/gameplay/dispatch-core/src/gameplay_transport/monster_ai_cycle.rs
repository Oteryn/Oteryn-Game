//! Core part of `gameplay_transport::monster_ai_cycle`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod companion;

use super::actor_spell::ChannelSpellStates;
use crate::foundation::ChannelRuntimeV1;
use crate::foundation::ExactActorRef;
use sha2::Digest;

impl ChannelSpellStates {
    pub fn next_monster_ai_due_us(&self, runtime: &ChannelRuntimeV1) -> u64 {
        self.encounter_phases
            .next_fire_due_us(runtime)
            .into_iter()
            .chain(runtime.activity_boss_form_due_us())
            .fold(self.next_monster_ai_pass_us, u64::min)
    }
}
