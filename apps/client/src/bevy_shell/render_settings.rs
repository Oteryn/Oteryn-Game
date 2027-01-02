//! The wgpu settings the host starts Bevy's renderer with.
use super::owner::HostOwner;
use bevy::{
    DefaultPlugins,
    app::{PluginGroup, PluginGroupBuilder, ScheduleRunnerPlugin},
    render::{
        RenderPlugin,
        settings::{Backends, WgpuSettings},
    },
};
use bevy::{camera::RenderTarget, prelude::*, window::PrimaryWindow};
use std::{ffi::OsString, time::Duration};

pub(super) fn plugins(smoke: bool, engine: oteryn_renderer::GraphicsEngine) -> PluginGroupBuilder {
    // AMD Vulkan can enumerate an adapter with no attached display, then
    // return zero present modes when Bevy creates its first swapchain.
    #[cfg(windows)]
    let engine = if !smoke
        && matches!(engine, oteryn_renderer::GraphicsEngine::Vulkan)
        && std::env::var_os("WGPU_BACKEND").is_none()
        && !attached_monitor()
    {
        eprintln!("No active monitor reported by Windows. Trying DX12 for this launch only.");
        oteryn_renderer::GraphicsEngine::Direct3D12
    } else {
        engine
    };
    let settings = startup_settings(
        smoke,
        engine,
        |name| std::env::var_os(name),
        |backend| {
            // Bevy initializes its native adapter before winit creates the primary window.
            let instance = bevy::render::renderer::RenderInstance::new(Default::default());
            !bevy_tasks::block_on(instance.enumerate_adapters(backend)).is_empty()
        },
    );
    DefaultPlugins.set(RenderPlugin {
        render_creation: settings.into(),
        ..Default::default()
    })
}

#[cfg(windows)]
#[allow(unsafe_code)]
fn attached_monitor() -> bool {
    use windows_sys::Win32::Graphics::Gdi::{
        DISPLAY_DEVICE_ACTIVE, DISPLAY_DEVICEW, EnumDisplayDevicesW,
    };
    let device = || DISPLAY_DEVICEW {
        cb: size_of::<DISPLAY_DEVICEW>() as u32,
        ..Default::default()
    };
    for i in 0..32 {
        let mut adapter = device();
        // SAFETY: null requests adapters. Both output buffers carry their actual size.
        if unsafe { EnumDisplayDevicesW(std::ptr::null(), i, &mut adapter, 0) } == 0 {
            break;
        }
        if adapter.StateFlags & DISPLAY_DEVICE_ACTIVE == 0 {
            continue;
        }
        for j in 0..32 {
            let mut monitor = device();
            // SAFETY: DeviceName is the NUL-terminated adapter name supplied by Windows.
            if unsafe { EnumDisplayDevicesW(adapter.DeviceName.as_ptr(), j, &mut monitor, 0) } == 0
            {
                break;
            }
            if monitor.StateFlags & DISPLAY_DEVICE_ACTIVE != 0 {
                return true;
            }
        }
    }
    false
}

/// Time between updates without a window, where no display paces the client.
const NO_GUI_FRAME: Duration = Duration::from_millis(50);

/// `--no-gui`: every host system still runs against the primary window entity, but nothing opens
/// a native window or a graphics device.
pub(super) fn no_gui_plugins() -> PluginGroupBuilder {
    DefaultPlugins
        .build()
        .disable::<bevy::winit::WinitPlugin>()
        .set(RenderPlugin {
            render_creation: WgpuSettings {
                backends: None,
                ..Default::default()
            }
            .into(),
            ..Default::default()
        })
}

/// Supplies what the host otherwise gets from winit: the main loop and its raw window messages.
pub(super) fn install_no_gui(app: &mut App) {
    app.add_message::<bevy::winit::RawWinitWindowEvent>()
        .add_plugins(ScheduleRunnerPlugin::run_loop(NO_GUI_FRAME));
}

