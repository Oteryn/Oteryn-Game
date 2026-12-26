//! Core part of `gameplay_transport::echo_warden`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod rewards;

use crate::map::overlay::AddedItem;
use crate::map::view::EntryFacts;
use crate::map::view::appearance_id;
use oteryn_gameplay_domain::domain::echo_warden::PORTAL_ITEM_ID;
use oteryn_protocol_oteryn::world_map::MapDefinition;
use std::num::NonZeroU32;

pub const PORTAL_KEY: &str = "oteryn:item.tibia.i54133";

pub const PORTAL_MARKER: &[u8] = b"oteryn:echo-portal:v1:";

pub(super) fn portal_entry(entry: &AddedItem) -> Option<EntryFacts> {
    let AddedItem::Volatile { item, .. } = entry else {
        return None;
    };
    if item.id != u32::from(PORTAL_ITEM_ID) || item.count != 1 {
        return None;
    }
    let bytes = item.attributes.strip_prefix(PORTAL_MARKER)?;
    if bytes.len() != 20 {
        return None;
    }
    let reference = NonZeroU32::new(u32::from_be_bytes(bytes[..4].try_into().ok()?))?;
    Some(EntryFacts {
        definition: MapDefinition::Item(reference),
        terrain_kind: None,
        appearance_id: appearance_id(PORTAL_KEY, None),
        blocks_projectile: false,
        pickupable: false,
        bound: true,
        count: 1,
        sub_type: 0,
    })
}
