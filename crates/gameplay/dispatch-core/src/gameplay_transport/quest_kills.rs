//! Core part of `gameplay_transport::quest_kills`, moved unchanged from `oteryn-gameplay-dispatch`.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recipient {
    pub actor: crate::foundation::ExactActorRef,
    pub session: crate::foundation::GameSessionId,
    pub character: [u8; 16],
    pub lease_generation: u64,
    pub death: crate::durability::quest_state::native_kills::NativeQuestDeath,
}
