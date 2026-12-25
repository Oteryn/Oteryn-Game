//! Qualification of empty, flat, unbound native map props for a Ground push.
use super::{Attrs, BundleFacts, Family, MapDefinition, MapFacts, TilePos, pickup, placement_key};
use oteryn_gameplay_items::map_pickup::{PickupFacts, flat_ground_push_quantity};
use std::num::NonZeroU32;

impl BundleFacts {
    /// Map projection reuses the move owner's exact immutable source qualification.
    pub(super) fn flat_ground_pushable(
        &self,
        pos: TilePos,
        ordinal: u8,
        id: u32,
        depths: &[u8],
        definition: NonZeroU32,
    ) -> bool {
        let key = match self
            .base_entry(pos, ordinal, id)
            .map(|entry| entry.appearance_id)
        {
            Some(2904) => "oteryn:item.tibia.i2904",
            Some(2523) => "oteryn:item.tibia.i2523",
            _ => return false,
        };
        self.flat_ground_push_entry(pos, ordinal, id, depths, key)
            .is_ok_and(|entry| {
                self.palette
                    .get(entry.palette as usize)
                    .is_some_and(|palette| {
                        palette.facts.definition == MapDefinition::Item(definition)
                    })
            })
    }

    /// The dispatcher supplies the current B3 tile depths and resolved native item key.
    /// Inventory pickup continues to use `pickup_entry`, which refuses this source.
    pub fn flat_ground_push_entry(
        &self,
        pos: TilePos,
        ordinal: u8,
        id: u32,
        depths: &[u8],
        key: &str,
    ) -> Result<pickup::EligibleEntry, pickup::Ineligible> {
        let missing = pickup::Ineligible::NotTopLevel;
        if depths.is_empty() || depths.len() > 64 || usize::from(ordinal) >= depths.len() {
            return Err(missing);
        }
        if depths.iter().any(|depth| *depth != 0) {
            return Err(pickup::Ineligible::Contents);
        }
        let placement_key = placement_key(pos, ordinal).ok_or(missing)?;
        // Assembly records no row for a plain entry of an unambiguous id.
        let plain = Attrs::default();
        let (index, attrs, dropped) = match self
            .placements
            .binary_search_by_key(&placement_key, |(key, _)| *key)
        {
            Ok(found) => {
                let placement = &self.placements[found].1;
                (placement.palette, &placement.attrs, placement.dropped)
            }
            Err(_) => (self.unique_index(id).ok_or(missing)?, &plain, false),
        };
        let palette = self.palette.get(index as usize).ok_or(missing)?;
        let appearance = match key {
            "oteryn:item.tibia.i2904" => 2904,
            "oteryn:item.tibia.i2523" => 2523,
            _ => return Err(pickup::Ineligible::NotPickupable),
        };
        if palette.family != Family::Item
            || palette.id != id
            || palette.facts.appearance_id != appearance
        {
            return Err(pickup::Ineligible::NotPickupable);
        }
        let quantity = flat_ground_push_quantity(
            key,
            PickupFacts {
                pickupable: palette.facts.pickupable,
                house: self.house_tile(pos),
                action: attrs.action.is_some(),
                unique: attrs.unique.is_some(),
                door: attrs.door.is_some(),
                depot: attrs.depot.is_some(),
                teleport: attrs.teleport.is_some(),
                dropped_teleport: dropped,
                contents: false,
                text: attrs.text.is_some(),
                description: attrs.description.is_some(),
                charges: attrs.charges.is_some(),
                quantity: attrs.count.map_or(1, u32::from),
            },
        )?;
        Ok(pickup::EligibleEntry {
            placement_key,
            origin: pos,
            ordinal,
            palette: index,
            quantity,
        })
    }
}
