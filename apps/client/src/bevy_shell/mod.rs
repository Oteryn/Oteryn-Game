//! The Bevy desktop host over the production client owners; `oteryn-client.exe` on Windows.
mod account_services;
mod audio;
mod audit;
mod automation;
#[cfg(test)]
mod click_harness;
mod controls;
mod creature_bars;
pub(crate) mod diagnostics;
mod entry_footer;
mod exit;
mod frame_pacing;
mod frame_profile;
mod game_ui;
#[cfg(feature = "system-profile")]
mod system_profile;
#[cfg(test)]
pub(crate) use game_ui::{lifecycle_app, lifecycle_open_journal, paging_sweep_app};
mod gameplay_dialogs;
mod health_circle;
mod hints;
#[cfg(feature = "live-ui")]
mod hud_preview;
mod input;
mod live_assets;
mod login;
pub(crate) mod maintenance;
mod owner;
mod preview_selection;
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
    /// `--no-gui`: diagnostic run of the same client without a window or renderer. A scenario
    /// plays it.
    pub no_gui: bool,
}
/// Overrides the packaged `ui-assets` directory beside the executable.
const UI_ASSETS_ENV: &str = "OTERYN_UI_ASSETS";
#[derive(Clone, Copy, PartialEq, Eq)]
enum StartupScreen {
    Login,
    StartLogin,
    Options,
    SelectionPreview,
}
/// The launcher already presented the account entry page.
#[derive(Resource)]
pub(super) struct LauncherLogin;

