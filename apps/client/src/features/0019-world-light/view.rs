use crate::play::PlayView;
impl PlayView {
    #[cfg(bevy_shell)]
    pub(crate) fn minimap_minute(&self) -> Option<u16> {
        self.world_clock.map(|clock| clock.tibian_minute)
    }
    pub fn world_clock_text(&self) -> Option<String> {
        self.world_clock
            .map(oteryn_client_ui::world_light::clock_text)
    }
    pub(in crate::play) fn light_scene(&mut self) -> Result<(), oteryn_renderer::BatchError> {
        self.light_scene_at(std::time::Instant::now())
    }
    pub(in crate::play) fn light_scene_at(&mut self, now: std::time::Instant) -> Result<(), oteryn_renderer::BatchError> {
        if !self.preferences().show_lights {
            self.scene.set_ambient([255; 3])?;
            self.scene.set_lights(Vec::new());
            self.scene.set_floor_separator(0)?;
            return Ok(());
        }
        let graphics = self.preferences().graphics;
        let underground = self.floor.saturating_abs() > oteryn_session::world_map::SURFACE_FLOOR;
        let indoors = underground || self.scene.has_roof();
        // A neutral palette entry stays neutral at night. Apply weather and
        // user brightness below, independently of local light sources.
        // The World light does not reach under the ground at any hour.
        let server = if underground {
            [0; 3]
        } else {
            self.world_clock.map_or([255; 3], oteryn_client_ui::world_light::ambient_rgb)
        };
        let minimum = (u16::from(self.preferences().ambient_brightness) * 255 / 100) as u8;
        self.scene.set_ambient(
            graphics
                .ambient_rgb(server, indoors, self.world_weather)
                .map(|channel| channel.max(minimum)),
        )?;
        self.scene.set_floor_separator(graphics.separator)?;
        let view = self.scene.view();
        let tile_px = view.tile_px() as f32;
        let own = self.scene.own_identity();
        let minimum_personal_light = self.world_clock.is_some_and(|clock| clock.light_level < 64)
            || underground;
        // Lights are placed in world coordinates, which scroll under the walking player. The
        // player does not scroll; another actor glides towards the tile it stepped on.
        let scroll = self.camera_offset(now).unwrap_or([0.; 2]);
        let world = self.local.world();
        let visible_floors = world.draw_floors();
        let mut sources: Vec<_> = self
            .appearances
            .iter()
            .filter_map(|entry| {
                let is_own = Some(entry.entity.entity.identity) == own;
                // A predicted step moves the player before the server moves its appearance.
                let at = if is_own {
                    oteryn_session::ActorPosition {
                        x: self.own.x,
                        y: self.own.y,
                        floor: self.floor,
                    }
                } else {
                    entry.entity.position
                };
                let relative_floor = at.floor.saturating_sub(self.floor);
                let draw_floor = world.center().2.saturating_add(relative_floor);
                if at.floor != self.floor && !visible_floors.contains(&draw_floor) {
                    return None;
                }
                let (level, color) = if minimum_personal_light && is_own {
                    let (level, color) = entry.light.unwrap_or((0, 0));
                    (
                        if level == 0 { 2 } else { level },
                        if color == 0 || color > 215 { 215 } else { color },
                    )
                } else {
                    entry.light?
                };
                if level == 0 { return None; }
                let shift = i32::from(self.floor) - i32::from(at.floor);
                let [x, y] = view.tile_to_screen(oteryn_renderer::TileCoord::new(
                    at.x.checked_sub(shift)?,
                    at.y.checked_sub(shift)?,
                ));
                let [dx, dy] = if is_own {
                    scroll.map(|offset| -offset)
                } else {
                    self.scene.actor_offset(entry.entity.entity)
                };
                Some(oteryn_renderer::lighting::PointLight {
                    floor: draw_floor,
                    position: [x + dx + tile_px / 2.0, y + dy + tile_px / 2.0],
                    radius: f32::from(level) * tile_px,
                    color: oteryn_renderer::lighting::light_color(color),
                })
            })
            .collect();
        for &(at, level, color) in &world.item_lights {
            let relative = at.floor.saturating_sub(self.floor);
            let floor = world.center().2.saturating_add(relative);
            if level == 0 || !visible_floors.contains(&floor) { continue; }
            let Some((tx, ty)) = at.x.checked_add(i32::from(relative))
                .zip(at.y.checked_add(i32::from(relative))) else { continue; };
            // Cover is evaluated at each receiving tile, not at the lamp.
            let [x, y] = view.tile_to_screen(oteryn_renderer::TileCoord::new(tx, ty));
            sources.push(oteryn_renderer::lighting::PointLight {
                floor,
                position: [x + tile_px / 2., y + tile_px / 2.], radius: f32::from(level) * tile_px,
                color: oteryn_renderer::lighting::light_color(color),
            });
        }
        // Consecutive co-located lights of the same colour have the same maximum
        // as their strongest member, even before the ambient floor is applied.
        sources.dedup_by(|next, kept| {
            if next.floor != kept.floor || next.position != kept.position || next.color != kept.color { return false; }
            kept.radius = kept.radius.max(next.radius);
            true
        });
        if self.preferences().show_effects {
            let visibility = self.preferences().game_window;
            let visible = self
                .visuals
                .iter()
                .filter(|cue| visibility.visible(&cue.kind) && cue.effect_alpha(
                    self.preferences().effect_opacity, self.preferences().boss_area_opacity,
                    world.effects(),
                ) > 0);
            sources.extend(self.scene.presentation_lights(visible, now, self.floor, &visible_floors));
        }
        self.scene.set_lights(sources);
        Ok(())
    }
}
