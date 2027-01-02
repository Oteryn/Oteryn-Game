use super::*;
use crate::bevy_shell::ui::sheet;
use bevy::input_focus::tab_navigation::TabGroup;
use oteryn_client_ui_bevy as source;
pub(super) fn setup(
    mut commands: Commands,
    skins: Res<Skins>,
    login: Query<Entity, With<super::super::game_ui::LoginDialog>>,
    #[cfg(target_os = "linux")] state: NonSend<State>,
) {
    #[cfg(target_os = "linux")]
    let package_updates = state.package_updates;
    #[cfg(not(target_os = "linux"))]
    let package_updates = false;
    let entry = button(&mut commands, &skins, Action::Open, tr!("Updates"), 90.);
    // The login page covers the window and takes every click, so the button belongs to it.
    let login = login.single().ok();
    if let Some(login) = login {
        commands.entity(entry).insert((ZIndex(1), ChildOf(login)));
    } else {
        commands.entity(entry).insert(GlobalZIndex(11));
    }
    commands.entity(entry).insert((sheet::styled(
        "updater.entry",
        Node {
            position_type: PositionType::Absolute,
            // Under the bar of the login page.
            top: px(if login.is_some() { 48. } else { 8. }),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            ..default()
        },
    ),));
    let root = commands
        .spawn((
            Dialog,
            super::super::game_ui::GameModal,
            GlobalZIndex(200),
            sheet::styled(
                "updater.overlay",
                Node {
                    position_type: PositionType::Absolute,
                    width: percent(100.),
                    height: percent(100.),
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    display: Display::None,
                    ..default()
                },
            ),
            BackgroundColor(Color::srgba(0., 0., 0., 0.65)),
        ))
        .id();
    let panel = commands
        .spawn((
            TabGroup {
                order: 200,
                modal: true,
            },
            source::frame(skins.frame.clone(), [4., 17., 4., 4.]),
            sheet::styled(
                "updater.panel",
                Node {
                    max_width: percent(98.),
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
        ))
        .id();
    source::dialog_caption(
        &mut commands,
        panel,
        if package_updates {
            "Updates"
        } else {
            "Updates and recovery — stable"
        },
        skins.font.clone(),
    );
    let status = commands
        .spawn((
            Status,
            source::text("", source::font(skins.font.clone(), false)),
        ))
        .id();
    commands.entity(root).add_child(panel);
    commands.entity(panel).add_child(status);
    for (action, label) in [
        (Action::Check, "Check / Retry"),
        (Action::Download, "Download verified package"),
        (
            Action::Maintain,
            "Close client and maintain (update / verify / repair)",
        ),
        (Action::Close, "Hide (background work continues)"),
    ] {
        if package_updates && action != Action::Close {
            continue;
        }
        let label = if package_updates { tr!("Close") } else { label };
        let entity = button(&mut commands, &skins, action, label, 570.);
        commands.entity(panel).add_child(entity);
    }
}
fn button(
    commands: &mut Commands,
    skins: &Skins,
    action: Action,
    label: &str,
    width: f32,
) -> Entity {
    let entity = commands
        .spawn((action, source::button(skins.buttons.clone(), width)))
        .id();
    let caption = commands
        .spawn(source::button_caption(label, skins.font.clone()))
        .id();
    commands.entity(entity).add_child(caption);
    entity
}
