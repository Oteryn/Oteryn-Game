//! Registers the Bestiary and the charms of `oteryn-gameplay-dispatch-progression`.
use super::ComposedFreshAdmission;
use super::connection::AdmittedSession;
use super::guild_intent::GuildReply;
use crate::foundation::CommandRef;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::charm_progression::canonical_races;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::charm_progression::{
    bestiary_race_completion_threshold, canonical_bosses, fee_change,
};
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_progression::gameplay_transport::charm_progression::offered;
pub(super) use oteryn_gameplay_dispatch_progression::gameplay_transport::charm_progression::{
    observe_guard, offered_for_sources,
};

macro_rules! authority_methods {
    () => {
        fn charm_progression_available(&self) -> bool {
            false
        }
        fn charm_progression_offers_available(&self) -> (bool, bool) {
            (self.charm_progression_available(), false)
        }
        fn charm_progression_command(
            &self,
            _admitted: $crate::gameplay_transport::connection::AdmittedSession,
            _id: u64,
            _kind: u32,
            _payload: &[u8],
        ) -> impl std::future::Future<Output = $crate::gameplay_transport::guild_intent::GuildReply>
        {
            async { $crate::gameplay_transport::guild_intent::GuildReply::Rejected }
        }
    };
}
pub(super) use authority_methods;

macro_rules! composed_methods {
    () => {
        fn charm_progression_available(&self) -> bool {
            self.charm_progression_ready()
        }
        fn charm_progression_offers_available(&self) -> (bool, bool) {
            let item_index_available = self
                .active_generation
                .and_then(crate::content::ActiveGeneration::native_gameplay)
                .and_then(|native| native.item_index())
                .is_some_and(|index| !index.is_empty());
            (self.charm_progression_available(), item_index_available)
        }
        async fn charm_progression_command(
            &self,
            admitted: connection::AdmittedSession,
            id: u64,
            kind: u32,
            payload: &[u8],
        ) -> guild_intent::GuildReply {
            self.charm_progression_wire(admitted, id, kind, payload)
                .await
        }
    };
}
pub(super) use composed_methods;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn charm_progression_ready(&self) -> bool {
        self.progression().charm_progression_ready()
    }

    pub(super) async fn charm_progression_wire(
        &self,
        admitted: AdmittedSession,
        id: u64,
        kind: u32,
        payload: &[u8],
    ) -> GuildReply {
        self.progression()
            .charm_progression_wire(admitted, id, kind, payload)
            .await
    }

    pub(super) async fn recover_charm_progression(
        &self,
        lost: &AdmittedSession,
        reference: CommandRef,
        payload: &[u8],
    ) -> Option<()> {
        self.progression()
            .recover_charm_progression(lost, reference, payload)
            .await
    }
}
