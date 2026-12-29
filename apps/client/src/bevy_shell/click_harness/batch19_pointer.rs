//! The pointer at rest on a tile of the map.
use super::{Client, TestResult};
use bevy::prelude::*;
use oteryn_renderer::TileCoord;

impl Client {
    /// Moves the pointer to the middle of the tile and returns that window pixel.
    pub fn hover_tile(&mut self, tile: TileCoord) -> TestResult<Vec2> {
        let point = self.tile_pixel(tile)?;
        self.move_to(point)?;
        Ok(point)
    }
}
