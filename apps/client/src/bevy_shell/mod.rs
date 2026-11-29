//! The Bevy desktop host over the production client owners; `oteryn-client.exe` on Windows.
mod account_services;
mod audio;
mod audit;
mod controls;
mod creature_bars;
mod diagnostics;
mod exit;
mod frame_pacing;
mod game_ui;
mod gameplay_dialogs;
mod health_circle;
mod hints;
mod input;
mod live_assets;
mod login;
pub(crate) mod maintenance;
mod owner;
#[cfg(test)]
pub(crate) use owner::offline_training_logout_status;
mod render_settings;
mod scene;
mod screenshots;
mod selection;
mod speech_bubbles;
mod text_messages;
mod ui;
pub(crate) use ui::{BuiltInFont, install_font_fallback, ui_font};
mod updater;
mod window_drag;

use bevy::{asset::AssetPlugin, image::ImagePlugin, prelude::*, window::PrimaryWindow};
use owner::HostOwner;

#[cfg(test)]
pub(crate) struct I17cReplayShell(HostOwner, oteryn_input_platform::InputPlatformAdapter);

#[cfg(test)]
impl I17cReplayShell {
    pub(crate) fn new(link: crate::play::PlayLink) -> Result<Self, Box<dyn std::error::Error>> {
        let mut owner = HostOwner::new(None)?;
        let mut view =
            crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
        view.use_shared_frontend();
        link.use_shared_frontend();
        owner.play = Some(owner::ActivePlay { view, link });
        owner.phase = owner::Phase::Playing;
        let mut adapter = oteryn_input_platform::InputPlatformAdapter::new();
        adapter.process_window_event(&winit::event::WindowEvent::Focused(true))?;
        Ok(Self(owner, adapter))
    }

    pub(crate) fn press_key(
        &mut self,
        key: winit::keyboard::KeyCode,
    ) -> Result<(), oteryn_input_platform::InputPlatformError> {
        for state in [
            winit::event::ElementState::Pressed,
            winit::event::ElementState::Released,
        ] {
            let events = self.1.process_winit_key(
                winit::keyboard::PhysicalKey::Code(key),
                state,
                false,
                None,
                false,
            )?;
            for event in events {
                input::route_keyboard(&mut self.0, event, !self.1.focused(), None);
            }
        }
        Ok(())
    }

    pub(crate) fn link(&self) -> &crate::play::PlayLink {
        &self
            .0
            .play
            .as_ref()
            .expect("replay shell left gameplay")
            .link
    }
}

use render_settings::project_window;
use std::{ffi::OsString, path::PathBuf};

pub struct Options {
    pub ui_assets: PathBuf,
    pub preferences: Option<PathBuf>,
    /// Optional diagnostic state; F12 also writes a rendered PNG beside this path.
    pub ui_audit: Option<PathBuf>,
    pub login_settings: Option<PathBuf>,
    /// `--smoke`: open the window, run a few frames and exit, for packaging checks.
    pub smoke: bool,
}
/// Overrides the packaged `ui-assets` directory beside the executable.
const UI_ASSETS_ENV: &str = "OTERYN_UI_ASSETS";
impl Options {
    pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Self, String> {
        let mut args = args.into_iter();
        let mut ui_assets = None;
        let mut preferences = crate::play::PreferenceStore::path();
        let mut ui_audit = None;
        let mut login_settings = crate::native_login::settings_path().ok();
        let mut smoke = false;
        while let Some(argument) = args.next() {
            if argument == "--smoke" {
                smoke = true;
                continue;
            }
            let target = match argument.to_str() {
                Some("--ui-assets") => &mut ui_assets,
                Some("--preferences") => &mut preferences,
                Some("--ui-audit") => &mut ui_audit,
                Some("--login-settings") => &mut login_settings,
                // The launcher passes its own arguments through, and the executable handles
                // --check-packages before the host starts: like the earlier shell, ignore them.
                _ => continue,
            };
            let value = args
                .next()
                .filter(|v| !v.is_empty())
                .ok_or("Missing option path")?;
            *target = Some(PathBuf::from(value));
        }
        let ui_assets = ui_assets
            .or_else(|| std::env::var_os(UI_ASSETS_ENV).map(PathBuf::from))
            .or_else(|| {
                std::env::current_exe()
                    .ok()
                    .and_then(|exe| exe.parent().map(|directory| directory.join("ui-assets")))
            })
            .ok_or("Pass --ui-assets <directory>; no packaged UI root was found")?;
        // A packaging smoke run starts without the external skins when none are installed.
        let ui_assets = if smoke && !ui_assets.is_dir() {
            ui_assets
        } else {
            let ui_assets = ui_assets
                .canonicalize()
                .map_err(|_| "Cannot open --ui-assets directory")?;
            ui::validate_assets(&ui_assets)?;
            ui_assets
        };
        Ok(Self {
            ui_assets,
            preferences,
            ui_audit,
            login_settings,
            smoke,
        })
    }
}

