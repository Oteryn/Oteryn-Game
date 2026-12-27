//! Scripts that a plain USE starts without a callback row, and tiles that throw a player about.
//! Both live in Channel memory; what a player keeps comes from a row that the script credits.
use super::*;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn start_unowned_use(
        &self,
        actor: ExactActorRef,
        command: &UseCommand,
        map: &BundleMap,
        arg4: (Position, u64),
    ) -> Option<UseOutcome> {
        self.quests()
            .start_unowned_use(actor, command, map, arg4)
            .await
    }

    pub(super) async fn start_missed_use(
        &self,
        actor: ExactActorRef,
        command: &UseCommand,
        at: Position,
        rows: &[&Callback],
    ) -> UseOutcome {
        self.quests()
            .start_missed_use(actor, command, at, rows)
            .await
    }

    pub(in crate::gameplay_transport) async fn start_use(
        &self,
        actor: ExactActorRef,
        command: &UseCommand,
        at: Position,
        starts: &'static str,
    ) -> UseOutcome {
        self.quests().start_use(actor, command, at, starts).await
    }
}
