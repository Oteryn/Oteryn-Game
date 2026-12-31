use crate::play::PlayView;
impl PlayView {
    pub(in crate::play) fn weather_scene(&mut self) {
        // The overlay takes a nonnegative map depth. Native floors can be signed.
        let depth = self.floor.saturating_abs();
        // The cells keep their tint from scene to scene, so no weather is set as well.
        self.scene
            .set_weather(oteryn_client_ui::world_weather::overlay(
                self.world_weather,
                depth,
            ));
    }
}
