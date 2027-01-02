//! Local view projection and character-bound preference state.
use super::*;
#[derive(Debug, Clone)]
pub(crate) struct LocalPlayState {
    character: Option<[u8; 16]>,
    pub(in crate::play) minimap_binding:
        Option<crate::play::feature_local_minimap::view::MinimapBinding>,
    pub(in crate::play) minimap_edit: u64,
    pub(in crate::play) hud_edit: u64,
    pub(in crate::play) minimap_origin: Option<oteryn_session::ActorPosition>,
    world: Arc<World>,
    pub(in crate::play) preferences: ReferencePreferences,
    pub(super) viewport: [u32; 2],
}

impl LocalPlayState {
    pub fn new(world: World) -> Self {
        Self {
            character: None,
            minimap_binding: None,
            minimap_edit: 0,
            hud_edit: 0,
            minimap_origin: None,
            world: Arc::new(world),
            preferences: ReferencePreferences::default(),
            // Until the window reports its size, room for the map at its native scale.
            viewport: [
                crate::scene::SCENE_COLUMNS * crate::scene::SCENE_TILE_PX,
                crate::scene::SCENE_ROWS * crate::scene::SCENE_TILE_PX,
            ],
        }
    }

    pub fn world(&self) -> Arc<World> {
        Arc::clone(&self.world)
    }

    pub(crate) fn set_world(&mut self, world: Arc<World>) {
        self.world = world;
    }

    /// The world to change in place. It is copied if somebody else holds it.
    pub(in crate::play) fn world_mut(&mut self) -> &mut World {
        Arc::make_mut(&mut self.world)
    }
}

impl PlayView {
    pub fn preference_character(&self) -> Option<[u8; 16]> {
        self.local.character
    }

    /// Installed only after native admission has accepted the selected character.
    pub fn set_preference_character(&mut self, character: [u8; 16]) {
        self.local.character = Some(character);
    }

    pub(in crate::play) fn apply_preference_scale(
        &mut self,
    ) -> Result<(), oteryn_renderer::BatchError> {
        self.scene
            .set_label_scale(self.preferences().creature_scale());
        let zoom = self.preferences().ui_scale;
        let tile = self
            .preferences()
            .graphics
            .tile_pixels(zoom, self.local.viewport);
        self.scene.set_zoom(tile, crate::scene::SceneSize::at(zoom))
    }

    pub fn set_world_viewport(&mut self, viewport: [u32; 2]) -> Result<(), PreferenceError> {
        if viewport.contains(&0) || self.local.viewport == viewport {
            return Ok(());
        }
        // A wider dock gap often leaves the limiting axis unchanged. Remember
        // the new bounds for the next zoom without cloning the whole play view.
        let prefs = self.preferences();
        if prefs.graphics.tile_pixels(prefs.ui_scale, viewport) == self.scene.view().tile_px() {
            self.local.viewport = viewport;
            return Ok(());
        }
        let mut candidate = self.clone();
        candidate.local.viewport = viewport;
        candidate
            .apply_preference_scale()
            .map_err(|_| PreferenceError)?;
        *self = candidate;
        Ok(())
    }

    #[must_use]
    pub const fn preferences(&self) -> &ReferencePreferences {
        &self.local.preferences
    }

    pub fn set_preferences(
        &mut self,
        preferences: ReferencePreferences,
    ) -> Result<(), PreferenceError> {
        preferences.validate()?;
        let mut candidate = self.clone();
        candidate.local.preferences = preferences;
        candidate.rebuild().map_err(|_| PreferenceError)?;
        *self = candidate;
        Ok(())
    }
}
