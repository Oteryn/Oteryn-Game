//! Core part of `gameplay_transport::party_kill_settlement`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;

#[derive(Debug, Clone)]
pub struct SharedLootRecipients {
    pub party_id: [u8; 16],
    pub members: Vec<(ExactActorRef, GameSessionId)>,
}
