use super::*;
use crate::play::PerformanceSettings;

/// Edits the frame settings the renderer reads and keeps every stored copy equal, as the
/// FPS/lag utility hotkey does.
fn pacing(p: &mut Preferences, edit: impl FnOnce(&mut PerformanceSettings)) {
    let mut performance = p.render_performance();
    edit(&mut performance);
    p.foreground_fps = performance.foreground_fps;
    p.background_fps = performance.background_fps;
    p.frames = performance.into();
    p.performance = performance;
}
pub(super) const MAIN: [Row; 16] = [
    check!(
        "graphics.fullscreen",
        "Show in Fullscreen",
        graphics.fullscreen
    ),
    check!(
        "graphics.vsync",
        "Vertical Synchronisation (V-Sync)",
        graphics.vsync
    ),
    check!(
        "graphics.integer_scaling",
        "Scale Using Only Integral Multiples",
        graphics.integer_scaling
    ),
    Row {
        id: "graphics.world_zoom",
        label: "Game Window Scale (%)",
        editor: Editor::Number {
            read: |p| p.ui_scale,
            // A chosen scale only shows on a map that is not fitted to the window.
            write: |p, v| {
                p.ui_scale = v;
                p.graphics.fit_viewport = false;
            },
            min: 80,
            max: 180,
        },
    },
    number!(
        "graphics.ambient",
        "Minimum Ambient Brightness (%)",
        0,
        100,
        u8,
        graphics.ambient
    ),
    number!(
        "graphics.indoor",
        "Indoor Dimming (%)",
        0,
        100,
        u8,
        graphics.indoor
    ),
    number!(
        "graphics.separator",
        "Lower-Floor Dimming (%)",
        0,
        100,
        u8,
        graphics.separator
    ),
    check!(
        "graphics.even_scaling",
        "Scale Only by Even Multiples",
        graphics.even_scaling
    ),
    number!(
        "graphics.monitor",
        "Monitor (0 = current)",
        0,
        32,
        u16,
        graphics.monitor
    ),
    Row {
        id: "graphics.engine",
        label: "Rendering Engine (Restart Required)",
        editor: Editor::Choice {
            values: &[
                if cfg!(windows) {
                    "Direct3D 12"
                } else {
                    "System Default"
                },
                "Vulkan",
            ],
            read: |p| usize::from(p.graphics.engine == oteryn_renderer::GraphicsEngine::Vulkan),
            write: |p, i| p.graphics.engine = oteryn_renderer::GraphicsEngine::ALL[i],
        },
    },
    Row {
        id: "graphics.antialiasing",
        label: "Anti-aliasing",
        editor: Editor::Choice {
            values: &["Off", "MSAA 4x"],
            read: |p| usize::from(p.graphics.antialiasing == oteryn_renderer::Antialiasing::Msaa4),
            write: |p, i| p.graphics.antialiasing = oteryn_renderer::Antialiasing::ALL[i],
        },
    },
    Row {
        id: "graphics.limit_enabled",
        label: "Limit Foreground Frame Rate",
        editor: Editor::Check {
            read: |p| p.render_performance().foreground_fps != 0,
            write: |p, enabled| {
                let current = p.render_performance().foreground_fps;
                if current > 0 {
                    p.graphics.remembered_foreground_fps = current;
                }
                let next = if enabled {
                    p.graphics.remembered_foreground_fps
                } else {
                    0
                };
                pacing(p, |f| f.foreground_fps = next);
            },
        },
    },
    Row {
        id: "graphics.frame_limit",
        label: "Frame Rate Limit (0 = unlimited)",
        editor: Editor::Number {
            min: 0,
            max: 500,
            read: |p| p.render_performance().foreground_fps,
            write: |p, v| {
                let previous = p.render_performance().foreground_fps;
                if v > 0 {
                    p.graphics.remembered_foreground_fps = v;
                } else if previous > 0 {
                    p.graphics.remembered_foreground_fps = previous;
                }
                pacing(p, |f| f.foreground_fps = v);
            },
        },
    },
    Row {
        id: "graphics.background_limit",
        label: "Frame Rate Limit in Background",
        editor: Editor::Number {
            min: 1,
            max: 500,
            read: |p| p.render_performance().background_fps,
            write: |p, v| pacing(p, |f| f.background_fps = v),
        },
    },
    Row {
        id: "graphics.show_fps",
        label: "Show Frame Rate",
        editor: Editor::Check {
            read: |p| p.render_performance().show_fps,
            write: |p, v| pacing(p, |f| f.show_fps = v),
        },
    },
    Row {
        id: "graphics.show_latency",
        label: "Show Command Latency",
        editor: Editor::Check {
            read: |p| p.render_performance().show_latency,
            write: |p, v| pacing(p, |f| f.show_latency = v),
        },
    },
];
pub(super) const EFFECTS: [Row; 8] = [
    check!("effects.enabled", "Show Effects", show_effects),
    check!("effects.lights", "Show Lights", show_lights),
    check!("effects.harmony", "Show Harmony Effects", show_harmony),
    check!("effects.serene", "Show Serene Effects", show_serene),
    number!(
        "effects.own_opacity",
        "Own Effects Opacity (%)",
        0,
        100,
        u8,
        effect_opacity[0]
    ),
    number!(
        "effects.other_opacity",
        "Other Players' Effects Opacity (%)",
        0,
        100,
        u8,
        effect_opacity[1]
    ),
    number!(
        "effects.creature_opacity",
        "Creature Effects Opacity (%)",
        0,
        100,
        u8,
        effect_opacity[2]
    ),
    number!(
        "effects.clouds",
        "Cloud Dimming (%)",
        0,
        100,
        u8,
        graphics.cloud
    ),
];

