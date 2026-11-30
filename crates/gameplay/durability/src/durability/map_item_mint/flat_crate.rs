//! Empty native containers on flat immutable map tiles.
use super::super::item_transfer::ItemStackClass;
use super::{ItemDefinitionFacts, MapItemPlacement};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FlatMapCrateProof {
    bundle: [u8; 32],
    placement: u64,
    capacity: u32,
}
fn admitted_capacity(item: &ItemDefinitionFacts) -> Option<u32> {
    let capacity = match item.definition.production_key.as_str() {
        "oteryn:item.tibia.i2471" => 15,
        "oteryn:item.tibia.i2523" => 25,
        _ => return None,
    };
    (item.definition.family == "Item"
        && item.definition.revision_ref == "definition-r1"
        && item.container_capacity == Some(capacity)
        && !item.container_slot_equip_pattern
        && item.stack == ItemStackClass::NonStackable)
        .then_some(capacity)
}
impl FlatMapCrateProof {
    /// Depths come from the current qualified B3 tile, never client data.
    /// Requiring a flat tile conservatively excludes every source child entry.
    pub fn qualify(
        item: &ItemDefinitionFacts,
        bundle: [u8; 32],
        placement: u64,
        depths: &[u8],
    ) -> Option<Self> {
        let at = MapItemPlacement::of_key(placement)?;
        let capacity = admitted_capacity(item)?;
        (!depths.is_empty()
            && depths.len() <= 64
            && usize::from(at.ordinal) < depths.len()
            && depths.iter().all(|depth| *depth == 0))
        .then_some(Self { bundle, placement, capacity })
    }
    pub(super) fn matches(
        &self,
        item: &ItemDefinitionFacts,
        bundle: [u8; 32],
        placement: u64,
    ) -> bool {
        admitted_capacity(item) == Some(self.capacity)
            && self.bundle == bundle
            && self.placement == placement
    }
    pub(super) fn append_binding(&self, bytes: &mut Vec<u8>) {
        bytes.extend_from_slice(b"oteryn:flat-map-crate/v1:");
        bytes.extend_from_slice(&self.bundle);
        bytes.extend_from_slice(&self.placement.to_be_bytes());
    }
}
