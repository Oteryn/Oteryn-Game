//! Supported local graphics requests. Engine and AA reflect the actual renderer build.
use serde::{Deserialize, Serialize};
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct GraphicsPreferences {
    pub engine: oteryn_renderer::GraphicsEngine,
    pub antialiasing: oteryn_renderer::Antialiasing,
    pub ambient: u8,
    pub separator: u8,
    pub indoor: u8,
    pub cloud: u8,
    pub fullscreen: bool,
    pub vsync: bool,
    pub integer_scaling: bool,
    pub even_scaling: bool,
    pub fit_viewport: bool,
    pub monitor: u16,
    pub remembered_foreground_fps: u16,
    /// How long an upper floor takes to appear or disappear; zero changes it at once.
    pub floor_fade_ms: u16,
    /// Fog, rain and snow over the map.
    pub weather: bool,
}
impl Default for GraphicsPreferences {
    fn default() -> Self {
        Self {
            engine: oteryn_renderer::GRAPHICS_ENGINE,
            antialiasing: oteryn_renderer::ANTIALIASING,
            ambient: 0,
            separator: 70,
            indoor: 0,
            cloud: 0,
            fullscreen: false,
            vsync: true,
            integer_scaling: false,
            even_scaling: false,
            fit_viewport: true,
            monitor: 0,
            remembered_foreground_fps: 60,
            floor_fade_ms: 500,
            weather: true,
        }
    }
}
impl GraphicsPreferences {
    pub fn presentation(self) -> oteryn_renderer::PresentationMode {
        if self.vsync {
            oteryn_renderer::PresentationMode::Synchronized
        } else {
            oteryn_renderer::PresentationMode::Unlocked
        }
    }
    pub fn tile_pixels(self, zoom: u16, viewport: [u32; 2]) -> u32 {
        // Closer shows fewer tiles in the same place, so each of them may be larger.
        let size = crate::scene::SceneSize::at(zoom);
        let fit = (viewport[0] / size.columns)
            .min(viewport[1] / size.rows)
            .max(1);
        // At 100% fullscreen zoom, one square tile uses the largest whole-pixel
        // side that fits both axes of the playable region (excluding the HUD).
        // Keep the same TileView for rendering, movement and pointer picking.
        let requested = if self.fit_viewport {
            fit
        } else if self.fullscreen {
            ((u64::from(fit) * u64::from(zoom.min(100)) / 100) as u32).max(1)
        } else {
            crate::scene::SCENE_TILE_PX * u32::from(zoom) / 100
        };
        if self.even_scaling {
            let step = 2 * oteryn_renderer::PAGE_CELL_PX;
            if fit < step {
                return fit.min(oteryn_renderer::PAGE_CELL_PX);
            }
            ((requested + step / 2) / step).clamp(1, fit / step) * step
        } else if self.integer_scaling {
            let cell = oteryn_renderer::PAGE_CELL_PX;
            if fit < cell {
                return fit;
            }
            ((requested + cell / 2) / cell)
                .max(1)
                .min((fit / cell).max(1))
                * cell
        } else {
            requested.min(fit)
        }
    }
}
impl GraphicsPreferences {
    pub(super) fn valid(self) -> bool {
        (1..=500).contains(&self.remembered_foreground_fps)
            && self.floor_fade_ms <= 1000
            && [self.ambient, self.separator, self.indoor, self.cloud]
                .into_iter()
                .all(|value| value <= 100)
    }
    pub(crate) fn ambient_rgb(
        self,
        server: [u8; 3],
        indoors: bool,
        weather: Option<oteryn_session::world_weather::WorldWeather>,
    ) -> [u8; 3] {
        let dimming = if indoors {
            u16::from(self.indoor)
        } else if let Some(oteryn_session::world_weather::WorldWeather::Active {
            kind: 2..=9,
            intensity,
            ..
        }) = weather
        {
            u16::from(self.cloud) * u16::from(intensity.min(3)) / 3
        } else {
            0
        };
        let minimum = u16::from(self.ambient) * 255 / 100;
        server.map(|channel| (u16::from(channel).max(minimum) * (100 - dimming) / 100) as u8)
    }
}