impl Options {
    pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Self, String> {
        Self::parse_startup(args).map(|(options, _)| options)
    }
    fn parse_startup(
        args: impl IntoIterator<Item = OsString>,
    ) -> Result<(Self, StartupScreen), String> {
        let mut screen = StartupScreen::Login;
        let mut start_login = false;
        let mut args = args.into_iter();
        let mut ui_assets = None;
        let mut preferences = crate::play::PreferenceStore::path();
        let mut ui_audit = None;
        let mut login_settings = crate::native_login::settings_path().ok();
        let mut smoke = false;
        let mut no_gui = false;
        while let Some(argument) = args.next() {
            if argument == "--start-login" {
                start_login = true;
                continue;
            }
            if argument == "--open-options" {
                screen = StartupScreen::Options;
                continue;
            }
            if argument == "--preview-selection" {
                screen = StartupScreen::SelectionPreview;
                continue;
            }
            if argument == "--smoke" {
                smoke = true;
                continue;
            }
            if argument == "--no-gui" {
                no_gui = true;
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
        if start_login {
            if screen != StartupScreen::Login {
                return Err("--start-login cannot be combined with another startup screen".into());
            }
            screen = StartupScreen::StartLogin;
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
        Ok((
            Self {
                ui_assets,
                preferences,
                ui_audit,
                login_settings,
                smoke,
                no_gui,
            },
            screen,
        ))
    }
}

/// Called only by the executable. Headless tests never install WinitPlugin or run this loop.
pub fn run(args: impl IntoIterator<Item = OsString>) -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(feature = "live-ui")]
    let args = {
        let args: Vec<_> = args.into_iter().collect();
        if args.iter().any(|a| a == "--hud-preview") {
            return hud_preview::run(args);
        }
        args
    };
    let automation = if crate::automation::ENABLED {
        automation::Run::from_env()?
    } else {
        None
    };
    let result = run_host(args, automation.as_ref());
    match automation {
        Some(run) => run.verify_exit(result),
        None => result,
    }
}

fn run_host(
    args: impl IntoIterator<Item = OsString>,
    automation: Option<&automation::Run>,
) -> Result<(), Box<dyn std::error::Error>> {
    let (options, screen) = Options::parse_startup(args)?;
    if automation.is_some() && options.smoke {
        return Err("a scenario cannot run with --smoke".into());
    }
    if options.no_gui && (automation.is_none() || options.smoke) {
        return Err(
            "--no-gui needs the diagnostic mode and a scenario in OTERYN_CLIENT_SCENARIO".into(),
        );
    }
    crate::desktop_startup::prepare(options.preferences.clone(), options.smoke || options.no_gui);
    let owner = startup_owner(&options, screen)?;
    let no_gui = options.no_gui;
    let plugins = if no_gui {
        render_settings::no_gui_plugins()
    } else {
        render_settings::plugins(options.smoke, owner.settings.preferences.graphics.engine)
    };
    let mut app = build_app(options, owner, plugins);
    if no_gui {
        render_settings::install_no_gui(&mut app);
    }
    if let Some(automation) = automation {
        automation.install(&mut app);
    }
    login::install_chrome(&mut app);
    entry_footer::install(&mut app);
    if screen == StartupScreen::StartLogin {
        app.insert_resource(LauncherLogin)
            .add_systems(PreStartup, start_launcher_login);
    }
    // App::run transfers the app into its runner. HostOwner::drop owns shutdown there.
    match app.run() {
        AppExit::Success => Ok(()),
        AppExit::Error(code) => Err(format!("Bevy event loop exited with {code}").into()),
    }
}
fn startup_owner(
    options: &Options,
    screen: StartupScreen,
) -> Result<HostOwner, Box<dyn std::error::Error>> {
    let mut owner = HostOwner::new(options.preferences.clone())?;
    owner.settings.use_background_preferences();
    owner.configure_login(options.login_settings.clone(), |name| {
        std::env::var(name).ok()
    });
    owner.login.use_test_server_when_unconfigured();
    owner.login.use_test_server_when_unconfigured();
    match screen {
        StartupScreen::Login | StartupScreen::StartLogin => owner.request_login(),
        StartupScreen::Options => {
            owner.open_graphics();
        }
        StartupScreen::SelectionPreview => preview_selection::open(&mut owner),
    }
    Ok(owner)
}

/// Submit once, using the same persisted settings and admission path as the login button.
fn start_launcher_login(mut owner: NonSendMut<HostOwner>) {
    if owner.login.form.settings.validate().is_ok() {
        owner.submit_login();
    } else {
        owner.login.launcher_needs_configuration = true;
    }
}

#[cfg(test)]
mod launcher_login_tests;

#[cfg(test)]
#[test]
fn launcher_options_flag_opens_the_existing_settings_before_login()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let mut args = vec![
        OsString::from("--smoke"),
        "--ui-assets".into(),
        dir.path().join("assets").into(),
        "--preferences".into(),
        dir.path().join("preferences.json").into(),
        "--login-settings".into(),
        dir.path().join("login.json").into(),
    ];
    for requested in [false, true] {
        if requested {
            args.push("--open-options".into());
        }
        let (options, open) = Options::parse_startup(args.clone())?;
        let mut owner = startup_owner(&options, open)?;
        assert_eq!(owner.preferences_draft().is_some(), requested);
        assert_eq!(owner.settings.open, requested);
        assert_eq!(owner.login.visible, !requested);
        assert!(owner.play.is_none());
        owner.cancel();
        owner.request_login();
        assert!(owner.login.visible);
    }
    Ok(())
}
fn build_app(options: Options, owner: HostOwner, plugins: bevy::app::PluginGroupBuilder) -> App {
    let mut app = App::new();
    install_font_fallback(&mut app, &options.ui_assets);
    app.insert_resource(ui::OptionalArt::scan(&options.ui_assets));
    if options.smoke {
        app.add_systems(Update, smoke_exit);
    }
    // A smoke run or a run without a window leaves the player's layout file alone.
    let layout = game_ui::layout::LayoutStore::load(
        options
            .preferences
            .as_ref()
            .filter(|_| !options.smoke && !options.no_gui)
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
    #[cfg(feature = "live-ui")]
    if !options.no_gui && !options.smoke {
        ui::toolbar::editor::install(&mut app);
    }
    app.add_plugins(diagnostics::DiagnosticsPlugin);
    if !options.no_gui && !options.smoke {
        diagnostics::gpu::install(&mut app);
    }
    exit::install(&mut app);
    frame_pacing::install(&mut app);
    frame_profile::install(&mut app);
    game_ui::install(&mut app);
    gameplay_dialogs::install(&mut app);
    health_circle::install(&mut app);
    hints::install(&mut app);
    login::install(&mut app);
    scene::smooth::install(&mut app);
    preview_selection::install(&mut app);
    text_messages::install(&mut app);
    updater::install(&mut app, Some(options.ui_assets.clone()));
    window_drag::install(&mut app);
    // These schedules contain hundreds of short systems, many serialized on
    // HostOwner. Avoid per-system worker handoffs while retaining the render
    // thread and parallel jobs inside each system.
    #[cfg(feature = "parallel-ecs")]
    if !options.no_gui && std::env::var_os("OTERYN_PARALLEL_SCHEDULES").is_none() {
        use bevy::ecs::schedule::SingleThreadedExecutor;
        use bevy::render::{Render, RenderApp};
        app.edit_schedule(Update, |s| {
            s.set_executor(SingleThreadedExecutor::new());
        });
        app.edit_schedule(PostUpdate, |s| {
            s.set_executor(SingleThreadedExecutor::new());
        });
        if let Some(render) = app.get_sub_app_mut(RenderApp) {
            render.edit_schedule(Render, |s| {
                s.set_executor(SingleThreadedExecutor::new());
            });
        }
    }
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
