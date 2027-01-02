// Ordinary asset lights follow the same positions and lifetimes as their rendered cues.
impl Scene {
    pub(crate) fn presentation_lights<'a>(
        &self,
        cues: impl Iterator<Item = &'a VisualCue>,
        now: Instant,
        floor: i16,
        visible_floors: &[i16],
    ) -> Vec<oteryn_renderer::lighting::PointLight> {
        let view = self.view();
        let tile_px = view.tile_px() as f32;
        cues.filter_map(|cue| {
            let source_floor = match cue.kind {
                PresentationEventKind::MagicEffect { position, .. } => position.floor,
                PresentationEventKind::Missile { from, to, .. } if from.floor == to.floor => from.floor,
                _ => return None,
            };
            let relative = source_floor.saturating_sub(floor);
            let draw_floor = self.world.center().2.saturating_add(relative);
            if !visible_floors.contains(&draw_floor) {
                return None;
            }
            let project = |at: oteryn_session::ActorPosition| {
                Some(view.tile_to_screen(oteryn_renderer::TileCoord::new(
                    at.x.checked_add(i32::from(relative))?,
                    at.y.checked_add(i32::from(relative))?,
                )))
            };
            let age = now.saturating_duration_since(cue.received);
            if age < cue.hidden {
                return None;
            }
            let (light, at) = match cue.kind {
                PresentationEventKind::MagicEffect { position, effect_id, .. } => {
                    let light = self.cache.visual_light(effect_id, false, u64::try_from(age.as_millis()).unwrap_or(u64::MAX))?;
                    (light, project(position)?)
                }
                PresentationEventKind::Missile { from, to, missile_id, .. } => {
                    let a = project(from)?;
                    let b = project(to)?;
                    let pos = crate::play::feature_0023_presentation::state::missile_origin(
                        a, b, tile_px, age.as_secs_f32(),
                    )?;
                    (self.cache.visual_light(missile_id, true, 0)?, pos)
                }
                _ => return None,
            };
            let (level,color) = light;
            Some(oteryn_renderer::lighting::PointLight { floor: draw_floor, position: [at[0]+tile_px/2.,at[1]+tile_px/2.], radius: f32::from(level)*tile_px, color: oteryn_renderer::lighting::light_color(color) })
        }).collect()
    }
}
