use super::{LocalPlayState, PlayView, Scene, StepDir, TileCoord};
use crate::map::World;
use oteryn_renderer::BatchError;
use oteryn_session::WorldObjectOverlayEntry;
use std::collections::{BTreeMap, VecDeque};

impl PlayView {
    /// Keep view-owned notifications and editors inside the selected shared frontend.
    pub fn use_shared_frontend(&mut self) {
        self.shared_frontend = true;
        self.game_notifications.use_shared_frontend();
    }

    pub fn new(
        own: TileCoord,
        floor: i16,
        overlay: &[WorldObjectOverlayEntry],
    ) -> Result<Self, BatchError> {
        let local = LocalPlayState::new(World::builtin()?);
        let anchor = TileCoord::new(0, 0);
        let minimap = Default::default();
        let mut view = Self {
            #[cfg(bevy_shell)]
            last_step: None,
            shared_frontend: false,
            game_notifications: Default::default(),
            touch: Default::default(),
            creature_drag: Default::default(),
            world_context_feedback: None,
            death: Default::default(),
            movement: Default::default(),
            world_clock: None,
            served_channel: None,
            world_weather: None,
            resource_hud: Default::default(),
            party_icon_epoch: std::time::Instant::now(),
            party_summons: Default::default(),
            party_summons_refresh: None,
            party_icons_refresh: None,
            party_icons: Vec::new(),
            guild_emblems: Vec::new(),
            vitals: None,
            battle_instinct: None,
            battle_instinct_refresh: None,
            sounds: Vec::new(),
            ui_sounds: Vec::new(),
            visuals: Vec::new(),
            hit_marks: Default::default(),
            combat_target: Default::default(),
            spell_words: std::collections::BTreeMap::new(),
            #[cfg(bevy_shell)]
            spoken_spells: Default::default(),
            tutorial_overlay: Default::default(),
            own,
            facing: StepDir::South,
            floor,
            markers: BTreeMap::new(),
            scene: Scene::centered_on(local.world(), None, own, StepDir::South, &[])?,
            local,
            live_map: false,
            _minimap_editor_owner: std::sync::Arc::new(
                super::feature_local_minimap::state::EditorOwner(std::sync::Arc::clone(&minimap)),
            ),
            minimap,
            anchor,
            map_floor: None,
            in_flight: false,
            walk: None,
            prewalk: None,
            steps: Default::default(),
            inputs: VecDeque::new(),
            chase_cancelled: false,
            cursor_spell: None,
            entities: Vec::new(),
            appearances: Vec::new(),
            ground_items: Vec::new(),
            scenery: Vec::new(),
            other_floor_items: Vec::new(),
            combat_line: None,
            action_line: None,
            logout_line: None,
            server_messages: VecDeque::new(),
            message_namespace: 0,
        };
        for entry in overlay {
            view.set_marker(entry);
        }
        view.rebuild()?;
        Ok(view)
    }
}
