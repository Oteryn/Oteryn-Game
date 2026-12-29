impl PlayView {
    pub(in crate::play) fn receive_presentation(
        &mut self,
        events: &[PresentationEventKind],
        now: Instant,
    ) {
        self.visuals
            .retain(|cue| numbers::alive(cue, now));
        #[cfg(feature = "live-ui")]
        self.trace_combat(events, false);
        for &kind in events {
            let strike = strike::confirmed(self, kind, events, now);
            if strike.is_some() && self.combat_target.current.is_none() {
                self.combat_target.cleared = None;
            }
            #[cfg(feature = "live-ui")]
            if strike.is_some() && std::env::var_os("OTERYN_TRACE_MOTION").is_some() {
                eprintln!("motion confirmed adjacent DamageDealt");
            }
            if !numbers::merge(&mut self.visuals, kind, now, strike) {
                self.visuals.push(VisualCue { kind, received: now, strike: strike.map(|axis| (now, axis)) });
            }
        }
        let excess = self.visuals.len().saturating_sub(MAX_VISUAL_CUES);
        self.visuals.drain(..excess);
    }

    #[cfg(test)]
    pub(in crate::play) fn advance_presentation(&mut self, now: Instant) -> Result<(), BatchError> {
        self.sample_presentation(now)?;
        self.project_presentation_at(now)
    }

    /// Structural map changes rebuild the scene. A moving actor only needs a new
    /// pose and camera offset. The tick composes sprites once, after HUD updates.
    pub(in crate::play) fn sample_presentation(&mut self, now: Instant) -> Result<(), BatchError> {
        self.scene.actor_animation(now, self.walk);
        self.advance_world_animation(now)?;
        if self.appearances.iter().any(|entry| entry.entity.motion.is_some() || entry.entity.kind == oteryn_session::EntityKind::Npc) {
            self.scene.scroll = self.camera_offset(now).unwrap_or([0.; 2]);
            if self.scene.sample_actor_frame(&self.appearances, self.floor)? {
                self.weather_scene();
            }
        }
        self.hit_marks.flash = self.hit_marks.flash.filter(|received| {
            now.saturating_duration_since(*received)
                < oteryn_client_ui::analyser_hit_attribution::HIT_FLASH_LIFETIME
        });
        self.hit_marks.attackers.retain(|_, hit| attack_square_visible(*hit, now));
        self.visuals
            .retain(|cue| numbers::alive(cue, now));
        Ok(())
    }

    pub(in crate::play) fn project_presentation(&mut self, now: Instant) -> Result<(), BatchError> {
        self.scene.actor_animation(now, self.walk);
        self.advance_world_animation(now)?;
        if self.appearances.iter().any(|entry| entry.entity.motion.is_some() || entry.entity.kind == oteryn_session::EntityKind::Npc) {
            self.rebuild()?;
        }
        self.project_presentation_at(now)
    }

    /// Project overlays without advancing map animation; `rebuild` ends here, so a phase change
    /// cannot re-enter the animation sampler with a different clock.
    pub(in crate::play) fn project_presentation_at(
        &mut self,
        now: Instant,
    ) -> Result<(), BatchError> {
        // Palette pixels remain emissive: overlays must be legible in dark areas.
        let (frames, changed) = if self.preferences().show_effects {
            self.scene.visual_frames(&self.visuals, now, self.floor)?
        } else {
            (Vec::new(), false)
        };
        if changed {
            self.weather_scene();
        }
        let order = self.scene.visual_order(&self.visuals);
        self.scene.floor_visuals = floors::project(self, &frames, &order, now)?;
        self.light_scene_at(now)?;
        let game_window = self.preferences().game_window;
        let opacity = self.preferences().effect_opacity;
        let boss_opacity = self.preferences().boss_area_opacity;
        let world = self.local.world();
        let resource_options = resources::Options::from(self.preferences());
        let effects = self.preferences().show_effects;
        let own_identity = self.scene.own_identity();
        let own_ref = own_identity.and_then(|identity| {
            self.appearances
                .iter()
                .find(|entry| entry.entity.entity.identity == identity)
                .map(|entry| entry.entity.entity)
        });
        let age = now.saturating_duration_since(self.party_icon_epoch);
        let (graphics, icon_cells) = self.scene.hud_graphics();
        let font = graphics.as_deref().map(|graphics| graphics.font());
        let mut actor_options = actor_hud::Options::new(
            self.preferences(),
            self.floor,
            own_ref,
            age,
            self.shared_frontend,
            icon_cells,
        );
        actor_options.offsets = self
            .entities
            .iter()
            .filter(|entity| entity.motion.is_some() || entity.kind == oteryn_session::EntityKind::Npc)
            .map(|entity| (entity.entity, self.scene.actor_offset(entity.entity)))
            .collect();
        // Red marks the attack target; without one, green marks the followed creature.
        let attacking = self.combat_target.current.is_some();
        let opponent = self.combat_target.current.or(self.combat_target.follow).and_then(|target| self.entities.iter().find(|held| held.entity == target && held.position.floor == self.floor));
        let opponent = opponent.map(|e| (TileCoord::new(e.position.x, e.position.y), self.scene.actor_offset(e.entity)));
        let hit_flash = self.hit_marks.flash;
        // The square around whoever hit the player glides with it, like the target frame.
        let attackers: Vec<_> = self
            .entities
            .iter()
            .filter(|held| {
                game_window.attack_animation
                    && held.position.floor == self.floor
                    && self.hit_marks.attackers.get(&held.entity).is_some_and(|hit| attack_square_visible(*hit, now))
            })
            .map(|held| (TileCoord::new(held.position.x, held.position.y), self.scene.actor_offset(held.entity)))
            .collect();
        let (view, atlas, batch) = self.scene.presentation_base()?;
        for (tile, offset) in attackers {
            if !view.contains(tile) { continue; }
            // Two of 32 pixels wide and inside the target frame, which stays visible around it.
            let [x, y] = view.tile_to_screen(tile);
            let side = view.tile_px() as f32;
            let edge = (side / 16.).max(2.);
            let [x, y] = [x + offset[0] + edge, y + offset[1] + edge];
            let side = side - 2. * edge;
            for (at, size) in [([x,y], [side,edge]), ([x,y+side-edge], [side,edge]), ([x,y], [edge,side]), ([x+side-edge,y], [edge,side])] {
                pixel_rgb(batch, view, atlas, at, size, [0; 3])?;
            }
        }
        if let Some((tile, offset)) = opponent && view.contains(tile) {
            let [x, y] = view.tile_to_screen(tile);
            let [x, y] = [x + offset[0], y + offset[1]];
            let side = view.tile_px() as f32;
            if attacking && game_window.target_highlight {
                let first = batch.len();
                pixel(batch, view, atlas, [x,y], [side,side], PresentationColor::Red)?;
                batch.lighting.set_opacity(first..batch.len(), 20)?;
            }
            if game_window.combat_frames {
                let color = if attacking { [5, 0, 0] } else { [0, 5, 0] };
                for (at, size) in [([x,y], [side,2.]), ([x,y+side-2.], [side,2.]), ([x,y], [2.,side]), ([x+side-2.,y], [2.,side])] {
                    pixel_rgb(batch, view, atlas, at, size, color)?;
                }
            }
        }
        if effects && game_window.attack_animation && opacity[0] != 0 {
            for cue in &self.visuals {
                if let Some((start, axis)) = cue.strike
                    && let PresentationEventKind::ValueText { position, .. } = cue.kind
                    && position.floor == self.floor
                {
                    let tile = TileCoord::new(position.x, position.y);
                    if view.contains(tile) {
                        strike::draw(batch, view, atlas, tile, axis, now.saturating_duration_since(start), opacity[0])?;
                    }
                }
            }
        }
        let resource_start = batch.len();
        let hud_quads = resources::draw(
            batch,
            view,
            atlas,
            self.vitals.as_ref(),
            self.own,
            resource_options,
        )?;
        let resource_quads = resource_start..batch.len();
        let mut fixed = actor_hud::draw(
            batch,
            view,
            atlas,
            self.own,
            &self.entities,
            &self.party_icons,
            &self.party_summons,
            &self.guild_emblems,
            actor_options,
        )?;
        fixed.push(resource_quads);
        let fixed_start = batch.len();
        if game_window.attack_animation && let Some(received) = hit_flash
            && oteryn_client_ui::analyser_hit_attribution::hit_flash_visible(
                now.saturating_duration_since(received),
            )
        {
            batch.push_frame(
                view,
                atlas,
                self.own,
                crate::map::BLACK_CELL,
                (view.tile_px() as f32 / 12.0).max(2.0),
            )?;
        }
        draw_tutorial(batch, view, atlas, &self.tutorial_overlay, now)?;
        crate::play::feature_0233_touch_controls::view::draw(batch, view, atlas, &self.touch)?;
        fixed.push(fixed_start..batch.len());
        if !effects {
            self.scene.player_quads.extend(fixed);
            #[cfg(bevy_shell)]
            { self.scene.native_hud_quads = hud_quads; }
            return Ok(());
        }
        let mut lines = std::collections::BTreeMap::new();
        for index in order {
            let Some(cue) = self.visuals.get(index) else { continue; };
            if !game_window.visible(&cue.kind) { continue; }
            let age = now.saturating_duration_since(cue.received);
            if age >= VISUAL_LIFETIME {
                continue;
            }
            let progress = age.as_secs_f32();
            let frame = frames.get(index).and_then(Option::as_deref);
            match cue.kind {
                PresentationEventKind::ValueText {
                    position,
                    primary,
                    secondary,
                    perfect_shot,
                    ..
                } if position.floor == self.floor && age < numbers::LIFETIME => {
                    let tile = TileCoord::new(position.x, position.y);
                    if !view.contains(tile) {
                        continue;
                    }
                    let [x, y] = view.tile_to_screen(tile);
                    let ([dx, dy], alpha) = numbers::frame(age);
                    let center = x + dx;
                    let line = lines.entry((position.x, position.y)).or_insert(0_u32);
                    let top = y + dy - 12.0 * *line as f32;
                    *line += 1 + u32::from(secondary.is_some()) + u32::from(perfect_shot);
                    let start = batch.len();
                    number(batch, view, atlas, font, [center, top], primary)?;
                    if let Some(value) = secondary {
                        number(batch, view, atlas, font, [center, top - 12.0], value)?;
                    }
                    if perfect_shot {
                        let above = top - 12.0 * (1 + u32::from(secondary.is_some())) as f32;
                        let marker = tr!("Perfect Shot");
                        visual::label(batch, view, atlas, font, [center, above], marker, primary.color)?;
                    }
                    if alpha < 100 && batch.len() > start {
                        batch.lighting.set_opacity(start..batch.len(), alpha)?;
                    }
                }
                PresentationEventKind::MagicEffect {
                    position,
                    effect_id,
                    ..
                } if position.floor == self.floor => {
                    let alpha = cue.effect_alpha(opacity, boss_opacity, world.effects());
                    if alpha == 0 { continue; }
                    if let Some(draws) = frame {
                        let start = batch.len();
                        visual::sprites(batch, view, atlas, position, draws)?;
                        batch.lighting.set_opacity(start..batch.len(), alpha)?;
                        continue;
                    }
                    if progress >= 0.5 {
                        continue;
                    }
                    let tile = TileCoord::new(position.x, position.y);
                    if !view.contains(tile) {
                        continue;
                    }
                    let [x, y] = view.tile_to_screen(tile);
                    let half = view.tile_px() as f32 / 2.0;
                    let radius = 4.0 + progress * 24.0;
                    // Crystal utils_definitions.hpp: FIREWORK_YELLOW/RED/BLUE = 29/30/31.
                    let color = match effect_id {
                        1 | 14 | 30 => PresentationColor::Red,
                        7 => PresentationColor::Orange,
                        16 => PresentationColor::PastelRed,
                        24 => PresentationColor::SkyBlue,
                        27 => PresentationColor::White,
                        28 => PresentationColor::LightGreen,
                        31 => PresentationColor::Blue,
                        _ => PresentationColor::Yellow,
                    };
                    if matches!(effect_id, 29..=31) {
                        for [dx, dy] in [
                            [-1.0, 0.0],
                            [1.0, 0.0],
                            [0.0, -1.0],
                            [0.0, 1.0],
                            [-0.7, -0.7],
                            [-0.7, 0.7],
                            [0.7, -0.7],
                            [0.7, 0.7],
                        ] {
                            pixel_opacity(
                                batch,
                                view,
                                atlas,
                                [x + half + dx * radius, y + half + dy * radius],
                                [3.0, 3.0],
                                color, alpha,
                            )?;
                        }
                        continue;
                    }
                    for [dx, dy, w, h] in [
                        [-radius, -radius, radius * 2.0, 2.0],
                        [-radius, radius, radius * 2.0, 2.0],
                        [-radius, -radius, 2.0, radius * 2.0],
                        [radius, -radius, 2.0, radius * 2.0],
                    ] {
                        pixel_opacity(
                            batch,
                            view,
                            atlas,
                            [x + half + dx, y + half + dy],
                            [w, h],
                            color, alpha,
                        )?;
                    }
                }
                PresentationEventKind::SpellWords {
                    position, spell, caster
                } if position.floor == self.floor && progress < 1.0 => {
                    let own = Some(caster.identity) == own_identity;
                    if (own && !game_window.own_spells)
                        || (!own && !game_window.other_spells && self.entities.iter().any(|actor|
                            actor.entity == caster && actor.kind == oteryn_session::EntityKind::Player))
                    {
                        continue;
                    }
                    if let Some(words) = self.spell_words.get(&spell) {
                        visual::words(batch, view, atlas, font, position, words, progress)?;
                    }
                }
                PresentationEventKind::Missile { from, to, .. }
                    if from.floor == self.floor && to.floor == self.floor =>
                {
                    let alpha = cue.effect_alpha(opacity, boss_opacity, world.effects());
                    if alpha == 0 { continue; }
                    let start = batch.len();
                    visual::missile(batch, view, atlas, from, to, progress, frame)?;
                    batch.lighting.set_opacity(start..batch.len(), alpha)?;
                }
                _ => {}
            }
        }
        self.scene.player_quads.extend(fixed);
        #[cfg(bevy_shell)]
        { self.scene.native_hud_quads = hud_quads; }
        #[cfg(not(bevy_shell))]
        let _ = hud_quads;
        Ok(())
    }
}