fn startup_settings(
    smoke: bool,
    engine: oteryn_renderer::GraphicsEngine,
    env: impl Fn(&str) -> Option<OsString>,
    available: impl FnOnce(Backends) -> bool,
) -> WgpuSettings {
    let mut settings = select(smoke, &env);
    if smoke
        || [
            "WGPU_BACKEND",
            "WGPU_FORCE_FALLBACK_ADAPTER",
            "WGPU_ADAPTER_NAME",
        ]
        .into_iter()
        .any(|key| env(key).is_some())
    {
        return settings;
    }
    let preferred = match engine {
        oteryn_renderer::GraphicsEngine::Vulkan => Backends::VULKAN,
        oteryn_renderer::GraphicsEngine::Direct3D12 if cfg!(windows) => Backends::DX12,
        oteryn_renderer::GraphicsEngine::Direct3D12 => return settings,
    };
    if settings.backends.is_some_and(|all| all.contains(preferred)) && available(preferred) {
        settings.backends = Some(preferred);
    }
    settings
}

/// A `--smoke` packaging run must start on a runner without a GPU, so it asks wgpu for the
/// software fallback adapter (WARP through DX12 on Windows), unless the environment already
/// chose one through `WGPU_FORCE_FALLBACK_ADAPTER` or `WGPU_BACKEND`. Normal runs keep Bevy's
/// defaults.
fn select(smoke: bool, env: impl Fn(&str) -> Option<OsString>) -> WgpuSettings {
    let mut settings = WgpuSettings::default();
    if smoke {
        if env("WGPU_FORCE_FALLBACK_ADAPTER").is_none() {
            settings.force_fallback_adapter = true;
        }
        if cfg!(windows) && env("WGPU_BACKEND").is_none() {
            settings.backends = Some(Backends::DX12);
        }
    }
    settings
}

pub(super) fn apply_window(
    preferences: &crate::play::ReferencePreferences,
    window: &mut bevy::window::Window,
) {
    use bevy::window::{PresentMode, WindowMode};
    let mode = if preferences.graphics.fullscreen {
        WindowMode::BorderlessFullscreen(
            preferences
                .graphics
                .monitor
                .checked_sub(1)
                .map_or(bevy::window::MonitorSelection::Current, |index| {
                    bevy::window::MonitorSelection::Index(usize::from(index))
                }),
        )
    } else {
        WindowMode::Windowed
    };
    let present = if preferences.graphics.vsync {
        PresentMode::AutoVsync
    } else {
        PresentMode::AutoNoVsync
    };
    if window.mode != mode {
        window.mode = mode;
    }
    if window.present_mode != present {
        window.present_mode = present;
    }
}

/// How many screen pixels one pixel of the interface covers. The original draws its pictures and
/// letters pixel for pixel, whatever scale the desktop has: a part of a pixel blurs every icon.
/// Only a screen with room for the whole layout twice doubles it.
pub(super) fn whole_scale(physical: UVec2) -> f32 {
    let fit = (physical.x as f32 / 1270.).min(physical.y as f32 / 900.);
    fit.floor().max(1.)
}

// Only a window too small for the layout shrinks it. The saved zoom is relative to this.
pub(super) fn responsive_scale(size: Vec2, zoom: f32) -> f32 {
    let fit = (size.x / 1270.).min(size.y / 900.).min(1.);
    // Keep native-sized icons near the reference resolution, but blend
    // back to proportional sizing instead of jumping 5% on a one-pixel resize.
    let blend = ((0.10 - (fit - 1.).abs()) / 0.05).clamp(0., 1.);
    let fit = fit + (1. - fit) * blend;
    (fit.max(0.75) * zoom * 100.).round() / 100.
}

#[test]
fn responsive_scale_tracks_both_axes_and_zoom() {
    for (width, height, zoom, expected) in [
        (1270., 1205., 1.22, 1.22),
        (1280., 720., 1., 0.8),
        (1920., 1080., 1., 1.),
        (2560., 1440., 1., 1.),
        (1920., 1080., 1.25, 1.25),
        (0., 0., 1., 0.75),
    ] {
        assert_eq!(responsive_scale(Vec2::new(width, height), zoom), expected);
    }
}

#[test]
fn a_scaled_desktop_does_not_blur_the_interface() {
    use bevy::window::WindowResolution;
    for (width, height, pixels) in [
        (1024, 720, 1.),
        (1596, 1423, 1.),
        (1920, 1080, 1.),
        (2560, 1440, 1.),
        (3840, 2160, 2.),
    ] {
        for desktop in [1., 1.25, 1.5, 2.] {
            let mut resolution = WindowResolution::new(width, height);
            resolution.set_scale_factor(desktop);
            resolution.set_scale_factor_override(Some(whole_scale(resolution.physical_size())));
            assert_eq!(
                resolution.scale_factor(),
                pixels,
                "{width}x{height} {desktop}"
            );
            assert_eq!(resolution.physical_size(), UVec2::new(width, height));
        }
    }
}

