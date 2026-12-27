//! A bounded source party rite reuses native group movement and altar receipts.

use crate::foundation::{ExactActorRef, GameSessionId, MovementPositionSnapshot};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};

pub struct Member {
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub expected: MovementPositionSnapshot,
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    pub fn party_member_has_foreign_pending(
        &self,
        member: GameSessionId,
        initiator: GameSessionId,
    ) -> bool {
        if self.states.grizzly_boss.has_pending(member)
            || self
                .states
                .quest_callbacks
                .soul_rewards
                .lock()
                .map_or(true, |p| p.contains_key(&member))
        {
            return true;
        }
        self.states
            .quest_callbacks
            .records
            .lock()
            .map_or(true, |p| {
                p.iter().any(|(owner, pending)| {
                    *owner != initiator
                        && (*owner == member || pending.participants.contains(&member))
                })
            })
    }
}
