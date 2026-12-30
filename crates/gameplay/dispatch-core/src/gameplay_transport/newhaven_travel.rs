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
            return storm_from_sample(u8::from(!roll));
        }
        storm_from_sample(SecureIdentifiers::random::<1>()?[0])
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

// Crystal jack_fate.lua:95. Only exact divisors of the byte range are unbiased.
fn storm_from_sample(sample: u8) -> Option<bool> {
    let one_in = crate::durability::npc_travel::TRAVEL_RULES.storm_one_in;
    one_in
        .is_power_of_two()
        .then(|| sample.is_multiple_of(one_in))
}

#[test]
fn storm_draw_uses_the_full_byte_range_without_bias() {
    let mut storms = 0;
    for sample in u8::MIN..=u8::MAX {
        assert_eq!(storm_from_sample(sample), Some(sample & 7 == 0));
        storms += usize::from(storm_from_sample(sample) == Some(true));
    }
    assert_eq!(
        storms * usize::from(crate::durability::npc_travel::TRAVEL_RULES.storm_one_in),
        256
    );
}
