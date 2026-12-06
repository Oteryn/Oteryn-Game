use crate::play::PlayView;
impl PlayView {
    pub(in crate::play) fn weather_scene(&mut self) {
        // The overlay takes a nonnegative map depth. Native floors can be signed.
        let depth = self.floor.saturating_abs();
        // Each call uses a rebuilt scene, so None leaves no stale weather tint.
        if let Some((color, strength)) =
            oteryn_client_ui::world_weather::overlay(self.world_weather, depth)
        {
            self.scene.set_weather(color, strength);
        }
    }
}
