use super::Scene;
use crate::input::{TargetKind, Targetable, pick_target};
use oteryn_renderer::{BatchError, TileCoord};

impl Scene {
    /// Current target, if any.
    #[must_use]
    pub const fn target(&self) -> Option<Targetable> {
        self.target
    }

    /// The item that looking at or using this tile takes.
    pub fn item_target_at(&self, tile: TileCoord) -> Option<crate::play::GroundItem> {
        self.target
            .filter(|selected| selected.tile == tile)
            .and_then(|selected| selected.item)
            .or_else(|| {
                self.visible
                    .iter()
                    .rev()
                    .filter(|target| target.tile == tile)
                    .find_map(|target| target.item)
            })
    }

    /// Whether the map in view has a tile at this place.
    pub(crate) fn on_map(&self, tile: TileCoord) -> bool {
        self.map_tile(self.world.center().2, tile).is_some()
    }

    pub fn target_at(&self, tile: TileCoord) -> Option<Targetable> {
        // The own-actor highlight has no command identity; it must not hide an item below it.
        let on_tile = || {
            self.visible.iter().rev().filter(|target| {
                target.tile == tile && (target.entity.is_some() || target.item.is_some())
            })
        };
        on_tile()
            .find(|target| target.kind == TargetKind::Entity)
            .or_else(|| on_tile().find(|target| target.kind == TargetKind::Object))
            .copied()
    }

    /// Selects what is drawn on `tile` (entity before object). Returns the new target; a tile
    /// with nothing on it leaves the target unchanged and returns `None`.
    pub fn select_tile(&mut self, tile: TileCoord) -> Result<Option<Targetable>, BatchError> {
        let Some(picked) = pick_target(tile, &self.visible) else {
            return Ok(None);
        };
        self.stack_depth = 0;
        self.target = Some(picked);
        self.rebuild_sprites()?;
        Ok(Some(picked))
    }

    /// Selects the actor on `tile` for the keys that act on it. Without one, an item chosen
    /// from a stack is given up, and so every action takes the top thing again.
    pub(crate) fn select_actor(&mut self, tile: TileCoord) -> Result<(), BatchError> {
        let actor =
            pick_target(tile, &self.visible).filter(|picked| picked.kind == TargetKind::Entity);
        if actor.is_none() && self.target.is_none_or(|target| target.item.is_none()) {
            return Ok(());
        }
        self.stack_depth = 0;
        self.target = actor;
        self.rebuild_sprites()
    }

    /// Select the next observed item even when an actor occupies the same cell.
    pub(crate) fn cycle_stack(&mut self, tile: TileCoord) -> Result<(), BatchError> {
        let mut stack = self
            .visible
            .iter()
            .rev()
            .filter(|entry| entry.tile == tile && entry.item.is_some());
        let Some(top) = stack.clone().next().copied() else {
            return Ok(());
        };
        let current = self.target.and_then(|target| {
            if stack.clone().nth(self.stack_depth) == Some(&target) {
                Some(self.stack_depth)
            } else {
                stack.clone().position(|entry| *entry == target)
            }
        });
        let (depth, target) = current
            .and_then(|depth| stack.nth(depth + 1).map(|entry| (depth + 1, *entry)))
            .unwrap_or((0, top));
        self.stack_depth = depth;
        self.target = Some(target);
        self.rebuild_sprites()
    }

    /// Keeps a selection only while that exact visible identity still exists, wherever it is.
    pub(crate) fn retain_target(&mut self, target: Option<Targetable>) -> Result<(), BatchError> {
        self.target = target.and_then(|selected| {
            self.visible.iter().copied().find(|current| {
                use crate::play::GroundItem::Map;
                match (selected.item, current.item) {
                    (
                        Some(Map {
                            header: old,
                            position,
                            item,
                        }),
                        Some(Map {
                            header,
                            position: now,
                            item: observed,
                        }),
                    ) => {
                        selected.tile == current.tile
                            && position == now
                            && item == observed
                            && old.content_generation == header.content_generation
                            && old.bundle_digest == header.bundle_digest
                            && old.reset_epoch == header.reset_epoch
                    }
                    // An actor that walks on stays selected.
                    _ if selected.entity.is_some() => selected.entity == current.entity,
                    _ => selected == *current,
                }
            })
        });
        self.rebuild_sprites()
    }
}
