use crate::play::PlayView;
impl PlayView {
    pub(in crate::play) fn weather_scene(&mut self) {
        // The overlay takes a nonnegative map depth. Native floors can be signed.
        let depth = self.floor.saturating_abs();
        // Rain and snow stay outside, as the daylight does.
        let weather = self.world_weather.filter(|_| !self.scene.has_roof());
        // The cells keep their tint from scene to scene, so no weather is set as well.
        self.scene
            .set_weather(oteryn_client_ui::world_weather::overlay(weather, depth));
    }
}
