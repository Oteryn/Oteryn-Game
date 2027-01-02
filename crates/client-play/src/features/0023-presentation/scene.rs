//! Effect preparation precedes all UV generation, including the UI palette.
use crate::play::feature_0023_presentation::state::VisualCue;
use crate::{
    map::Draw,
    scene::{NameLabel, Scene},
};
use oteryn_renderer::BatchError;
use oteryn_session::PresentationEventKind;
use std::time::Instant;

type VisualFrames = Vec<Option<Vec<Draw>>>;

impl Scene {
    pub(crate) fn visual_frames(
        &mut self,
        cues: &[VisualCue],
        now: Instant,
        floor: i16,
    ) -> Result<(VisualFrames, bool), BatchError> {
        let visible = |kind| match kind {
            PresentationEventKind::MagicEffect { position, .. } => {
                position.floor == floor || self.world.draw_floors().contains(&position.floor)
            }
            // A missile to another floor flies over the floor it starts on.
            PresentationEventKind::Missile { from, .. } => {
                from.floor == floor || self.world.draw_floors().contains(&from.floor)
            }
            _ => false,
        };
        if !cues.iter().any(|cue| visible(cue.kind)) {
            return Ok((vec![None; cues.len()], false));
        }
        self.cache.begin(
            &self.world,
            std::env::var_os(crate::map::ASSET_DIR_ENV).map(std::path::PathBuf::from),
        );
        let frames = cues
            .iter()
            .map(|cue| {
                if !visible(cue.kind) {
                    return None;
                }
                let age = u64::try_from(now.saturating_duration_since(cue.received).as_millis())
                    .unwrap_or(u64::MAX);
                match cue.kind {
                    PresentationEventKind::MagicEffect { .. }
                        if now.saturating_duration_since(cue.received) < cue.hidden =>
                    {
                        Some(Vec::new())
                    }
                    PresentationEventKind::MagicEffect {
                        position,
                        effect_id,
                        ..
                    } => {
                        // Relative to the map centre, before projecting floors or camera scroll.
                        let offset = [
                            position.x.saturating_sub(self.own.x),
                            position.y.saturating_sub(self.own.y),
                        ];
                        self.cache.visual(effect_id, false, age, offset)
                    }
                    PresentationEventKind::Missile {
                        from,
                        to,
                        missile_id,
                        ..
                    } => self.cache.visual(
                        missile_id,
                        true,
                        age,
                        [to.x.saturating_sub(from.x), to.y.saturating_sub(from.y)],
                    ),
                    _ => None,
                }
            })
            .collect();
        let resized = self.follow_atlas()?;
        Ok((frames, resized))
    }

    /// Lines of text in the game font, one atlas cell for each letter in its colour, and whether
    /// the atlas changed its size. Nothing is laid out without the font. `levels` are the six
    /// steps of a palette colour.
    pub(crate) fn text_lines(
        &mut self,
        lines: &[Vec<(String, [u8; 3])>],
    ) -> Result<(Vec<Vec<NameLabel>>, bool), BatchError> {
        if self.cache.hud_graphics().0.is_none() || lines.iter().all(Vec::is_empty) {
            return Ok((Vec::new(), false));
        }
        self.cache.begin(
            &self.world,
            std::env::var_os(crate::map::ASSET_DIR_ENV).map(std::path::PathBuf::from),
        );
        let mut line = |(text, levels): &(String, [u8; 3])| {
            self.cache
                .text(text, levels.map(|level| level * 51), [0; 3])
        };
        let texts = lines
            .iter()
            .map(|lines| lines.iter().map(&mut line).collect())
            .collect();
        let resized = self.follow_atlas()?;
        Ok((texts, resized))
    }

    /// How long the start of an effect keeps the same one away, and how long it lasts.
    pub(crate) fn effect_timing(&self, id: u32) -> Option<[std::time::Duration; 2]> {
        self.cache.effect_timing(id)
    }

    /// The indices of `cues` in the order they are painted. As in the reference, a magic effect
    /// goes under the older ones, and one flagged as a top effect goes over all of them. The
    /// other cues keep their places.
    pub(crate) fn visual_order(&self, cues: &[VisualCue]) -> Vec<usize> {
        let (mut effects, mut top) = (Vec::new(), Vec::new());
        for (index, cue) in cues.iter().enumerate() {
            if let PresentationEventKind::MagicEffect { effect_id, .. } = cue.kind {
                if self.cache.top_effect(effect_id) {
                    top.push(index);
                } else {
                    effects.push(index);
                }
            }
        }
        let mut effects = effects.into_iter().rev().chain(top);
        cues.iter()
            .enumerate()
            .filter_map(|(index, cue)| match cue.kind {
                PresentationEventKind::MagicEffect { .. } => effects.next(),
                _ => Some(index),
            })
            .collect()
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Scene {
    pub(crate) fn prime_visual_assets(&mut self, root: std::path::PathBuf) {
        self.cache.load(Some(root));
    }

    pub(crate) fn prime_tibia_graphics(
        &mut self,
        root: std::path::PathBuf,
        pins: oteryn_client_assets::tibia_graphics::GraphicsPins,
    ) {
        self.cache.graphics_pins = Some(pins);
        self.cache.load(Some(root));
    }
}

include!("scene_lights.rs");
