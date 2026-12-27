//! Core part of `gameplay_transport::newhaven_travel`, moved unchanged from `oteryn-gameplay-dispatch-npc`.

pub mod paid;

use super::npc_command::host::SecureIdentifiers;
use super::npc_travel::FrozenTravel;
use super::npc_travel::TravelCapture;
use super::npc_travel::TravelHoldSlot;
use crate::content::newhaven_travel::NewhavenRoute;
use crate::durability::character_last_position::FinalLastPosition;
use crate::durability::npc_travel::TravelRefusal;
use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;
use oteryn_gameplay_npc::travel_prompt::TravelPrompt;
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use std::collections::HashMap;

pub type Prompt = TravelPrompt<NewhavenRoute, (EntityRef, u64, u64)>;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TravelOutcome {
    Completed,
    Refused(TravelRefusal),
}

#[derive(Clone)]
pub enum Departure {
    Tutorial(NewhavenRoute),
    Quest(Box<super::npc_command::catalogue::teleport::DepartureProof>),
    Paid(Box<crate::durability::npc_travel::PaidTravelRequest>),
}

pub struct Invocation {
    pub actor: ExactActorRef,
    pub npc: EntityRef,
    pub capture: TravelCapture,
    pub frozen: FrozenTravel,
    pub route: Departure,
    pub slot: TravelHoldSlot,
    pub committed: bool,
    pub placed: Option<FinalLastPosition>,
}

#[derive(Default)]
pub struct NewhavenTravel {
    pub prompts: std::sync::Mutex<HashMap<GameSessionId, Prompt>>,
    pub paid_prompts: std::sync::Mutex<HashMap<GameSessionId, paid::Prompt>>,
    pub holds: std::sync::Mutex<HashMap<GameSessionId, Invocation>>,
    #[cfg(any(test, feature = "test-support"))]
    pub jack_fate_test_roll: std::sync::Mutex<Option<bool>>,
}

impl NewhavenTravel {
    pub fn roll_jack_fate_storm(&self) -> Option<bool> {
        #[cfg(any(test, feature = "test-support"))]
        if let Some(roll) = self.jack_fate_test_roll.lock().ok()?.take() {
            return Some(roll);
        }
        SecureIdentifiers::random::<1>().map(|sample| sample[0] & 7 == 0)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_jack_fate_test_roll(&self, roll: bool) -> bool {
        self.jack_fate_test_roll.lock().is_ok_and(|mut slot| {
            *slot = Some(roll);
            true
        })
    }

    pub fn held(&self, session: GameSessionId) -> bool {
        self.holds.lock().map_or(true, |holds| {
            holds.get(&session).is_some_and(|held| held.slot.is_held())
        })
    }
    pub fn forget(&self, session: GameSessionId) {
        if let Ok(mut prompts) = self.paid_prompts.lock() {
            prompts.remove(&session);
        }
        if let Ok(mut prompts) = self.prompts.lock() {
            prompts.remove(&session);
        }
        if let Ok(mut holds) = self.holds.lock() {
            holds.remove(&session);
        }
    }
    pub fn death(&self, session: GameSessionId) {
        if let Ok(mut holds) = self.holds.lock()
            && let Some(held) = holds.get_mut(&session)
        {
            held.slot.cancel_for_death();
        }
    }
}
