impl PlayView {
    pub(in crate::play) fn receive_presentation(
        &mut self,
        events: &[PresentationEventKind],
        now: Instant,
    ) {
        self.visuals
            .retain(|cue| now.saturating_duration_since(cue.received) < VISUAL_LIFETIME);
        for &kind in events {
            if !numbers::merge(&mut self.visuals, kind, now) {
                self.visuals.push(VisualCue { kind, received: now });
            }
        }
        let excess = self.visuals.len().saturating_sub(MAX_VISUAL_CUES);
        self.visuals.drain(..excess);
    }

    pub(in crate::play) fn advance_presentation(&mut self, now: Instant) -> Result<(), BatchError> {
        self.scene.actor_animation(now, self.walk);
        self.advance_world_animation(now)?;
        if self.appearances.iter().any(|entry| entry.entity.motion.is_some()) {
            self.rebuild()?;
        }
        if self.visuals.is_empty() && !self.tutorial_overlay.enabled && self.hit_flash.is_none() {
            return Ok(());
        }
        self.hit_flash = self.hit_flash.filter(|received| {
            now.saturating_duration_since(*received)
                < oteryn_client_ui::analyser_hit_attribution::HIT_FLASH_LIFETIME
        });
        self.visuals
            .retain(|cue| now.saturating_duration_since(cue.received) < VISUAL_LIFETIME);
        self.project_presentation_at(now)
    }

    pub(in crate::play) fn project_presentation(&mut self, now: Instant) -> Result<(), BatchError> {
        self.scene.actor_animation(now, self.walk);
        self.advance_world_animation(now)?;
        if self.appearances.iter().any(|entry| entry.entity.motion.is_some()) {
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
        self.scene.floor_visuals = floors::project(self, &frames, now)?;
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
            .filter(|entity| entity.motion.is_some())
            .map(|entity| (entity.entity, self.scene.actor_offset(entity.entity)))
            .collect();
        let opponent = self.combat_target.and_then(|target| self.entities.iter().find(|held| held.entity == target && held.position.floor == self.floor));
        let opponent = opponent.map(|e| (TileCoord::new(e.position.x, e.position.y), self.scene.actor_offset(e.entity)));
        let hit_flash = self.hit_flash;
        let (view, atlas, batch) = self.scene.presentation_base()?;
        if let Some((tile, offset)) = opponent && view.contains(tile) {
            let [x, y] = view.tile_to_screen(tile);
            let [x, y] = [x + offset[0], y + offset[1]];
            let side = view.tile_px() as f32;
            if game_window.target_highlight {
                let first = batch.len();
                pixel(batch, view, atlas, [x,y], [side,side], PresentationColor::Red)?;
                batch.lighting.set_opacity(first..batch.len(), 20)?;
            }
            if game_window.combat_frames {
                for (at, size) in [([x,y], [side,2.]), ([x,y+side-2.], [side,2.]), ([x,y], [2.,side]), ([x+side-2.,y], [2.,side])] {
                    pixel(batch, view, atlas, at, size, PresentationColor::Red)?;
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
        for (index, cue) in self.visuals.iter().enumerate() {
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
                } if position.floor == self.floor && progress < 1.0 => {
                    let tile = TileCoord::new(position.x, position.y);
                    if !view.contains(tile) {
                        continue;
                    }
                    let [x, y] = view.tile_to_screen(tile);
                    let center = x + view.tile_px() as f32 / 2.0;
                    let line = lines.entry((position.x, position.y)).or_insert(0_u32);
                    let top = y - progress * 32.0 - 12.0 * *line as f32;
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
                    if progress > 1. / 1.2 && batch.len() > start {
                        let alpha = ((1. - progress) * 6. * 100.).clamp(0., 100.) as u8;
                        batch.lighting.set_opacity(start..batch.len(), alpha)?;
                    }
                }
                PresentationEventKind::MagicEffect {
                    position,
                    effect_id,
                    source,
                } if position.floor == self.floor => {
                    let alpha = if world.effects().is_boss_area(effect_id) { boss_opacity } else {
                        match source {
                            oteryn_session::PresentationSource::Own => opacity[0],
                            oteryn_session::PresentationSource::Others => opacity[1],
                            oteryn_session::PresentationSource::Creatures => opacity[2],
                            oteryn_session::PresentationSource::Global => 100,
                        }
                    };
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
                PresentationEventKind::Missile { from, to, source, .. }
                    if from.floor == self.floor && to.floor == self.floor =>
                {
                    let alpha = match source {
                        oteryn_session::PresentationSource::Own => opacity[0],
                        oteryn_session::PresentationSource::Others => opacity[1],
                        oteryn_session::PresentationSource::Creatures => opacity[2],
                        oteryn_session::PresentationSource::Global => 100,
                    };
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
