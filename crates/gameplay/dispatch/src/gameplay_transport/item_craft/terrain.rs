//! Carried terrain tools use the existing USE_WITH map route and durable item owner.
use super::*;
use crate::durability::terrain_tool::TerrainScope;
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_items::gameplay_transport::item_craft::terrain::JamRouteError;
#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_items::gameplay_transport::item_craft::terrain::{AGENT_JAM_BARRIER, TERRAIN_CHECKOUT_BARRIER};
pub(super) use oteryn_gameplay_dispatch_items::gameplay_transport::item_craft::terrain::{checkout_failure};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn commit_agent_jam(
        &self,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
        command: UseCommand,
        tool: [u8; 16],
        intent: Vec<u8>,
    ) -> Result<UseOutcome, Option<crate::gameplay_transport::HolderBusy>> {
        self.items()
            .commit_agent_jam(permit, command, tool, intent)
            .await
    }

    pub(in crate::gameplay_transport) fn terrain_scope(&self) -> Option<TerrainScope> {
        self.items().terrain_scope()
    }

    pub(super) async fn use_terrain_tool(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: Option<ItemKey>,
        target: Option<ItemKey>,
    ) -> Result<Option<UseOutcome>, ()> {
        self.items()
            .use_terrain_tool(actor, command, intent, source, target)
            .await
    }

    pub(in crate::gameplay_transport) async fn refresh_terrain_tools(&self) {
        self.items().refresh_terrain_tools().await;
    }
}
