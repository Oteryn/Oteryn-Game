//! Floor separation follows the actual culled painter ranges sent to the renderer.
use super::*;
type FloorQuads = Vec<(std::ops::Range<usize>, i16)>;
type Dimming = Vec<(std::ops::Range<usize>, u8)>;
type WorldSprites = (
    SpriteBatch,
    Dimming,
    FloorQuads,
    Option<std::ops::Range<usize>>,
);

/// An actor `offset` tiles away from `tile` reaches into the tile it is leaving. North and west
/// steps leave a tile that is painted later, whose ground would cover the actor.
pub(super) fn painter_tile(tile: TileCoord, offset: [f32; 2]) -> TileCoord {
    let [x, y] = offset.map(|v| v.max(0.).ceil() as i32);
    TileCoord::new(tile.x.saturating_add(x), tile.y.saturating_add(y))
}

impl Scene {
    /// The draws of an actor on `tile`, placed and lifted alike when `painted` emits them.
    fn painted_from(
        &self,
        floor: i16,
        tile: TileCoord,
        painted: TileCoord,
        draws: &[Draw],
    ) -> Vec<Draw> {
        if tile == painted {
            return draws.to_vec();
        }
        let lift = |at: TileCoord| {
            self.anchor
                .and_then(|anchor| {
                    self.world.floor_tile(
                        floor,
                        at.x.wrapping_add(anchor.x),
                        at.y.wrapping_add(anchor.y),
                    )
                })
                .map_or(0, |tile| tile.elevation)
        };
        let lift = lift(painted) - lift(tile);
        let side = oteryn_client_domain::world::CELL_PX as i32;
        let moved = [
            lift - (painted.x - tile.x) * side,
            lift - (painted.y - tile.y) * side,
        ];
        draws
            .iter()
            .map(|draw| Draw {
                offset: [draw.offset[0] + moved[0], draw.offset[1] + moved[1]],
                ..*draw
            })
            .collect()
    }