#[test]
fn resizing_through_native_scale_keeps_hud_steps_small() {
    let mut previous = 0.8;
    for height in 720..=1080 {
        let scale = responsive_scale(Vec2::new(1920., height as f32), 1.);
        assert!(scale >= previous && scale - previous < 0.011);
        previous = scale;
    }
}

pub(super) fn project_window(
    owner: NonSend<HostOwner>,
    mut window: Query<&mut Window, With<PrimaryWindow>>,
    mut scale: ResMut<UiScale>,
    mut sampling: Query<(&mut Msaa, &RenderTarget), With<Camera2d>>,
    mut previous_display: Local<Option<(bool, u16)>>,
    mut previous_vsync: Local<Option<bool>>,
) {
    let samples = Msaa::from_samples(owner.settings.preferences.graphics.antialiasing.samples());
    for (mut msaa, target) in &mut sampling {
        // The map and the minimap are pictures of cells that lie side by side in one atlas. A
        // smoothed edge reads the colour of the cell beside it: lines between the tiles.
        msaa.set_if_neq(match target {
            RenderTarget::Window(_) => samples,
            _ => Msaa::Off,
        });
    }
    if let Ok(mut window) = window.single_mut() {
        let whole = whole_scale(window.physical_size());
        if window.physical_width() > 0 && window.resolution.scale_factor_override() != Some(whole) {
            window.resolution.set_scale_factor_override(Some(whole));
        }
        let graphics = owner.settings.preferences.graphics;
        let display = (graphics.fullscreen, graphics.monitor);
        let display_changed = *previous_display != Some(display);
        if display_changed {
            if !graphics.fullscreen
                && (previous_display.is_some()
                    || !matches!(window.position, bevy::window::WindowPosition::At(_)))
                && let Some(index) = graphics.monitor.checked_sub(1)
            {
                window.position = bevy::window::WindowPosition::Centered(
                    bevy::window::MonitorSelection::Index(usize::from(index)),
                );
            }
            *previous_display = Some(display);
        }
        if display_changed || *previous_vsync != Some(graphics.vsync) {
            apply_window(&owner.settings.preferences, &mut window);
            *previous_vsync = Some(graphics.vsync);
        }
        // With two clients open the taskbar tells the characters apart.
        let title = owner
            .play
            .as_ref()
            .map_or_else(|| "Oteryn".into(), |play| play.link.window_title());
        if window.title != title {
            window.title = title;
        }
    }
    let zoom = owner.settings.preferences.interface_scale as f32 / 100.;
    let next = window
        .single()
        .ok()
        .filter(|w| w.width() > 0. && w.height() > 0.)
        .map_or(scale.0, |w| {
            responsive_scale(Vec2::new(w.width(), w.height()), zoom)
        });
    if scale.0 != next {
        scale.0 = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_preferred_adapter_preserves_all_platform_fallbacks() {
        let settings = startup_settings(
            false,
            oteryn_renderer::GraphicsEngine::Vulkan,
            |_| None,
            |_| false,
        );
        assert_eq!(settings.backends, WgpuSettings::default().backends);
    }

    #[test]
    fn smoke_run_forces_the_software_fallback_adapter() {
        let settings = select(true, |_| None);
        assert!(settings.force_fallback_adapter);
        let expected = if cfg!(windows) {
            Some(Backends::DX12)
        } else {
            WgpuSettings::default().backends
        };
        assert_eq!(settings.backends, expected);
    }

    #[test]
    fn normal_run_keeps_the_default_render_settings() {
        let settings = select(false, |_| None);
        let default = WgpuSettings::default();
        assert_eq!(
            settings.force_fallback_adapter,
            default.force_fallback_adapter
        );
        assert_eq!(settings.backends, default.backends);
    }

    #[test]
    fn smoke_run_leaves_an_adapter_chosen_in_the_environment_to_wgpu() {
        let settings = select(true, |_| Some(OsString::from("0")));
        let default = WgpuSettings::default();
        assert_eq!(
            settings.force_fallback_adapter,
            default.force_fallback_adapter
        );
        assert_eq!(settings.backends, default.backends);
    }
}
