//! Optional local sprite sheets. Keep the existing controls and input handling.
use super::*;
use crate::bevy_shell::game_ui::art::LocalIcons;
use crate::bevy_shell::ui::sheet;

#[derive(Component)]
pub(super) struct ConsoleImage {
    caption: Entity,
}

fn sprite(action: &Action, mode: Mode, down: bool) -> Option<(&'static str, Rect)> {
    // The sheets of the voices are 18 pixels wide, with a pixel to spare on every side.
    if matches!(action, Action::Mode) {
        let key = match mode {
            Mode::Yell => "console_yell",
            Mode::Whisper => "console_whisper",
            _ => "console_say",
        };
        let x = if down { 19. } else { 1. };
        return Some((key, Rect::new(x, 1., x + 16., 17.)));
    }
    let (key, side, y) = match action {
        Action::PreviousTab => ("console_flash_left", 18., 0.),
        Action::NextTab => ("console_flash_right", 18., 0.),
        Action::Channels => ("console_buttons", 16., 0.),
        Action::Close => ("console_buttons", 16., 48.),
        Action::Link(widgets::ChatLink::IgnoreList) => ("console_buttons", 16., 32.),
        Action::Link(widgets::ChatLink::ServerMessages) => ("console_messages", 16., 0.),
        _ => return None,
    };
    let x = if down { side } else { 0. };
    Some((key, Rect::new(x, y, x + side, y + side)))
}

/// The picture of a scroll arrow that leads to an unread tab, when the player has it.
fn update_arrow(action: &Action) -> Option<&'static str> {
    match action {
        Action::PreviousTab => Some("console_update_left"),
        Action::NextTab => Some("console_update_right"),
        _ => None,
    }
}

pub(super) fn attach(
    mut commands: Commands,
    icons: Option<Res<LocalIcons>>,
    controls: Query<(Entity, &Control, &Children)>,
) {
    let Some(icons) = icons else { return };
    for (entity, control, children) in &controls {
        let Some((key, rect)) = sprite(&control.action, Mode::Say, false) else {
            continue;
        };
        let Some((handle, _)) = icons.get(key) else {
            continue;
        };
        if matches!(control.action, Action::Mode)
            && ["console_yell", "console_whisper"]
                .iter()
                .any(|k| icons.get(k).is_none())
        {
            continue;
        }
        if children.len() != 1 {
            continue;
        }
        let caption = &children[0];
        commands.entity(*caption).try_insert(Visibility::Hidden);
        let icon = commands
            .spawn((
                ConsoleImage { caption: *caption },
                ImageNode {
                    rect: Some(rect),
                    ..ImageNode::new(handle.clone())
                },
                sheet::styled(
                    "chat.console_icon",
                    Node {
                        position_type: PositionType::Absolute,
                        left: px(-1.),
                        right: px(-1.),
                        top: px(-1.),
                        bottom: px(-1.),
                        ..default()
                    },
                ),
                Pickable::IGNORE,
            ))
            .id();
        commands.entity(entity).add_child(icon);
    }
}

pub(super) fn update(
    icons: Option<Res<LocalIcons>>,
    state: Res<ChatState>,
    controls: Query<(&Control, Has<bevy::ui::Pressed>)>,
    colors: Query<&TextColor>,
    mut images: Query<(&ChildOf, &ConsoleImage, &mut ImageNode)>,
) {
    let Some(icons) = icons else { return };
    for (parent, icon, mut image) in &mut images {
        let Ok((control, down)) = controls.get(parent.parent()) else {
            continue;
        };
        let Some((mut key, rect)) = sprite(&control.action, state.mode, down) else {
            continue;
        };
        let unread = colors
            .get(icon.caption)
            .is_ok_and(|c| c.0 == widgets::UNREAD_ARROW);
        let own =
            update_arrow(&control.action).filter(|key| unread && !down && icons.get(key).is_some());
        key = own.unwrap_or(key);
        let Some((handle, _)) = icons.get(key) else {
            continue;
        };
        if image.image != *handle {
            image.image = handle.clone();
        }
        if image.rect != Some(rect) {
            image.rect = Some(rect);
        }
        let tint = if unread && own.is_none() {
            widgets::UNREAD_ARROW
        } else {
            Color::WHITE
        };
        if image.color != tint {
            image.color = tint;
        }
    }
}

