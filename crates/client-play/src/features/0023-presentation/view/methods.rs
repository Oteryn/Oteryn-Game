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
            #[cfg(bevy_shell)]
            self.hear_spell(kind);
            let Some(hidden) = repeats::hidden(&self.scene, &self.visuals, kind, now) else {
                continue;
            };
            if !numbers::merge(&mut self.visuals, kind, now, strike) {
                self.visuals.push(VisualCue { kind, received: now, hidden, strike: strike.map(|axis| (now, axis)) });
            }
        }
        let excess = self.visuals.len().saturating_sub(MAX_VISUAL_CUES);
        self.visuals.drain(..excess);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(in crate::play) fn advance_presentation(&mut self, now: Instant) -> Result<(), BatchError> {
        self.sample_presentation(now)?;
        self.project_presentation_at(now)
    }

    /// Structural map changes rebuild the scene. A moving actor only needs a new
    /// pose and camera offset. The tick composes sprites once, after HUD updates.
    pub(in crate::play) fn sample_presentation(&mut self, now: Instant) -> Result<(), BatchError> {
        self.steps.drawn_at = Some(now);
        self.scene.actor_animation(now, self.walk);
        self.advance_world_animation(now)?;
        if self.appearances.iter().any(|entry| entry.entity.motion.is_some() || entry.entity.kind == oteryn_session::EntityKind::Npc) {
            self.scene.scroll = self.camera_offset(now).unwrap_or([0.; 2]);
            if self.scene.sample_actor_frame(&self.appearances, self.floor)? {
                self.scene.open_cells();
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
        self.steps.drawn_at = Some(now);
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
        let game_window = self.preferences().game_window;
        let mut lines = Vec::with_capacity(self.visuals.len());
        for cue in &self.visuals {
            lines.push(if numbers::alive(cue, now) && game_window.visible(&cue.kind)
                && !(self.shared_frontend && matches!(cue.kind, PresentationEventKind::SpellWords { .. }))
            {
                cue_lines(&cue.kind, &self.spell_words)
            } else {
                Vec::new()
            });
        }
        let (texts, moved) = self.scene.text_lines(&lines)?;
        if changed || moved {
            self.scene.open_cells();
        }
        let order = self.scene.visual_order(&self.visuals);
        self.scene.floor_visuals = floors::project(self, &frames, &order, now)?;
        self.light_scene_at(now)?;
        #[cfg(bevy_shell)]
        self.sync_own_bar_rows();
        let value_scale = self.preferences().value_scale;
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
        let (_, icon_cells) = self.scene.hud_graphics();
        let mut actor_options = actor_hud::Options::new(
            self.preferences(),
            self.floor,
            own_ref,
            age,
            self.shared_frontend,
            icon_cells,
        );
        actor_options.npc_cells = self.scene.npc_cells();
        actor_options.offsets = self
            .entities
            .iter()
            .filter(|entity| entity.motion.is_some() || entity.kind == oteryn_session::EntityKind::Npc)
            .map(|entity| (entity.entity, self.scene.actor_offset(entity.entity)))
            .collect();
        let label = f32::from(self.preferences().creature_scale()) / 100.;
        let own_bar = self.scene.information(None, self.own, label, 0.).bar;
        actor_options.own_bar = [own_bar[0], own_bar[1] + 3. * label * f32::from(self.scene.own_bar_rows)];
        actor_options.bars = self
            .entities
            .iter()
            .filter(|entity| entity.position.floor == self.floor)
            .map(|entity| {
                let tile = TileCoord::new(entity.position.x, entity.position.y);
                let bar = if Some(entity.entity) == own_ref {
                    actor_options.own_bar
                } else {
                    self.scene.information(Some(entity.entity), tile, label, 0.).bar
                };
                (entity.entity, bar)
            })
            .collect();
        // Red marks the attack target; without one, green marks the followed creature.
        let attacking = self.combat_target.current.is_some();
        let opponent = self.combat_target.current.or(self.combat_target.follow).and_then(|target| self.entities.iter().find(|held| held.entity == target && held.position.floor == self.floor));
        let hit_flash = self.hit_marks.flash;
        // Both squares are behind the sprite of their actor: the black one of whoever hit the
        // player inside the coloured one of the opponent.
        let mut squares: Vec<_> = self
            .entities
            .iter()
            .filter(|held| {
                game_window.attack_animation
                    && held.position.floor == self.floor
                    && self.hit_marks.attackers.get(&held.entity).is_some_and(|hit| attack_square_visible(*hit, now))
            })
            .map(|held| actor_square(held, Square { inset: 2, side: 28, colour: [0; 3] }))
            .collect();
        if game_window.combat_frames && let Some(held) = opponent {
            let colour = if attacking { [5, 0, 0] } else { [0, 5, 0] };
            squares.push(actor_square(held, Square { inset: 0, side: 32, colour }));
        }
        self.scene.actor_squares = squares;
        let opponent = opponent.map(|e| (TileCoord::new(e.position.x, e.position.y), self.scene.actor_offset(e.entity)));
        let (view, atlas, batch) = self.scene.presentation_base()?;
        if attacking && game_window.target_highlight
            && let Some((tile, offset)) = opponent && view.contains(tile)
        {
            let [x, y] = view.tile_to_screen(tile);
            let side = view.tile_px() as f32;
            let first = batch.len();
            pixel(batch, view, atlas, [x + offset[0], y + offset[1]], [side,side], PresentationColor::Red)?;
            batch.lighting.set_opacity(first..batch.len(), 20)?;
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
        let mut lines = std::collections::BTreeMap::new();
        for index in order {
            let Some(cue) = self.visuals.get(index) else { continue; };
            if !game_window.visible(&cue.kind) { continue; }
            // Numbers and words have settings of their own.
            if !effects && matches!(cue.kind, PresentationEventKind::MagicEffect { .. } | PresentationEventKind::Missile { .. }) {
                continue;
            }
            let age = now.saturating_duration_since(cue.received);
            if age >= VISUAL_LIFETIME {
                continue;
            }
            let progress = age.as_secs_f32();
            let frame = frames.get(index).and_then(Option::as_deref);
            let text = texts.get(index).map_or(&[][..], Vec::as_slice);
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
                    let scale = f32::from(value_scale) / 100.;
                    let row = 12.0 * scale;
                    let line = lines.entry((position.x, position.y)).or_insert(0_u32);
                    let top = y + dy - row * *line as f32;
                    *line += 1 + u32::from(secondary.is_some()) + u32::from(perfect_shot);
                    let start = batch.len();
                    for (place, line) in text.iter().enumerate() {
                        centred(batch, atlas, line, [center, top - row * place as f32, scale])?;
                    }
                    // Without the game font, the builtin digits.
                    if text.is_empty() {
                        number(batch, view, atlas, [center, top, scale], primary)?;
                    }
                    if text.is_empty() && let Some(value) = secondary {
                        number(batch, view, atlas, [center, top - row, scale], value)?;
                    }
                    if text.is_empty() && perfect_shot {
                        let above = top - row * (1 + u32::from(secondary.is_some())) as f32;
                        let marker = tr!("Perfect Shot");
                        visual::label(batch, view, atlas, [center, above, scale], marker, primary.color)?;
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
                    // Artwork is painted with its tile.
                    if frame.is_some() || progress >= 0.5 {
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
                } if !self.shared_frontend && position.floor == self.floor && progress < 1.0 => {
                    let own = Some(caster.identity) == own_identity;
                    if (own && !game_window.own_spells)
                        || (!own && !game_window.other_spells && self.entities.iter().any(|actor|
                            actor.entity == caster && actor.kind == oteryn_session::EntityKind::Player))
                    {
                        continue;
                    }
                    if let Some(words) = self.spell_words.get(&spell) {
                        visual::words(batch, view, atlas, text.first(), position, words, progress)?;
                    }
                }
                PresentationEventKind::Missile { from, to, .. }
                    if frame.is_none() && from.floor == self.floor && to.floor == self.floor =>
                {
                    let alpha = cue.effect_alpha(opacity, boss_opacity, world.effects());
                    if alpha == 0 { continue; }
                    let start = batch.len();
                    visual::missile(batch, view, atlas, from, to, progress, None)?;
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
