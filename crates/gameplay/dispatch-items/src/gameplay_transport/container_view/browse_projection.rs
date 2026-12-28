//! The ephemeral full-tile item projection used by browse views.

use crate::content::item_ref::ItemDefinitionIndex;
use crate::content::native_gameplay::NativeGameplayState;
use crate::content::{ReferenceItemField, ReferenceItemSemantics};
use crate::gameplay_transport::container_view::browse_rules::{ItemFacts, display_order};
use crate::map::overlay::{ChannelOverlay, TilePos};
use crate::map::view;
use crate::map::view::{EntrySource, MapFacts};
use oteryn_gameplay_dispatch_core::gameplay_transport::item_view::{ItemKey, ViewItem};
use oteryn_protocol_oteryn::world_map::MapDefinition;
use std::num::NonZeroU32;

/// The caller proves the actor, current session, pinned generation, tile reach and map binding.
/// Read all items before paging; the ordinary map wire's ten-entry cut is not a browse limit.
pub fn project(
    overlay: &ChannelOverlay,
    facts: &impl MapFacts,
    native: &NativeGameplayState,
    index: &ItemDefinitionIndex,
    pos: TilePos,
    reset_epoch: u64,
) -> Option<Vec<ViewItem>> {
    let tile = view::compose_tile(overlay, facts, pos).ok()??;
    let base_tile = overlay.base().tile(pos.x, pos.y, pos.floor);
    let ground_ordinal = base_tile
        .as_ref()
        .and_then(|tile| tile.ground())
        .map(|(ordinal, _)| ordinal);
    let mut candidates = Vec::with_capacity(tile.entries.len());
    for entry in tile.entries {
        let MapDefinition::Item(reference) = entry.facts.definition else {
            continue;
        };
        let (unique, key) = match entry.source {
            EntrySource::Base {
                ordinal,
                placement_key,
                ..
            } => {
                // Crystal container.cpp:61 reads the item vector, not the terrain ground.
                if ground_ordinal == Some(ordinal) {
                    continue;
                }
                (
                    base_tile
                        .as_ref()
                        .is_some_and(|tile| tile.unique(ordinal).is_some()),
                    ItemKey::MapBase {
                        bundle_digest: overlay.base().digest(),
                        placement_key,
                        reset_epoch,
                    },
                )
            }
            EntrySource::Added(id) => (false, ItemKey::MapAdded(id.get())),
            EntrySource::Ground(id) => (false, ItemKey::Instance(id)),
            // Named-House custody is projected by its own current owner, never a Channel browse.
            EntrySource::House(_) => return None,
        };
        if unique {
            continue;
        }
        let (key_name, revision) = index.definition_at(reference)?;
        let Some(policy) = native.item_policy(key_name, revision) else {
            // The current generation does not prove this item's browse eligibility.
            continue;
        };
        let item_facts = definition_facts(&policy.record().semantics);
        candidates.push((
            ViewItem {
                appearance_id: entry.facts.appearance_id,
                key,
                item_definition_ref: reference,
                count: NonZeroU32::new(entry.facts.count)?,
                sub_type: entry.facts.sub_type,
            },
            item_facts,
        ));
    }
    Some(
        display_order(&candidates, |(_, facts)| *facts)
            .map(|(item, _)| *item)
            .collect(),
    )
}

pub fn definition_facts(semantics: &ReferenceItemSemantics) -> ItemFacts {
    let movable = matches!(&semantics.physical, ReferenceItemField::Known(physical)
        if physical.movable == ReferenceItemField::Known(true));
    let container = matches!(&semantics.container, ReferenceItemField::Known(container)
        if matches!(container.capacity, ReferenceItemField::Known(_)));
    ItemFacts {
        movable,
        container,
        // Current admitted item profiles do not expose both source wrapable and BLOCKPATH.
        // A Wrap transform alone does not prove Crystal item.hpp:517-518 isWrapable().
        // Keep the unqualified furniture branch out; pickupable is not a movable fallback.
        wrappable: false,
        blocks_path: true,
        unique: false,
    }
}
