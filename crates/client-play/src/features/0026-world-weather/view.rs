use crate::play::PlayView;
#[cfg(any(bevy_shell, test))]
use oteryn_client_ui::world_weather::{Sky, sky};
impl PlayView {
    /// What the sky lays over the map, and how strongly, one to three.
    #[cfg(any(bevy_shell, test))]
    #[must_use]
    pub fn sky(&self) -> Option<(Sky, u8)> {
        if !self.preferences().graphics.weather {
            return None;
        }
        // Native floors can be signed. Rain and snow stay outside, as the daylight does.
        sky(self.world_weather, self.floor.saturating_abs()).filter(|_| !self.scene.has_roof())
    }
}
