//! D1213: one read of the existing actor/session combat owner, on its semantic axis.

use crate::foundation::{ExactActorRef, GameSessionId};
use crate::gameplay_transport::host::{CombatHost, CombatOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::combat_lock_fact::CombatLockFact;

impl<H: CombatHost> CombatOwner<'_, '_, '_, '_, H> {
    /// Sample after both owning guards are acquired; never retain this snapshot across a wait.
    pub async fn combat_lock_fact(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> CombatLockFact {
        let states = self.states.spell_states.lock().await;
        let attack = self.states.attack.lock().await;
        CombatLockFact::read(&states, &attack, actor, session, self.host.owner_now())
    }
}