impl Row {
    /// Graphics-page help also follows the shared controls into Basic Options.
    pub fn help(self) -> Option<&'static str> {
        Some(match self.id {
            "graphics.fullscreen" => {
                "Use a borderless fullscreen window on the current monitor. Turn this off to return to a window. Choose Apply or OK to change the window mode."
            }
            "graphics.vsync" => {
                "Synchronise presentation with the display to reduce tearing. The frame rate depends on your display and graphics backend. Turning this off allows unsynchronised presentation. Choose Apply or OK to change it."
            }
            "graphics.integer_scaling" => {
                "Round the game world's tile size to whole sprite-size multiples, keeping pixel edges consistent. The result is limited by the available game window. This does not change interface text size. Choose Apply or OK to change it."
            }
            "graphics.world_zoom" => {
                "Change the size of tiles and creatures in the game window. The scale is capped to fit the visible map; integral scaling can round it further. Choosing a scale turns off Fit Map to Game Window. This does not change interface text size. Choose Apply or OK to change it."
            }
            "graphics.ambient" => {
                "Raise the minimum ambient brightness used for world lighting. Higher values brighten dark surroundings before indoor dimming is applied. Show Lights on the Effects page must be enabled. Choose Apply or OK to change it."
            }
            "graphics.indoor" => {
                "Reduce ambient brightness underground or beneath a roof. Zero adds no indoor dimming; higher values darken the surroundings. Show Lights on the Effects page must be enabled. Choose Apply or OK to change it."
            }
            "graphics.separator" => {
                "Darken visible floors below your character to make floor boundaries easier to distinguish. Zero adds no lower-floor dimming. Show Lights on the Effects page must be enabled. Choose Apply or OK to change it."
            }
            "graphics.frame_limit" => {
                "Limit how often the client draws while its window is focused. Zero draws as often as the display allows. Choose Apply or OK to change it."
            }
            "graphics.background_limit" => {
                "Limit how often the client draws while its window is not focused, saving power in the background. Choose Apply or OK to change it."
            }
            "graphics.show_fps" | "graphics.show_latency" => {
                "Show the measured frame rate and the round trip of the last server command in the top-left corner. The FPS/lag indicator hotkey toggles both. Choose Apply or OK to change it."
            }
            _ => return None,
        })
    }
}
