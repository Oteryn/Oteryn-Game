use super::super::otui;
use super::{Handle, HostOwner, ModalGuard, Widget};
use crate::bevy_shell::local_art::skin::Dress;
use bevy::{
    picking::hover::Hovered,
    prelude::*,
    ui::Pressed,
    ui_widgets::{Activate, Button},
};

#[derive(Component)]
#[require(Hovered)]
pub(super) struct Step {
    pub(super) target: Entity,
    pub(super) direction: i8,
}

pub(in crate::bevy_shell::game_ui) fn spawn(
    commands: &mut Commands,
    outer: Entity,
    widget: Option<Widget>,
    target: Entity,
) {
    // Report rails are inside the content wrapper, below the header and navigation.
    // Rails use window coordinates even when the target is a nested row viewport.
    let (top, right, bottom) = if widget.is_some() {
        (otui::SCROLL_TOP, otui::SCROLL_RIGHT, otui::SCROLL_BOTTOM)
    } else {
        (0., otui::SCROLL_RIGHT - 1., otui::SCROLL_BOTTOM - 1.)
    };
    use bevy::ui_widgets::{ControlOrientation, Scrollbar, ScrollbarThumb};
    let track = commands
        .spawn((
            Name::new("Sidebar scrollbar"),
            Scrollbar {
                target,
                orientation: ControlOrientation::Vertical,
                min_thumb_length: otui::SCROLL_W,
            },
            Node {
                position_type: PositionType::Absolute,
                width: px(otui::SCROLL_W),
                top: px(top + otui::SCROLL_W),
                right: px(right),
                bottom: px(bottom + otui::SCROLL_W),
                border: UiRect::all(px(1.)),
                ..default()
            },
            BackgroundColor(Color::srgb_u8(40, 40, 40)),
            BorderColor::all(Color::srgb_u8(19, 19, 19)),
        ))
        .with_child((
            ScrollbarThumb {
                border: UiRect::all(px(1.)),
                ..default()
            },
            BackgroundGradient::from(LinearGradient::to_right(vec![
                ColorStop::new(Color::srgb_u8(54, 54, 54), percent(0.)),
                ColorStop::new(Color::srgb_u8(22, 22, 22), percent(15.)),
                ColorStop::new(Color::srgb_u8(96, 96, 96), percent(82.)),
                ColorStop::new(Color::srgb_u8(66, 66, 66), percent(100.)),
            ])),
            BorderColor {
                top: Color::srgb_u8(132, 132, 132),
                left: Color::srgb_u8(132, 132, 132),
                right: Color::srgb_u8(36, 36, 36),
                bottom: Color::srgb_u8(36, 36, 36),
            },
        ))
        .id();
    commands.entity(outer).add_child(track);
    if let Some(id) = widget {
        commands.entity(track).try_insert(Handle(id));
    }

    for direction in [-1, 1] {
        let up = direction < 0;
        let button = commands
            .spawn((
                Step { target, direction },
                if up {
                    Dress::ScrollUp
                } else {
                    Dress::ScrollDown
                },
                Name::new(if up { "Scroll up" } else { "Scroll down" }),
                Button,
                bevy::input_focus::tab_navigation::TabIndex(0),
                Node {
                    position_type: PositionType::Absolute,
                    width: px(otui::SCROLL_W),
                    height: px(otui::SCROLL_W),
                    right: px(right),
                    top: if up { px(top) } else { Val::Auto },
                    bottom: if up { Val::Auto } else { px(bottom) },
                    border: UiRect::all(px(1.)),
                    flex_direction: if up {
                        FlexDirection::Column
                    } else {
                        FlexDirection::ColumnReverse
                    },
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Center,
                    ..default()
                },
                BackgroundColor::default(),
                BorderColor::default(),
            ))
            .with_children(|parts| {
                for w in [2., 4., 6., 8.] {
                    parts.spawn((
                        Node {
                            width: px(w),
                            height: px(1.),
                            ..default()
                        },
                        BackgroundColor(Color::srgb_u8(22, 22, 22)),
                        Pickable::IGNORE,
                    ));
                }
            })
            .observe(activate)
            .id();
        if let Some(id) = widget {
            commands.entity(button).try_insert(Handle(id));
        }
        commands.entity(outer).add_child(button);
    }
}

pub(super) fn shade(
    mut buttons: Query<
        (
            &Hovered,
            Has<Pressed>,
            &mut BackgroundColor,
            &mut BorderColor,
        ),
        With<Step>,
    >,
) {
    for (hover, down, mut bg, mut border) in &mut buttons {
        let gray = |v| Color::srgb_u8(v, v, v);
        let fill = gray(if down {
            65
        } else if hover.0 {
            116
        } else {
            67
        });
        let (a, b) = if down {
            (gray(35), gray(135))
        } else {
            (gray(135), gray(35))
        };
        if bg.0 != fill {
            bg.0 = fill;
        }
        if border.top != a {
            *border = BorderColor {
                top: a,
                left: a,
                right: b,
                bottom: b,
            };
        }
    }
}

fn activate(
    event: On<Activate>,
    steps: Query<&Step>,
    mut bodies: Query<(&ComputedNode, &mut ScrollPosition)>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
) {
    if !guard.allows(event.entity) || owner.modal_active() {
        return;
    }
    let Ok(step) = steps.get(event.entity) else {
        return;
    };
    if let Ok((node, mut position)) = bodies.get_mut(step.target) {
        position.y = offset(
            position.y,
            step.direction,
            node.content_size().y - node.size().y,
            node.inverse_scale_factor,
        );
    }
}

fn offset(current: f32, direction: i8, overflow: f32, inverse_scale: f32) -> f32 {
    (current + otui::SCROLL_STEP * f32::from(direction))
        .clamp(0., (overflow * inverse_scale).max(0.))
}

#[test]
fn otui_step_is_logical_and_clamped_to_scrollable_area() {
    assert_eq!(offset(0., 1, 200., 0.5), 14.);
    assert_eq!(offset(94., 1, 200., 0.5), 100.);
    assert_eq!(offset(8., -1, 200., 0.5), 0.);
    assert_eq!(offset(10., 1, -20., 1.), 0.);
}
