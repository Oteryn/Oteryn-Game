//! Light sources of the scene and the roofs that keep them inside.
use super::*;

impl Scene {
    pub(crate) fn set_lights(&mut self, sources: Vec<oteryn_renderer::lighting::PointLight>) {
        self.sprites.lighting.world_tile_px = Some(self.view.tile_px() as f32);
        let cover = &mut self.sprites.lighting.cover;
        cover.clear();
        if let Some(anchor) = self.anchor
            && !self.world.covering_tiles.is_empty()
            && let Some(deepest) = sources.iter().map(|light| light.floor).max()
            && deepest > self.world.first_visible_floor
        {
            cover.reset(&self.view);
            let origin = self.view.origin();
            let center = i64::from(self.world.center().2);
            let left = i64::from(origin.x) + i64::from(anchor.x);
            let top = i64::from(origin.y) + i64::from(anchor.y);
            // The same perspective shift as World::project_floor_tile. Hidden
            // roofs do not cast a shadow. A light on the roof itself survives.
            for &(floor, x, y) in &self.world.covering_tiles {
                if floor < self.world.first_visible_floor || floor >= deepest {
                    continue;
                }
                let shift = i64::from(floor) - center;
                cover.cover(
                    i64::from(x) + shift - left,
                    i64::from(y) + shift - top,
                    floor,
                );
            }
        }
        self.sprites.lighting.sources = sources;
    }
}
