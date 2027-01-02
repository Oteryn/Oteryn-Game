//! Developer-only HUD with an in-process mailbox. No login, account or game server.
#[cfg(test)]
use super::preview_mode::COMPACT;
use super::{preview_mode::Preview, *};
#[cfg(test)]
#[path = "hud_snapshot.rs"]
mod snapshot;
#[path = "hud_preview_windows.rs"]
pub(in crate::bevy_shell) mod windows;

fn parse_toolbar(raw: &str) -> Option<Vec<String>> {
    let ids: Vec<String> = serde_json::from_str(raw).ok()?;
    if ids.len() > crate::play::ReferencePreferences::MAX_TOOLBAR_BUTTONS
        || ids.iter().enumerate().any(|(i, id)| {
            ids[..i].contains(id)
                || !ui::toolbar::grid::entries().any(|(_, key, _)| key == id.as_str())
        })
    {
        return None;
    }
    Some(ids)
}

/// Poll alongside the UI inspector, never on the render thread.
fn watch_toolbar(app: &mut App, path: std::path::PathBuf) {
    use std::{
        io::Read,
        sync::{Arc, Mutex},
        time::Duration,
    };
    let inbox = Arc::new(Mutex::new(None::<Vec<String>>));
    let weak = Arc::downgrade(&inbox);
    let worker = std::thread::Builder::new()
        .name("offline-toolbar".into())
        .spawn(move || {
            let mut previous = String::new();
            while weak.strong_count() > 0 {
                let mut raw = String::new();
                if let Ok(file) = std::fs::File::open(&path)
                    && file.take(8193).read_to_string(&mut raw).is_ok()
                    && raw != previous
                {
                    if let Some(ids) = (raw.len() <= 8192).then(|| parse_toolbar(&raw)).flatten() {
                        let Some(queue) = weak.upgrade() else { break };
                        if let Ok(mut slot) = queue.lock() {
                            *slot = Some(ids);
                        }
                    } else {
                        eprintln!(
                            "Invalid offline toolbar in {}, keeping previous order",
                            path.display()
                        );
                    }
                    previous = raw;
                }
                std::thread::sleep(Duration::from_millis(250));
            }
        });
    if worker.is_ok() {
        app.add_systems(PreUpdate, move |mut owner: NonSendMut<HostOwner>| {
            if let Ok(mut slot) = inbox.try_lock()
                && let Some(ids) = slot.take()
            {
                owner.settings.preferences.toolbar_order = Some(ids);
            }
        });
    }
}

#[test]
fn preview_buttons_are_unique_native_actions() {
    let raw = include_str!("../../build_support/preview-toolbar.json");
    assert_eq!(
        parse_toolbar(raw),
        Some(COMPACT.map(str::to_owned).to_vec())
    );
    assert_eq!(parse_toolbar(r#"["vip","vip"]"#), None);
    assert_eq!(parse_toolbar(r#"["missing"]"#), None);
    assert_eq!(
        parse_toolbar(r#"["vip","battle"]"#),
        Some(vec!["vip".to_owned(), "battle".to_owned()])
    );
}

pub(super) fn run(args: Vec<OsString>) -> Result<(), Box<dyn std::error::Error>> {
    let (mut options, screen) = Options::parse_startup(args)?;
    if options.smoke || options.no_gui || screen != StartupScreen::Login {
        return Err("HUD preview needs a standalone window".into());
    }
    options.preferences = None;
    options.login_settings = None;
    let mut host = HostOwner::new(None)?;
    let (link, mut commands, outbox) = crate::play::play_channel();
    if let Ok(window) = std::env::var("OTERYN_PREVIEW_WINDOW") {
        windows::open(&window, &outbox);
    }
    host.preview_hud(link)?;
    let plugins = render_settings::plugins(false, host.settings.preferences.graphics.engine);
    let mut app = build_app(options, host, plugins);
    app.insert_resource(Preview);
    if let Some(sidebar) = std::env::var_os("OTERYN_LIVE_SIDEBAR") {
        watch_toolbar(
            &mut app,
            std::path::PathBuf::from(sidebar).with_file_name("preview-toolbar.json"),
        );
    }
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

    #[cfg(test)]
    snapshot::install(&mut app);
    match app.run() {
        AppExit::Success => Ok(()),
        AppExit::Error(code) => Err(format!("HUD preview exited with {code}").into()),
    }
}

#[test]
fn the_preview_opens_a_window_with_example_data() -> Result<(), Box<dyn std::error::Error>> {
    let (link, _commands, outbox) = crate::play::play_channel();
    windows::open("calendar", &outbox);
    assert_eq!(link.reward_calendar().ok_or("calendar")?.days.len(), 38);
    assert!(!link.wheel_panel().open);
    windows::open("wheel", &outbox);
    let panel = link.wheel_panel();
    assert!(panel.open);
    let spent: u16 = panel.points.iter().sum();
    assert!(u32::from(spent) <= panel.diagram.reply.ok_or("wheel")?.available);
    Ok(())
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
