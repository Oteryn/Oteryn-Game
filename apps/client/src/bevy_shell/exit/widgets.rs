use super::*;
use crate::bevy_shell::ui::sheet;
use bevy::input_focus::{FocusCause, tab_navigation::TabIndex};
use oteryn_client_ui::localization::{Language, current};
use oteryn_client_ui_bevy as source;

#[derive(Component)]
pub(super) struct Logout(u64);

fn logout(
    event: On<Activate>,
    controls: Query<&Logout>,
    guard: ModalGuard,
    mut state: ResMut<State>,
    owner: NonSend<HostOwner>,
) {
    if !guard.allows(event.entity) || state.closing {
        return;
    }
    let Ok(button) = controls.get(event.entity) else {
        return;
    };
    if state.pending != Some(button.0) {
        return;
    }
    if let Some(play) = &owner.play {
        play.link.request_logout();
    }
    state.pending = None;
}

pub(super) fn setup(mut commands: Commands) {
    commands.spawn((
        Overlay,
        GameModal,
        GlobalZIndex(220),
        sheet::styled(
            "exit.dialog",
            Node {
                position_type: PositionType::Absolute,
                width: percent(100.),
                height: percent(100.),
                display: Display::None,
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
        ),
        sheet::background("exit.dialog"),
    ));
}
/// Any button that answers the exit dialog.
type ReplyButtons<'w, 's> = Query<'w, 's, (), Or<(With<Reply>, With<Logout>)>>;

#[allow(clippy::too_many_arguments)] // Projection owns the dialog state, its overlay and input focus together.
pub(super) fn project(
    mut commands: Commands,
    mut state: ResMut<State>,
    skins: Res<Skins>,
    layout: Res<template::Template>,
    owner: NonSend<HostOwner>,
    mut overlays: Query<(Entity, &mut Node), With<Overlay>>,
    replies: ReplyButtons,
    mut focus: ResMut<InputFocus>,
) {
    let playing = owner.play.is_some() && owner.phase == crate::bevy_shell::owner::Phase::Playing;
    let asked_for = Some((playing, owner.generation()));
    // Entering or leaving the game changes the answers, so the question is asked anew.
    if state.pending.is_some()
        && state.rendered == state.pending
        && state.asked_for != asked_for
        && let Some(id) = state.next.checked_add(1)
    {
        state.next = id;
        state.pending = Some(id);
    }
    let mut root = None;
    for (entity, mut node) in &mut overlays {
        let display = if state.pending.is_some() {
            Display::Flex
        } else {
            Display::None
        };
        if node.display != display {
            node.display = display;
        }
        root = Some(entity);
    }
    if state.rendered == state.pending {
        return;
    }
    if let Some(panel) = state.panel.take() {
        commands.entity(panel).despawn();
    }
    if focus.get().is_some_and(|entity| replies.contains(entity)) {
        focus.clear();
    }
    state.rendered = state.pending;
    state.asked_for = asked_for;
    let (Some(id), Some(root)) = (state.pending, root) else {
        return;
    };
    let pl = current() == Language::Pl;
    let panel = commands
        .spawn((
            crate::bevy_shell::game_ui::dialog_frame(skins.frame.clone()),
            TabGroup {
                order: 220,
                modal: true,
            },
            sheet::styled(
                "exit.panel",
                Node {
                    width: px(layout.min_width.max(if playing { 392. } else { 294. })),
                    max_width: percent(94.),
                    flex_direction: FlexDirection::Column,
                    padding: UiRect {
                        top: px(layout.top),
                        bottom: px(13.),
                        left: px(layout.left),
                        right: px(layout.right),
                    },
                    ..default()
                },
            ),
            ChildOf(root),
        ))
        .id();
    if layout.draggable {
        commands
            .entity(panel)
            .insert(crate::bevy_shell::window_drag::DraggableDialog);
    }
    source::dialog_caption(
        &mut commands,
        panel,
        if pl { "Wyjście z gry" } else { "Exit" },
        skins.font.clone(),
    );
    let prompt = match (pl, playing) {
        (true, true) => {
            "Po zamknięciu gry postać może pozostać w świecie.
Aby bezpiecznie opuścić świat, wybierz „Wyloguj”."
        }
        (false, true) => {
            "Your character may stay online if you close the game.
Choose Logout to leave the world safely."
        }
        (true, false) => "Czy chcesz zamknąć Oteryn?",
        (false, false) => "Do you want to close Oteryn?",
    };
    commands
        .spawn((
            Name::new("exit.prompt"),
            source::text(prompt, source::font(skins.font.clone(), false)),
            ChildOf(panel),
        ))
        .insert((
            TextLayout::default(),
            TextColor(layout.color),
            sheet::styled_as(
                "exit.prompt",
                Node {
                    width: percent(100.),
                    ..default()
                },
            ),
        ));
    commands.spawn((
        sheet::styled(
            "exit.separator",
            Node {
                margin: UiRect::top(px(layout.separator_gap)),
                width: percent(100.),
                ..default()
            },
        ),
        sheet::border_color("exit.separator"),
        sheet::background("exit.separator"),
        ChildOf(panel),
    ));
    let footer = commands
        .spawn((
            sheet::styled(
                "exit.footer",
                Node {
                    justify_content: JustifyContent::Center,
                    margin: UiRect::top(px(layout.footer_gap)),
                    flex_wrap: FlexWrap::Wrap,
                    ..default()
                },
            ),
            ChildOf(panel),
        ))
        .id();
    let actions = [
        ("exit.no", if pl { "Anuluj" } else { "Cancel" }),
        ("exit.logout", if pl { "Wyloguj" } else { "Logout" }),
        ("exit.yes", if pl { "Zamknij grę" } else { "Exit" }),
    ];
    for (tab, &(index, width)) in layout.buttons.iter().enumerate() {
        if index == 1 && !playing {
            continue;
        }
        let (name, caption) = actions[index];
        let button = commands
            .spawn((
                source::button(skins.buttons.clone(), width),
                Name::new(name),
                ChildOf(footer),
            ))
            .insert(TabIndex(tab as _))
            .id();
        if index == 1 {
            commands.entity(button).insert(Logout(id)).observe(logout);
        } else {
            commands
                .entity(button)
                .insert(Reply {
                    id,
                    confirm: index == 2,
                })
                .observe(activate);
        }
        commands.spawn((
            source::button_caption(caption, skins.font.clone()),
            ChildOf(button),
        ));
        // Enter answers with Logout in the game and with Exit outside of it.
        if index == if playing { 1 } else { 2 } {
            focus.set(button, FocusCause::Navigated);
        }
    }
    state.panel = Some(panel);
}
