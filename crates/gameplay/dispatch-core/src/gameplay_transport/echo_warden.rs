//! Core part of `gameplay_transport::echo_warden`, moved unchanged from `oteryn-gameplay-dispatch`.

pub fn portal_key() -> &'static str {
    WARDEN.portal
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WardenContent {
    pub first_scroll: u32,
    pub last_scroll: u32,
    pub catalysts: [u32; 3],
    pub portal: &'static str,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static WARDEN: std::sync::LazyLock<WardenContent> = std::sync::LazyLock::new(|| {
    let content: WardenContent =
        serde_json::from_str(include_str!("../../../../../content/loot/echo-warden.json"))
            .expect("invalid loot/echo-warden content");
    assert!(content.first_scroll <= content.last_scroll);
    content
});

#[test]
fn load_warden_content() {
    assert!(!WARDEN.portal.is_empty());
}

pub mod rewards;

use crate::content::item_ref::ItemDefinitionIndex;
use crate::foundation::{ChannelRuntimeV1, MovementLocalPosition};
use crate::gameplay_transport::operator_event;
use crate::map::overlay::{AddedItem, ChannelOverlay, TilePos, VolatileItem};
use crate::map::view::EntryFacts;
use crate::map::view::appearance_id;
use oteryn_gameplay_domain::domain::echo_warden::PORTAL_ITEM_ID;
use oteryn_protocol_oteryn::world_map::MapDefinition;
use std::num::NonZeroU32;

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
        appearance_id: appearance_id(portal_key(), None),
        blocks_projectile: false,
        pickupable: false,
        bound: true,
        count: 1,
        sub_type: 0,
    })
}

pub fn tile(position: MovementLocalPosition) -> Option<TilePos> {
    Some(TilePos {
        x: u16::try_from(position.x).ok()?,
        y: u16::try_from(position.y).ok()?,
        floor: i8::try_from(position.floor.checked_neg()?).ok()?,
    })
}

/// Portals are volatile encounter objects. They never create a carried Item or custody row.
pub fn append_portals(
    overlay: &mut ChannelOverlay,
    runtime: &ChannelRuntimeV1,
    index: Option<&ItemDefinitionIndex>,
    now_ms: u64,
) {
    let Some(index) = index else { return };
    let Some(revision) = index.revision(portal_key()) else {
        return;
    };
    let Some(reference) = index.definition_ref("Item", portal_key(), revision) else {
        return;
    };
    for portal in runtime.echo_portals(now_ms) {
        let Some(position) = tile(portal.position) else {
            continue;
        };
        let mut attributes = PORTAL_MARKER.to_vec();
        attributes.extend_from_slice(&reference.get().to_be_bytes());
        attributes.extend_from_slice(&portal.occurrence);
        // The actor owner's monotonic timer removes it; overlay decay uses Unix time.
        if let Err(error) = overlay.add_volatile(
            position,
            VolatileItem {
                id: u32::from(PORTAL_ITEM_ID),
                count: 1,
                attributes,
            },
            None,
        ) {
            operator_event(&format!("echo_warden_portal_view_failed reason={error:?}"));
        }
    }
}
