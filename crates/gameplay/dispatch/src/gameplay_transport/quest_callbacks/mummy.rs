//! Native jar Use enters the same live control lane as other map callbacks.
use super::*;

#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::mummy::Pending;

impl ComposedFreshAdmission<'_, '_, '_> {
    #[cfg(test)]
    pub(super) async fn reconcile_mummy_use(&self, session: GameSessionId) -> bool {
        self.quests().reconcile_mummy_use(session).await
    }

    #[cfg(test)]
    pub(super) async fn use_mummy_jar(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        map: &BundleMap,
        target: &WorldObjectTarget,
        resolved: &super::super::world_map::MapObjectTarget<()>,
        step: u8,
    ) -> UseDisposition {
        self.quests()
            .use_mummy_jar(actor, command, map, target, resolved, step)
            .await
    }
}
