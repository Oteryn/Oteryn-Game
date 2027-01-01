//! Resolve only identities carried by the current visible scene.
use crate::play::{GroundItem, PlayView};
use oteryn_client_runtime::world_interaction::{Target, world_object::WorldObjectTarget};
use oteryn_renderer::TileCoord;
use oteryn_session::world_map::MapOrigin;
impl PlayView {
    pub fn world_context_target(&self, tile: TileCoord) -> Option<Target> {
        self.world_context_target_for(tile, false)
    }
    pub(in crate::play) fn world_context_target_for(
        &self,
        tile: TileCoord,
        prefer_item: bool,
    ) -> Option<Target> {
        let item = self.scene.item_target_at(tile);
        if !prefer_item || item.is_none() {
            // NPCs and players carry look identities even though primary clicks cannot attack them.
            if let Some(entity) = self.entities.iter().rev().find(|entity| {
                entity.position.floor == self.floor
                    && entity.position.x == tile.x
                    && entity.position.y == tile.y
                    && matches!(
                        entity.detail,
                        oteryn_session::EntityDetail::Actor { .. }
                            | oteryn_session::EntityDetail::ActorWithIcons { .. }
                    )
            }) {
                return Some(Target::Creature(entity.entity));
            }
        }
        item.and_then(item_target)
    }

    /// What a look at `tile` finds: the creature or the item there, the own character, or the wall
    /// or ground itself. Only a look acts on the last two.
    pub(super) fn sight_at(&self, tile: TileCoord) -> Option<(Target, Option<GroundItem>)> {
        if let Some((own, _)) = self.own_context_creature(tile) {
            return Some((Target::Creature(own), None));
        }
        let on_tile = || {
            self.scenery
                .iter()
                .rev()
                .filter(|target| target.tile == tile)
                .filter_map(|target| target.item)
        };
        // The edge of the grass is passed over for the ground below it, as in Tibia.
        let item = on_tile()
            .find(|item| !self.scene.look_ignored(*item))
            .or_else(|| on_tile().next())?;
        Some((item_target(item)?, Some(item)))
    }

    /// The own character on `tile`. The session keeps it out of the creatures around it, so it is
    /// known by its own appearance only.
    pub fn own_context_creature(
        &self,
        tile: TileCoord,
    ) -> Option<(oteryn_session::EntityRef, Option<String>)> {
        let own = self.scene.own_identity()?;
        let entry = self
            .appearances
            .iter()
            .find(|entry| tile == self.own && entry.entity.entity.identity == own)?;
        let name = entry
            .entity
            .display_name
            .as_ref()
            .and_then(|name| name.as_str().ok())
            .filter(|name| !name.is_empty())
            .map(str::to_owned);
        Some((entry.entity.entity, name))
    }
}

/// The identity of an item on the map, if the server gave it one.
pub(super) fn item_target(item: GroundItem) -> Option<Target> {
    match item {
        GroundItem::Map {
            header,
            position,
            item,
        } => match item.origin {
            MapOrigin::Handle(handle) => Some(Target::Item(handle)),
            MapOrigin::BaseOrdinal {
                ordinal,
                object_revision,
            } => {
                let x = u16::try_from(position.x).ok()?;
                let y = u16::try_from(position.y).ok()?;
                let z = u8::try_from(position.floor).ok()?;
                let key = (u64::from(x) << 32)
                    | (u64::from(y) << 16)
                    | (u64::from(z) << 8)
                    | u64::from(ordinal);
                let mut placement = header.bundle_digest.to_vec();
                placement.extend(key.to_be_bytes());
                Some(Target::Object(WorldObjectTarget {
                    placement,
                    expected_revision: object_revision,
                }))
            }
            MapOrigin::DisplayOnly => None,
        },
        GroundItem::Entity { handle, .. } => handle.map(Target::Item),
    }
}
