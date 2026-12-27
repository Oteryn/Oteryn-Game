//! Developer-only HUD with an in-process mailbox. No login, account or game server.
use super::*;
#[derive(Resource)]
pub(super) struct Preview;

pub(super) fn run(args: Vec<OsString>) -> Result<(), Box<dyn std::error::Error>> {
    let (mut options, screen) = Options::parse_startup(args)?;
    if options.smoke || options.no_gui || screen != StartupScreen::Login {
        return Err("HUD preview needs a standalone window".into());
    }
    options.preferences = None;
    options.login_settings = None;
    let mut host = HostOwner::new(None)?;
    let (link, mut commands, _events) = crate::play::play_channel();
    host.preview_hud(link)?;
    let plugins = render_settings::plugins(false, host.settings.preferences.graphics.engine);
    let mut app = build_app(options, host, plugins);
    app.insert_resource(Preview);
    app.world_mut()
        .resource_mut::<game_ui::hud_panes::SidebarWidgets>()
        .preview_layout();
    // Keep the mailbox alive. UI actions are never forwarded or acknowledged as real operations.
    app.add_systems(Last, move || while commands.try_recv().is_ok() {});
    let world = app.world_mut();
    let mut window = world
        .query_filtered::<&mut Window, With<PrimaryWindow>>()
        .single_mut(world)?;
    window.title = "Oteryn | HUD offline".into();
    window.resolution =
        bevy::window::WindowResolution::new(1270, 1205).with_scale_factor_override(1.);
    window.resize_constraints.min_width = 800.;
    window.decorations = false;

    match app.run() {
        AppExit::Success => Ok(()),
        AppExit::Error(code) => Err(format!("HUD preview exited with {code}").into()),
    }
}

#[test]
fn offline_hud_has_no_character_or_login_session() -> Result<(), Box<dyn std::error::Error>> {
    let mut host = HostOwner::new(None)?;
    let (link, _commands, _events) = crate::play::play_channel();
    host.preview_hud(link)?;
    for _ in 0..4 {
        host.poll([1270, 1205]);
    }
    assert_eq!(host.phase, owner::Phase::Playing);
    assert!(!host.login.visible);
    assert!(
        host.play
            .as_ref()
            .unwrap()
            .view
            .preference_character()
            .is_none()
    );
    assert!(host.dock_layout_path().is_none());
    assert_eq!(
        host.settings.preferences.miscellaneous.interface_theme,
        crate::play::InterfaceTheme::Classic
    );
    host.close();
    assert_eq!(host.phase, owner::Phase::Closed);
    Ok(())
}