    pub(crate) fn has_roof(&self) -> bool {
        let Some(anchor) = self.anchor else {
            return false;
        };
        self.world.draw_floors().into_iter().any(|floor| {
            floor < self.world.center().2
                && self
                    .world
                    .floor_tile(floor, self.own.x + anchor.x, self.own.y + anchor.y)
                    .is_some_and(|tile| !tile.under.is_empty() || !tile.over.is_empty())
        })
    }
    pub(crate) fn set_floor_separator(&mut self, value: u8) -> Result<(), BatchError> {
        if self.floor_separator != value {
            self.floor_separator = value;
            self.rebuild_sprites()?;
        }
        Ok(())
    }
    /// The sprites in painter order, the dimmed floor ranges, the per-floor quad ranges and the
    /// quads of the player's own outfit (which a scrolling camera leaves in place).
    pub(super) fn world_sprites(&self) -> Result<WorldSprites, BatchError> {
        let (atlas, origin) = (self.atlas(), self.view.origin());
        let mut sprites = SpriteBatch::new();
        let mut lower_end = 0;
        let mut player = None::<std::ops::Range<usize>>;
        let mut floor_quads = Vec::new();
        let limit = MAX_BATCH_QUADS - usize::from(self.target.is_some() && self.target_frame);
        #[cfg(bevy_shell)]
        let floors = self.world.all_draw_floors();
        #[cfg(not(bevy_shell))]
        let floors = self.world.draw_floors();
        // Preserve the fractional part of a moving outfit until screen projection.
        // Cell identity disambiguates outfits on the same tile from scenery.
        let mut residuals = std::collections::BTreeMap::new();
        for actor in &self.actor_draws {
            if actor.residual != [0.; 2] {
                for draw in &actor.draws {
                    residuals.insert(
                        (actor.floor, actor.painted.x, actor.painted.y, draw.cell),
                        actor.residual,
                    );
                }
            }
        }
        // The camera slides the map under the player, so the player is off its tile the other way.
        let own_painted = painter_tile(
            self.own,
            self.scroll.map(|v| -v / self.view.tile_px() as f32),
        );
        for floor in floors {
            let own_floor = floor == self.world.center().2;
            let start = sprites.len();
            let own_draws: &[Draw] = if own_floor {
                self.own_draws
                    .as_deref()
                    .unwrap_or_else(|| self.world.player(self.facing))
            } else {
                &[]
            };
            let own_draws = self.painted_from(floor, self.own, own_painted, own_draws);
            {
                let emit = &mut |(x, y), draw: Draw| {
                    if sprites.len() >= limit {
                        return Ok(());
                    }
                    let at = sprites.len();
                    let side = self.view.tile_px() as f32;
                    let scale = side / oteryn_client_domain::world::CELL_PX as f32;
                    let [sx, sy] = self.view.tile_to_screen(TileCoord::new(x, y));
                    let [rx, ry] = residuals
                        .get(&(floor, x, y, draw.cell))
                        .copied()
                        .unwrap_or_default();
                    let position = [
                        sx + (draw.offset[0] as f32 + rx) * scale,
                        sy + (draw.offset[1] as f32 + ry) * scale,
                    ];
                    let (w, h) = self.view.viewport_px();
                    let pushed = position[0] + side > -side - self.scroll[0].max(0.)
                        && position[1] + side > -side - self.scroll[1].max(0.)
                        && position[0] < w as f32 + side - self.scroll[0].min(0.)
                        && position[1] < h as f32 + side - self.scroll[1].min(0.);
                    if pushed {
                        sprites.push_quad(oteryn_renderer::QuadInstance {
                            position,
                            size: [side; 2],
                            uv: atlas.uv_rect(draw.cell)?,
                        })?;
                    }
                    // Elevation shifts a draw's offset, so the own outfit is told by its cell.
                    if pushed
                        && (x, y) == (own_painted.x, own_painted.y)
                        && own_draws.iter().any(|own| own.cell == draw.cell)
                    {
                        player = Some(player.take().map_or(at..at + 1, |seen| seen.start..at + 1));
                    }
                    Ok(())
                };
                visit_scene_entities(
                    (origin.x, origin.y),
                    self.anchor.map(|anchor| (anchor.x, anchor.y)),
                    ((own_painted.x, own_painted.y), &own_draws),
                    |x, y| self.world.floor_tile(floor, x, y),
                    |x, y| {
                        let tile = TileCoord::new(x, y);
                        let has_actor = self
                            .actor_draws
                            .iter()
                            .any(|actor| actor.floor == floor && actor.tile == tile);
                        // Object markers remain below actors. Entity fallback glyphs are replaced.
                        let marker = own_floor
                            && self.visible.iter().any(|v| {
                                v.tile == tile
                                    && ((v.kind == TargetKind::Object
                                        && !v.item.is_some_and(|item| {
                                            self.object_draws.iter().any(
                                                |(position, reference, _)| {
                                                    position.floor == floor
                                                        && position.x == tile.x
                                                        && position.y == tile.y
                                                        && *reference == item.definition()
                                                },
                                            )
                                        })
                                        && (v.glyph || v.item.is_none()))
                                        || (v.glyph && v.kind != TargetKind::Object && !has_actor))
                            });
                        marker
                            .then_some(Draw {
                                cell: MARKER_CELL,
                                offset: [0, 0],
                            })
                            .into_iter()
                            .chain(
                                self.object_draws
                                    .iter()
                                    .filter(|(position, _, _)| {
                                        position.floor == floor
                                            && position.x == tile.x
                                            && position.y == tile.y
                                    })
                                    .flat_map(|(_, _, draws)| draws.iter().copied()),
                            )
                            .chain(
                                self.actor_draws
                                    .iter()
                                    .filter(|actor| actor.floor == floor && actor.painted == tile)
                                    .flat_map(|actor| {
                                        self.painted_from(
                                            floor,
                                            actor.tile,
                                            actor.painted,
                                            &actor.draws,
                                        )
                                    }),
                            )
                            .collect()
                    },
                    self.scroll.map(|v| v / self.view.tile_px() as f32),
                    &mut *emit,
                )?;
            }
            for (_, quads, alpha) in self.floor_visuals.iter().filter(|(at, _, _)| *at == floor) {
                let start = sprites.len();
                for quad in quads {
                    if sprites.len() >= limit {
                        break;
                    }
                    sprites.push_quad(*quad)?;
                }
                sprites.lighting.set_opacity(start..sprites.len(), *alpha)?;
            }
            floor_quads.push((start..sprites.len(), floor));
            if floor > self.world.center().2 {
                lower_end = sprites.len();
            }
        }
        // The floor separator is a single shadow over everything already
        // painted below the current floor, including missiles on those floors.
        let dimmed = if self.floor_separator != 0 && lower_end != 0 {
            vec![(0..lower_end, self.floor_separator)]
        } else {
            Vec::new()
        };
        if let Some(target) = self.target.filter(|_| self.target_frame) {
            sprites.push(&self.view, atlas, target.tile, crate::map::TARGET_CELL)?;
        }
        Ok((sprites, dimmed, floor_quads, player))
    }
}

#[cfg(bevy_shell)]
impl Scene {
    pub(crate) fn floor_quad_ranges(&self) -> &[(std::ops::Range<usize>, i16)] {
        &self.floor_quads
    }

    pub(crate) fn first_visible_floor(&self) -> i16 {
        self.world.first_visible_floor
    }
}

/// OTClient's default floor fading interval is 500 ms; reversals retain current opacity.
#[cfg(any(bevy_shell, test))]
pub(crate) fn fade_alpha(alpha: f32, visible: bool, elapsed_seconds: f32) -> f32 {
    let step = elapsed_seconds / 0.5;
    if visible {
        (alpha + step).min(1.0)
    } else {
        (alpha - step).max(0.0)
    }
}

#[cfg(test)]
mod floorfade_tests {
    #[test]
    fn floor_fade_alpha_over_time() {
        assert_eq!(super::fade_alpha(1.0, false, 0.0), 1.0);
        assert_eq!(super::fade_alpha(1.0, false, 0.25), 0.5);
        assert_eq!(super::fade_alpha(1.0, false, 0.5), 0.0);
        assert_eq!(super::fade_alpha(0.0, true, 0.25), 0.5);
        assert_eq!(super::fade_alpha(0.5, true, 0.125), 0.75);
    }
}
