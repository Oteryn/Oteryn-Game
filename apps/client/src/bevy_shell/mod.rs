//! The Bevy desktop host over the production client owners; `oteryn-client.exe` on Windows.
mod account_services;
mod app_build;
mod audio;
mod audit;
mod automation;
#[cfg(test)]
mod click_harness;
mod controls;
mod creature_bars;
#[cfg(feature = "dev-tools")]
mod dev_tools;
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
mod local_art;
pub(crate) use local_art::npc_talk_mark;
mod login;
pub(crate) mod maintenance;
mod owner;
mod pending_text;
mod preview_selection;
mod primary_button;
#[cfg(test)]
pub(crate) use owner::offline_training_logout_status;
mod render_settings;
mod scene;
mod screenshots;
mod selection;
mod speech_bubbles;
mod text_messages;
mod ui;
#[cfg(feature = "system-profile")]
mod ui_churn;
pub(crate) use ui::{BuiltInFont, install_font_fallback, ui_font};
mod updater;
mod window_drag;
mod window_surface;

#[cfg(test)]
use app_build::smoke_exit;
use app_build::{build_app, poll_owner};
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

/// Cargo places a local build in target/{debug,release}. Prefer a packaged
/// directory, even if incomplete: validation must report damaged installations.
fn default_ui_root(directory: &std::path::Path) -> PathBuf {
    let packaged = directory.join("ui-assets");
    if !packaged.exists()
        && matches!(
            directory.file_name().and_then(|s| s.to_str()),
            Some("debug" | "release")
        )
        && let Some(target) = directory.parent()
        && target.ends_with("target")
        && let Some(workspace) = target.parent()
        && workspace.join("apps/client/Cargo.toml").is_file()
    {
        return workspace.join("apps/client/installer/ui-assets");
    }
    packaged
}

#[test]
fn cargo_build_uses_installer_assets_but_never_masks_a_broken_package() {
    let root = tempfile::tempdir().unwrap();
    let client = root.path().join("apps/client");
    std::fs::create_dir_all(&client).unwrap();
    std::fs::write(client.join("Cargo.toml"), "").unwrap();
    let exe_dir = root.path().join("target/release");
    assert_eq!(
        default_ui_root(&exe_dir),
        client.join("installer/ui-assets")
    );
    let packaged = exe_dir.join("ui-assets");
    std::fs::create_dir_all(&packaged).unwrap();
    assert_eq!(default_ui_root(&exe_dir), packaged);
}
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
                    .and_then(|exe| exe.parent().map(default_ui_root))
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
mod clean_start_tests;

#[cfg(test)]
mod launcher_login_tests;

#[cfg(test)]
mod layout_tests;

#[cfg(test)]
#[test]
fn installer_assets_pass_normal_startup_validation() -> Result<(), String> {
    let assets = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("installer/ui-assets");
    Options::parse([OsString::from("--ui-assets"), assets.into_os_string()])?;
    Ok(())
}
