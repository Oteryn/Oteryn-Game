//! Checkpoint a paid movement and restore the paid source scene on a rebuilt map.

use crate::durability::character_last_position::LastVitals;
use crate::durability::quest_world_callback::paid_projection::PaidArrival;
use crate::foundation::{ChannelRuntimeV1, GameSessionId, SourceStepCommitProof};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;

pub const DREAD_LORD_SCROLL: &str = "oteryn:quest-callback/dreamer-dread-lord-scroll";

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    pub fn paid_arrival(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        session: GameSessionId,
        proof: &impl SourceStepCommitProof,
    ) -> Option<PaidArrival> {
        let (actor, _, destination, _) = proof.parts();
        let lease = runtime.bound_attacker_lease(actor, session).ok()?;
        let mut placed = self.placed_record(runtime, destination);
        let state = states.get(runtime, actor, session);
        if let Some(state) = state {
            placed.record.vitals = state
                .saved_vitals()
                .and_then(|(health, mana)| LastVitals::new(health, mana));
            placed.record.rest = Some(state.bed_rest_snapshot(self.owner_now().get()));
        }
        Some(PaidArrival {
            character: *lease.character_id().as_bytes(),
            lease_generation: lease.generation(),
            placed,
            retain_saved_vitals: state.is_none(),
        })
    }
}
