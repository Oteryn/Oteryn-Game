//! Resolve source USE facts through the existing custody and composed map owners.

use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::item_use::soul_war_source::{
    SelectedSoulWarUseTarget, SoulWarUseTargetRead,
};
use crate::foundation::{ChannelRuntimeV1, ExactActorRef};
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::UseCommand;
use oteryn_protocol_oteryn::world_object::UseIntent;

pub struct CurrentSelection<'a> {
    pub command: UseCommand,
    pub actor: ExactActorRef,
    pub source: &'a TypedDefinitionRef,
    pub selected: SelectedSoulWarUseTarget,
}

impl SoulWarUseTargetRead for CurrentSelection<'_> {
    fn source_definition(&self, _: &UseIntent) -> Option<TypedDefinitionRef> {
        Some(self.source.clone())
    }
    fn current(&self, runtime: &ChannelRuntimeV1) -> bool {
        oteryn_gameplay_dispatch_core::gameplay_transport::item_use::rotten_essence::current(
            runtime,
            self.actor,
            self.command,
        )
    }
    fn resolve(&self, _: &UseIntent) -> Option<SelectedSoulWarUseTarget> {
        Some(self.selected.clone())
    }
}
