//! Core part of `gameplay_transport::quest_callbacks::timira`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::foundation::CarrierError;
use crate::foundation::ChannelRuntimeV1;
use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;
use crate::foundation::MovementFacing;
use crate::foundation::MovementLocalPosition;
use crate::foundation::NpcPlacement;
use crate::foundation::NpcPlacementError;
use crate::foundation::RuntimeScopeRefV1;
use crate::foundation::ScopeOwnershipGeneration;

const BOSS: &str = "oteryn:creature.timira_the_many_headed";

const PEACEFUL: &str = "oteryn:npc.timira";

#[derive(Debug)]
pub struct Ending {
    pub scope: (RuntimeScopeRefV1, ScopeOwnershipGeneration),
    pub boss: ExactActorRef,
    pub party: Vec<(ExactActorRef, GameSessionId)>,
    pub finale: Option<Finale>,
}

#[derive(Debug)]
pub struct Finale {
    pub until: u64,
    pub position: MovementLocalPosition,
    pub npc: Option<ExactActorRef>,
}

impl Ending {
    pub fn arm(
        runtime: &ChannelRuntimeV1,
        actors: &[ExactActorRef],
        party: &[(ExactActorRef, GameSessionId)],
    ) -> Result<Self, CarrierError> {
        let [boss] = *actors else {
            return Err(CarrierError::PlanConflict);
        };
        if !runtime.matches_live_creature_identity(boss, BOSS.as_bytes()) {
            return Err(CarrierError::CreatureTargetMismatch);
        }
        Ok(Self {
            scope: runtime.encounter_owner_scope(),
            boss,
            party: party.to_vec(),
            finale: None,
        })
    }

    pub fn holds_room(&self, runtime: &ChannelRuntimeV1) -> bool {
        self.scope == runtime.encounter_owner_scope() && self.finale.is_some()
    }

    pub fn expire(&mut self, runtime: &mut ChannelRuntimeV1, now: u64) -> bool {
        let Some(finale) = self.finale.as_mut() else {
            return !runtime.contains_live_creature(self.boss);
        };
        if finale.until <= now {
            return finale
                .npc
                .is_none_or(|actor| runtime.remove_dynamic_npc_actor(actor).is_ok());
        }
        if finale.npc.is_none() {
            let at = finale.position;
            let (Ok(x), Ok(y), Some(floor)) = (
                u16::try_from(at.x),
                u16::try_from(at.y),
                i8::try_from(at.floor).ok().and_then(i8::checked_neg),
            ) else {
                return true;
            };
            let placement = NpcPlacement {
                x,
                y,
                floor,
                direction: MovementFacing::South,
            };
            let mut npc = runtime.place_dynamic_npc(PEACEFUL, placement);
            // When the roster is full, Timira can reuse her own slot after
            // the combat owner has settled the corpse and released its pin.
            if matches!(
                npc,
                Err(NpcPlacementError::Carrier(CarrierError::CapacityExceeded))
            ) && runtime.retains_corpse_projection(self.boss)
                && !runtime.corpse_projection_pinned(self.boss)
                && runtime.remove_encounter_actor(self.boss).is_ok()
            {
                npc = runtime.place_dynamic_npc(PEACEFUL, placement);
            }
            finale.npc = npc.ok();
        }
        false
    }
}
