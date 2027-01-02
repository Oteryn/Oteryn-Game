//! Where the name, the bars and the icons of an actor hang (`Creature::drawInformation`).
use super::Scene;
use oteryn_client_domain::world::CELL_PX;
use oteryn_renderer::TileCoord;
use oteryn_session::EntityRef;

/// The height of a line of the name, and of a bar with its frame, in interface pixels.
const NAME_PX: f32 = 12.;
const BAR_PX: f32 = 4.;

/// The upper left corners over one actor, in map pixels before the camera scrolls.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Information {
    pub name: [f32; 2],
    pub bar: [f32; 2],
    /// The width of the bar with its frame.
    pub width: f32,
}

/// The first pixel of a gauge from its middle, and its width.
fn gauge_span(scale: f32) -> (f32, f32) {
    let width = (31. * scale).round();
    ((-width / 2.).floor(), width)
}

/// Moves a span of `size` pixels into the `length` pixels that the camera shows.
fn bind(at: f32, size: f32, length: f32, scroll: f32) -> f32 {
    at.min(length - size - scroll).max(-scroll)
}

impl Scene {
    /// The information over `entity` on `tile`, or over the player without one. A name is
    /// `name_width` pixels wide.
    pub fn information(
        &self,
        entity: Option<EntityRef>,
        tile: TileCoord,
        scale: f32,
        name_width: f32,
    ) -> Information {
        let zoom = self.view.tile_px() as f32 / CELL_PX as f32;
        let own = entity.is_none_or(|entity| self.own_identity == Some(entity.identity));
        let actor = entity
            .filter(|_| !own)
            .and_then(|entity| self.actor_draws.iter().find(|actor| actor.entity == entity));
        let (tile, anchor, painted) = if own {
            (self.own, self.own_anchor, self.own_stride().painted)
        } else {
            actor.map_or((tile, [0; 2], tile), |actor| {
                (actor.tile, actor.anchor, actor.stride.painted)
            })
        };
        let offset = entity.map_or([0.; 2], |entity| self.actor_offset(entity));
        let scroll = if own { [0.; 2] } else { self.scroll };
        let lift = self.tile_lift(self.world.center().2, painted);
        let [x, y] = self.view.tile_to_screen(tile);
        let point = [
            x + offset[0] + (16 - anchor[0] - lift) as f32 * zoom,
            y + offset[1] - (anchor[1] + 2 + lift) as f32 * zoom,
        ];
        let (width, height) = self.view.viewport_px();
        let view = [width as f32, height as f32];
        let (left, bar_width) = gauge_span(scale);
        let [name_height, bar_height] = [NAME_PX, BAR_PX].map(|px| px * scale);
        let under = point[1] + 3. * scale;
        let mut name = [
            bind(point[0] - name_width / 2., name_width, view[0], scroll[0]),
            bind(under - name_height, name_height, view[1], scroll[1]),
        ];
        let mut bar = [
            bind(point[0] + left, bar_width, view[0], scroll[0]),
            bind(under, bar_height, view[1], scroll[1]),
        ];
        // At the edge of the view one makes room for the other, without a jump on the way there.
        if name[1] <= -scroll[1] {
            bar[1] = name[1] + name_height;
        } else if bar[1] + bar_height + scroll[1] >= view[1] {
            name[1] = bar[1] - name_height;
        }
        Information {
            name,
            bar,
            width: bar_width,
        }
    }

    /// The information over the actor of the name at `index`.
    pub(super) fn name_information(&self, index: usize) -> Option<Information> {
        let (tile, label) = self.names.get(index)?;
        let scale = f32::from(self.label_scale) / 100.;
        let entity = self.name_entities.get(index).copied();
        Some(self.information(entity, *tile, scale, label.width * scale))
    }
}

#[cfg(any(test, feature = "test-support"))]
mod tests;
