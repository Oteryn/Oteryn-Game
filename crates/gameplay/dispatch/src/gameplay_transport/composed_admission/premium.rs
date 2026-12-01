use super::*;
use oteryn_gameplay_dispatch_composedadm::premium::{self, PremiumEntry};
use oteryn_gameplay_dispatch_core::composedadm_seam::PremiumRegistrations;

impl PremiumRegistrations for PremiumSessions {
    fn admit(&mut self, account: [u8; 16], session: GameSessionId) {
        PremiumSessions::admit(self, account, session);
    }

    fn release(&mut self, account: [u8; 16], session: GameSessionId) -> bool {
        PremiumSessions::release(self, account, session)
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// The deciding transaction already runs this owner predicate under its admission locks.
    /// Carry a live PREM-1 view into it too, so waiting for reservation/DB locks cannot reuse
    /// Premium that expired after the fail-fast check. The activation latch is settled first
    /// by `begin_premium_channel_entry`; an absent coordinator stays closed.
    pub(in crate::gameplay_transport) fn channel_entry_check(
        &self,
        account: [u8; 16],
        capabilities: crate::durability::fresh_admission::CurrentCapabilityCheck,
    ) -> crate::durability::fresh_admission::CurrentCapabilityCheck {
        if !self.premium_only {
            return capabilities;
        }
        let premium = self
            .premium_coordinator
            .map(|coordinator| coordinator.view(account));
        std::sync::Arc::new(move |scope, generation, policy| {
            premium
                .as_ref()
                .is_some_and(|view| view.premium_gate().require().is_ok())
                && capabilities(scope, generation, policy)
        })
    }

    pub(in crate::gameplay_transport) async fn begin_premium_channel_entry(
        &self,
        account: [u8; 16],
        session: GameSessionId,
    ) -> Result<Option<PremiumEntry<'_, PremiumSessions>>, AdmissionRefusal> {
        premium::begin_premium_channel_entry(
            &self.states.premium_sessions,
            &self.premium,
            self.premium_only,
            account,
            session,
            async |account| self.premium_gate(account).await.require().is_ok(),
        )
        .await
    }

    pub(in crate::gameplay_transport) fn admit_premium(
        &self,
        account: [u8; 16],
        session: GameSessionId,
    ) {
        premium::admit_premium(
            &self.states.premium_sessions,
            &self.premium,
            account,
            session,
        );
    }

    pub(in crate::gameplay_transport) fn release_premium(
        &self,
        account: [u8; 16],
        session: GameSessionId,
    ) {
        premium::release_premium(
            &self.states.premium_sessions,
            &self.premium,
            account,
            session,
        );
    }
}