/// Called only by the executable. Headless tests never install WinitPlugin or run this loop.
pub fn run(args: impl IntoIterator<Item = OsString>) -> Result<(), Box<dyn std::error::Error>> {
    let options = Options::parse(args)?;
    crate::desktop_startup::prepare(options.preferences.clone(), options.smoke);
    let mut owner = HostOwner::new(options.preferences.clone())?;
    owner.settings.use_background_preferences();
    owner.configure_login(options.login_settings.clone(), |name| {
        std::env::var(name).ok()
    });
    let plugins =
        render_settings::plugins(options.smoke, owner.settings.preferences.graphics.engine);
    let mut app = build_app(options, owner, plugins);
    // App::run transfers the app into its runner. HostOwner::drop owns shutdown there.
    match app.run() {
        AppExit::Success => Ok(()),
        AppExit::Error(code) => Err(format!("Bevy event loop exited with {code}").into()),
    }
}
fn build_app(options: Options, owner: HostOwner, plugins: bevy::app::PluginGroupBuilder) -> App {
    let mut app = App::new();
    install_font_fallback(&mut app, &options.ui_assets);
    if options.smoke {
        app.add_systems(Update, smoke_exit);
    }
    // A packaging smoke run leaves the player's layout file alone.
    let layout = game_ui::layout::LayoutStore::load(
        options
            .preferences
            .as_ref()
            .filter(|_| !options.smoke)
            .map(|path| path.with_file_name("client-window-layout.json")),
    );
    app.add_plugins(
        plugins
            .set(AssetPlugin {
                file_path: options.ui_assets.to_string_lossy().into_owned(),
                ..default()
            })
            .set(bevy::winit::WinitPlugin {
                run_on_any_thread: cfg!(test),
            })
            .set(ImagePlugin::default_nearest())
            .set(layout.primary_window_plugin())
            .set(diagnostics::log_plugin(&owner)),
    )
    .add_plugins((
        oteryn_client_ui_bevy::GlobalUiPlugin,
        bevy::input_focus::tab_navigation::TabNavigationPlugin,
    ))
    .insert_resource(ClearColor(Color::BLACK))
    .insert_non_send(owner)
    .insert_resource(layout)
    .insert_resource(audit::AuditOutput::new(options.ui_audit))
    .init_resource::<scene::SceneCache>()
    .init_resource::<speech_bubbles::SpeechBubbles>()
    .init_resource::<game_ui::viewport::WorldViewport>()
    .add_systems(
        Startup,
        (
            ui::setup,
            game_ui::setup,
            game_ui::viewport::setup,
            login::setup,
            selection::setup,
        )
            .chain(),
    )
    .add_systems(PreUpdate, selection::poll.before(poll_owner))
    .add_systems(PreUpdate, poll_owner)
    .add_systems(
        Update,
        (
            login::keyboard,
            login::project,
            selection::keyboard,
            selection::project,
            ui::keyboard,
            ui::project,
            ui::project_toolbar,
            ui::project_manager,
            project_window,
            game_ui::project,
            scene::project,
            speech_bubbles::project,
            scene::typing::project,
        )
            .chain(),
    )
    .add_systems(
        PostUpdate,
        (game_ui::viewport::project, selection::reveal_selection)
            .after(bevy::ui::UiSystems::PostLayout),
    )
    .add_systems(PostUpdate, audit::write.after(bevy::ui::UiSystems::Layout))
    .init_non_send::<screenshots::Writes>()
    .add_systems(
        PostUpdate,
        audit::capture_on_key.after(game_ui::viewport::project),
    );
    app.init_non_send::<input::NativeInput>().add_systems(
        Update,
        input::route
            .before(login::keyboard)
            .before(selection::keyboard)
            .before(ui::keyboard)
            .before(ui::project),
    );
    account_services::install(&mut app);
    audio::install(&mut app);
    creature_bars::install(&mut app);
    app.add_plugins(diagnostics::DiagnosticsPlugin);
    exit::install(&mut app);
    frame_pacing::install(&mut app);
    game_ui::install(&mut app);
    gameplay_dialogs::install(&mut app);
    health_circle::install(&mut app);
    hints::install(&mut app);
    login::install(&mut app);
    text_messages::install(&mut app);
    updater::install(&mut app, Some(options.ui_assets.clone()));
    window_drag::install(&mut app);
    app
}

/// Ends a `--smoke` run once the window has drawn a few frames.
fn smoke_exit(mut frames: Local<u8>, mut exit: MessageWriter<AppExit>) {
    *frames = frames.saturating_add(1);
    if *frames == 3 {
        exit.write(AppExit::Success);
    }
}

fn poll_owner(
    mut owner: NonSendMut<HostOwner>,
    window: Query<&Window, With<PrimaryWindow>>,
    viewport: Res<game_ui::viewport::WorldViewport>,
    mut exit: MessageWriter<AppExit>,
) {
    if owner.phase != owner::Phase::Closed
        && let Ok(window) = window.single()
    {
        let size = if viewport.size.x > 0 && viewport.size.y > 0 {
            viewport.size.to_array()
        } else {
            [window.physical_width(), window.physical_height()]
        };
        owner.poll(size);
        if owner.phase == owner::Phase::Closed {
            exit.write(AppExit::Success);
        }
    }
}
#[cfg(test)]
mod layout_tests;

#[cfg(test)]
#[test]
fn installer_assets_pass_normal_startup_validation() -> Result<(), String> {
    let assets = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("installer/ui-assets");
    Options::parse([OsString::from("--ui-assets"), assets.into_os_string()])?;
    Ok(())
}
