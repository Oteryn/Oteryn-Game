//! SV15 command owner. The client requests transitions; only the current carrier's
//! committed lethal projection can open the next pit. Commands take the spell
//! lane before the gate. Polls use a short gate check after reading durable state.

use super::{ComposedFreshAdmission, connection::AdmittedSession};
#[cfg(test)]
use crate::foundation::GameSessionId;
use crate::foundation::{ChannelRuntimeV1, MovementLocalPosition};

#[path = "arena_match/death_poll.rs"]
mod death_poll;
#[path = "arena_match/departure_poll.rs"]
mod departure_poll;
#[path = "arena_match/pit_exit.rs"]
mod pit_exit;
#[path = "arena_match/pit_reset.rs"]
mod pit_reset;
#[path = "arena_match/portal_step.rs"]
mod portal_step;
#[path = "arena_match/prize_chest.rs"]
mod prize_chest;
#[path = "arena_match/timeout_poll.rs"]
mod timeout_poll;
#[cfg(test)]
pub(in crate::gameplay_transport) use death_poll::ARENA_POLL_READ_BARRIER;
#[cfg(test)]
pub(in crate::gameplay_transport) use pit_reset::ARENA_ITEM_RESET_BARRIER;
#[cfg(test)]
pub(in crate::gameplay_transport) use portal_step::ARENA_PORTAL_COMMIT_BARRIER;

macro_rules! authority_methods {
    () => {
        fn arena_match_command(
            &self,
            _admitted: $crate::gameplay_transport::connection::AdmittedSession,
            _id: u64,
            _payload: &[u8],
        ) -> impl std::future::Future<Output = Option<Vec<u8>>> {
            async { None }
        }
    };
}
pub(super) use authority_methods;
macro_rules! composed_methods {
    () => {
        async fn arena_match_command(
            &self,
            admitted: $crate::gameplay_transport::connection::AdmittedSession,
            id: u64,
            payload: &[u8],
        ) -> Option<Vec<u8>> {
            // The command may write a lease whose answer is lost: poll again.
            self.states.arena_matches.wake_poll();
            let outcome = self.arena_match_wire(admitted, id, payload).await;
            self.states.arena_matches.wake_poll();
            outcome
        }
    };
}
pub(super) use composed_methods;

pub(super) fn walkable(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    runtime: &ChannelRuntimeV1,
    at: MovementLocalPosition,
) -> bool {
    oteryn_gameplay_dispatch_quests::gameplay_transport::arena_match::walkable(
        &owner.quests(),
        runtime,
        at,
    )
}

#[cfg(test)]
pub(in crate::gameplay_transport) fn pit_exit_open(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    session: GameSessionId,
) -> bool {
    oteryn_gameplay_dispatch_quests::gameplay_transport::arena_match::pit_exit_open(
        &owner.quests(),
        session,
    )
}

#[cfg(test)]
pub(in crate::gameplay_transport) fn expire_pit(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    session: GameSessionId,
) {
    oteryn_gameplay_dispatch_quests::gameplay_transport::arena_match::expire_pit(
        &owner.quests(),
        session,
    );
}

pub(in crate::gameplay_transport) fn tick(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    runtime: &mut ChannelRuntimeV1,
) {
    oteryn_gameplay_dispatch_quests::gameplay_transport::arena_match::tick(
        &owner.quests(),
        runtime,
    );
}

impl ComposedFreshAdmission<'_, '_, '_> {
    #[cfg(test)]
    pub(in crate::gameplay_transport) fn regression_arena_pit_time(
        &self,
        millis: u64,
    ) -> Option<()> {
        self.quests().regression_arena_pit_time(millis)
    }
    pub(in crate::gameplay_transport) async fn arena_match_wire(
        &self,
        admitted: AdmittedSession,
        id: u64,
        payload: &[u8],
    ) -> Option<Vec<u8>> {
        self.quests().arena_match_wire(admitted, id, payload).await
    }
}
