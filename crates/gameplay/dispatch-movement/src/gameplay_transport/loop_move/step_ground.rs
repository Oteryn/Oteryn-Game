//! Keeps the list of the cells that a step asks the store about
//! ([`StepGround`]). A step onto any other cell needs no connection.

use super::{ChannelRuntimeV1, MovementHost, MovementOwner, ground_pin, pin_of};
use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::creature_source_items::{SourceGroundStepKind, cloak_blood_percentage};
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::quest_state::soul_war_source::step::SourceStepKind;
use crate::gameplay_transport::actor_spell::field_step_ingress::CONTACT;
use oteryn_gameplay_dispatch_core::gameplay_transport::loop_move::step_ground::{
    StepGround, cell_of, lies_flat,
};
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;
use tokio::time::Instant;

/// The shortest rest between two reads. A read that takes longer rests as long as it took.
const REST: Duration = Duration::from_millis(50);
/// A list that nothing changed is read again after this time: for a new owner of the Channel, and
/// for a writer that announces nothing.
const REREAD: Duration = Duration::from_secs(5);

/// Whether a step onto an item of this definition can do anything but walk over it. What is
/// unknown counts as yes: the transaction of the step decides.
fn step_meets(source: &NativeGameplayState, definition: &TypedDefinitionRef) -> bool {
    let key = definition.production_key.as_str();
    let harmless = definition.family == "Item" && lies_flat(source, key, &definition.revision_ref);
    !harmless
        || cloak_blood_percentage(key).is_some()
        || CONTACT.no_pvp_removal.contains(&key)
        || key == SourceStepKind::Remorse.item_key()
        || SourceGroundStepKind::from_definition(definition).is_some()
}

/// The cells of `rows` that a step reads. `None` for a cell that nobody can name.
fn cells_to_ask(
    source: &NativeGameplayState,
    rows: &[(Vec<u8>, TypedDefinitionRef)],
) -> Option<HashSet<(i32, i32, i16)>> {
    rows.iter()
        .filter(|(_, definition)| step_meets(source, definition))
        .map(|(cell, _)| cell_of(cell))
        .collect()
}

impl<H: MovementHost> MovementOwner<'_, '_, '_, '_, H> {
    /// The list for a step under this runtime. `None` when it is out of date, and for a World
    /// without a bundle map: the step asks the store.
    pub fn step_ground_now(&self, runtime: &ChannelRuntimeV1) -> Option<Arc<StepGround>> {
        let base = self.host.bundle_map()?.overlay.base().digest();
        let (scope, pin) = pin_of(runtime);
        self.states.loop_ground.step_ground(scope, pin, base)
    }

    /// Never ends.
    pub(super) async fn keep_step_ground(&self) {
        loop {
            let began = Instant::now();
            let read = Box::pin(self.refresh_step_ground()).await.is_some();
            tokio::time::sleep(began.elapsed().max(REST)).await;
            if read {
                let _ =
                    tokio::time::timeout(REREAD, self.states.loop_ground.hazard_changed()).await;
            }
        }
    }

    /// Reads the list once. `None` when it could not be read, or while a commit has no known end:
    /// steps then ask the store as before.
    pub async fn refresh_step_ground(&self) -> Option<()> {
        let base = self.host.bundle_map()?.overlay.base().digest();
        let cache = &self.states.loop_ground;
        // Taken before the read: a hazard that is written meanwhile is not in it.
        let epoch = cache.hazard_epoch()?;
        if self.spell_lane.has_parked() || cache.has_uncertain_origins() {
            return None;
        }
        let source = self.active_generation?.native_gameplay()?;
        let (scope, pin) = ground_pin(self).await;
        if source.source_digest() != pin.0 {
            return None;
        }
        let rows = self.root.observe_step_ground(scope).await.ok()?;
        let cells = cells_to_ask(source, &rows)?;
        cache.keep_step_ground(StepGround {
            scope,
            pin,
            base,
            epoch,
            cells,
        });
        Some(())
    }
}
