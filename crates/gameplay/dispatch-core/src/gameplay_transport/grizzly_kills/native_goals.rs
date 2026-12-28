//! Core part of `gameplay_transport::grizzly_kills::native_goals`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recipient {
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub character: [u8; 16],
    pub lease_generation: u64,
    pub goals: Vec<String>,
    pub source: crate::durability::quest_state::kill_objectives::NativeObjectiveDeath,
}
