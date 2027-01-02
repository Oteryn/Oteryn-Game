//! Live item identity stays attached to the visible target, including its session binding.
use crate::input::{TargetKind, Targetable};
use oteryn_renderer::TileCoord;
use oteryn_session::world_map::{MapDefinition, MapItem, MapOrigin, MapViewHeader, WorldMapViewSnapshot};
use oteryn_session::{ActorPosition, EntityDetail, EntityRef, WorldSpatialEntity};
use std::num::NonZeroU64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroundItem {
    Map {
        header: MapViewHeader,
        position: ActorPosition,
        item: MapItem,
    },
    Entity {
        reference: EntityRef,
        position: ActorPosition,
        definition: u32,
        quantity: u32,
        handle: Option<NonZeroU64>,
    },
}

impl GroundItem {
    #[must_use]
    pub const fn definition(self) -> u32 {
        match self {
            Self::Map { item, .. } => match item.definition {
                MapDefinition::Item(reference) | MapDefinition::Terrain(reference) => {
                    reference.get()
                }
            },
            Self::Entity { definition, .. } => definition,
        }
    }

    #[must_use]
    pub const fn quantity(self) -> u32 {
        match self {
            Self::Map { item, .. } => item.count,
            Self::Entity { quantity, .. } => quantity,
        }
    }

    pub const fn floor(self) -> i16 {
        match self {
            Self::Map { position, .. } | Self::Entity { position, .. } => position.floor,
        }
    }
}

/// The items of the player's own floor.
pub(crate) fn map_targets(map: &WorldMapViewSnapshot) -> Vec<Targetable> {
    targets(map, interactive, |floor| floor == map.header.origin.floor)
}

/// The ground, borders and walls of the player's own floor; only a look reaches them.
pub(crate) fn scenery_targets(map: &WorldMapViewSnapshot) -> Vec<Targetable> {
    targets(map, |item| {
        !interactive(item) && !matches!(item.origin, MapOrigin::DisplayOnly)
    }, |floor| floor == map.header.origin.floor)
}

/// Everything on the other floors that can be seen; only a look reaches it.
pub(crate) fn other_floor_targets(map: &WorldMapViewSnapshot) -> Vec<Targetable> {
    targets(map, |_| true, |floor| {
        floor != map.header.origin.floor && floor >= map.header.first_visible_floor
    })
}

/// Whether the item can be used, moved or taken, not only looked at.
fn interactive(item: &MapItem) -> bool {
    // Echo portal appearance: native `echo_warden::portal_entry` projects
    // item i54133. Its server caller activates on step-in, never USE.
    (matches!(item.definition, MapDefinition::Item(_))
        || matches!(item.origin, MapOrigin::Handle(_)))
        && item.appearance_id != 54133
}

fn targets(
    map: &WorldMapViewSnapshot,
    kept: impl Fn(&MapItem) -> bool + Copy,
    wanted: impl Fn(i16) -> bool,
) -> Vec<Targetable> {
    map.tiles
        .iter()
        .filter(|tile| {
            wanted(tile.position.floor)
                && oteryn_session::world_map::in_window(map.header.origin, tile.position)
        })
        .flat_map(|tile| {
            tile.items.iter().filter_map(move |item| {
                kept(item).then_some(Targetable {
                        tile: TileCoord::new(tile.position.x, tile.position.y),
                        kind: TargetKind::Object,
                        glyph: false,
                        entity: None,
                        item: Some(GroundItem::Map {
                            header: map.header,
                            position: tile.position,
                            item: *item,
                        }),
                    })
            })
        })
        .collect()
}

pub(crate) fn entity_item(entity: &WorldSpatialEntity) -> Option<GroundItem> {
    match entity.detail {
        EntityDetail::Object {
            item_definition_ref,
            quantity,
            item_handle,
        }
        | EntityDetail::ObjectWithAppearance {
            item_definition_ref,
            quantity,
            item_handle,
            ..
        } => Some(GroundItem::Entity {
            reference: entity.entity,
            position: entity.position,
            definition: item_definition_ref,
            quantity,
            handle: item_handle,
        }),
        EntityDetail::Actor { .. } | EntityDetail::ActorWithIcons { .. } => None,
    }
}