#[test]
fn active_and_pressed_console_regions_match_the_sheet() {
    for (action, y) in [
        (Action::Close, 48.),
        (Action::Channels, 0.),
        (Action::Link(widgets::ChatLink::IgnoreList), 32.),
    ] {
        for (down, x) in [(true, 16.), (false, 0.)] {
            assert_eq!(
                sprite(&action, Mode::Say, down),
                Some(("console_buttons", Rect::new(x, y, x + 16., y + 16.)))
            );
        }
    }
    assert_eq!(
        sprite(
            &Action::Link(widgets::ChatLink::ServerMessages),
            Mode::Say,
            true
        ),
        Some(("console_messages", Rect::new(16., 0., 32., 16.)))
    );
    for (mode, key) in [
        (Mode::Say, "console_say"),
        (Mode::Whisper, "console_whisper"),
        (Mode::Yell, "console_yell"),
    ] {
        assert_eq!(
            sprite(&Action::Mode, mode, true),
            Some((key, Rect::new(19., 1., 35., 17.)))
        );
    }
    assert!(sprite(&Action::ComposerMode, Mode::Say, false).is_none());
    // The sheet has no picture of it: the button keeps its own icon.
    assert!(sprite(&Action::Link(widgets::ChatLink::Exiva), Mode::Say, false).is_none());
}

#[test]
fn startup_preserves_missing_art_and_follows_parent_press() {
    let mut app = App::new();
    app.init_resource::<ChatState>()
        .insert_resource(LocalIcons::fixture(&["console_buttons", "console_say"]))
        .add_systems(PostStartup, attach)
        .add_systems(Last, update);
    let mut control = |action| {
        let caption = app.world_mut().spawn(Visibility::Inherited).id();
        let parent = app
            .world_mut()
            .spawn(Control {
                action,
                generation: 0,
            })
            .add_child(caption)
            .id();
        (parent, caption)
    };
    let (parent, caption) = control(Action::Close);
    let (_, voice) = control(Action::Mode);
    app.update();
    assert_eq!(
        app.world().get::<Visibility>(caption),
        Some(&Visibility::Hidden)
    );
    assert_eq!(
        app.world().get::<Visibility>(voice),
        Some(&Visibility::Inherited)
    );
    app.world_mut().entity_mut(parent).insert(bevy::ui::Pressed);
    app.update();
    let mut images = app
        .world_mut()
        .query_filtered::<&ImageNode, With<ConsoleImage>>();
    assert_eq!(
        images.single(app.world()).ok().and_then(|image| image.rect),
        Some(Rect::new(16., 48., 32., 64.))
    );
}

#[test]
fn an_arrow_to_an_unread_tab_takes_its_own_picture_only_when_present() {
    for present in [true, false] {
        let mut keys = vec!["console_flash_left"];
        if present {
            keys.push("console_update_left");
        }
        let mut app = App::new();
        app.init_resource::<ChatState>()
            .insert_resource(LocalIcons::fixture(&keys))
            .add_systems(PostStartup, attach)
            .add_systems(Last, update);
        let caption = app
            .world_mut()
            .spawn((Visibility::Inherited, TextColor(widgets::UNREAD_ARROW)))
            .id();
        let arrow = app
            .world_mut()
            .spawn(Control {
                action: Action::PreviousTab,
                generation: 0,
            })
            .add_child(caption)
            .id();
        let color = |app: &mut App| {
            app.world_mut()
                .query_filtered::<&ImageNode, With<ConsoleImage>>()
                .single(app.world())
                .map(|image| image.color)
                .ok()
        };
        app.update();
        let tint = if present {
            Color::WHITE
        } else {
            widgets::UNREAD_ARROW
        };
        assert_eq!(color(&mut app), Some(tint));
        // The pressed arrow has no picture of its own for something new.
        app.world_mut().entity_mut(arrow).insert(bevy::ui::Pressed);
        app.update();
        assert_eq!(color(&mut app), Some(widgets::UNREAD_ARROW));
    }
}
