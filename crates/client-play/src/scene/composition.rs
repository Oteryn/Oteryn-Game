//! Composes the sprites of a frame: the map, then the names and marks, then the minimap.
use super::Scene;
use oteryn_renderer::BatchError;

impl Scene {
    /// Painter order over the scrolled viewport and guard tiles; the target is drawn last.
    pub(super) fn rebuild_sprites(&mut self) -> Result<(), BatchError> {
        if self.defer_sprites {
            return Ok(());
        }
        #[cfg(any(test, feature = "test-support"))]
        {
            self.sprite_passes += 1;
        }
        let (mut sprites, dimmed, floor_quads, player_quads) = self.world_sprites()?;
        #[cfg(bevy_shell)]
        {
            self.floor_quads = floor_quads;
        }
        #[cfg(not(bevy_shell))]
        let _ = floor_quads;
        let atlas = self.atlas();
        self.draw_drome_hazards(&mut sprites, atlas)?;
        #[cfg(bevy_shell)]
        let map_quads = sprites.len();
        let mut player_quads: Vec<_> = player_quads.into_iter().collect();
        let scale = f32::from(self.label_scale) / 100.0;
        if !self.names.is_empty() && !(1..=200).contains(&self.label_scale) {
            return Err(BatchError::InvalidView);
        }
        for (index, (tile, label)) in self.names.iter().enumerate() {
            let name_start = sprites.len();
            if let Some(place) = self.name_information(index) {
                label.draw(&mut sprites, atlas, place.name, scale)?;
            }
            if *tile == self.own {
                player_quads.push(name_start..sprites.len());
            }
        }
        self.draw_creature_icons(&mut sprites, &mut player_quads)?;
        #[cfg(bevy_shell)]
        {
            self.map_quads = map_quads;
        }
        self.player_quads = player_quads;
        let opacity = std::mem::take(&mut sprites.lighting.opacity);
        sprites.lighting.clone_from(&self.sprites.lighting);
        sprites.lighting.opacity = opacity;
        sprites.lighting.dimmed = dimmed;
        self.sprites = sprites;
        #[cfg(bevy_shell)]
        let start = self.sprites.instances().len();
        if self.minimap {
            self.draw_minimap()?;
        }
        #[cfg(bevy_shell)]
        {
            self.minimap_quads = start..self.sprites.instances().len();
            self.native_hud_quads = 0..0;
        }
        Ok(())
    }

    #[cfg(bevy_shell)]
    pub const fn map_quads(&self) -> usize {
        self.map_quads
    }
}
