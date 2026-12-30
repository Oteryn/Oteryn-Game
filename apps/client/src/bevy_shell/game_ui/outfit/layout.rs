use super::*;
use crate::bevy_shell::local_art::controls::ButtonArt;

/// The buttons that turn the figure left and right.
const TURN: [ButtonArt; 2] = [
    ButtonArt::new(
        [
            "images/button-rotate-left-up.png",
            "images/button-rotate-left-down.png",
        ],
        20,
        20,
    ),
    ButtonArt::new(
        [
            "images/button-rotate-right-up.png",
            "images/button-rotate-right-down.png",
        ],
        20,
        20,
    ),
];

pub(super) fn edge() -> BorderColor {
    let light = Color::srgb_u8(105, 105, 105);
    let dark = Color::srgb_u8(34, 34, 34);
    BorderColor {
        top: light,
        left: light,
        right: dark,
        bottom: dark,
    }
}

pub(super) fn panel(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    name: &'static str,
    width: f32,
    height: f32,
    horizontal: bool,
) -> Entity {
    let outer = group(
        commands,
        parent,
        Node {
            width: px(width),
            height: px(height),
            border: px(2.).all(),
            flex_direction: FlexDirection::Column,
            flex_shrink: 0.,
            ..default()
        },
    );
    commands.entity(outer).try_insert((Name::new(name), edge()));
    heading(commands, skin, outer, name);
    group(
        commands,
        outer,
        Node {
            flex_grow: 1.,
            min_height: px(0.),
            padding: UiRect {
                left: px(4.),
                right: px(4.),
                top: px(6.),
                bottom: px(4.),
            },
            flex_direction: if horizontal {
                FlexDirection::Row
            } else {
                FlexDirection::Column
            },
            column_gap: px(4.),
            row_gap: px(5.),
            ..default()
        },
    )
}

pub(super) fn checkbox(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    action: Action,
    label: &str,
    checked: bool,
    enabled: bool,
) {
    let filter = matches!(&action.kind, Kind::Gallery(_));
    let entity = commands
        .spawn((
            bevy::ui_widgets::Button,
            bevy::input_focus::tab_navigation::TabIndex(0),
            action,
            edge(),
            BackgroundColor(Color::srgba_u8(77, 77, 77, 190)),
            Node {
                width: px(if filter { 78. } else { 118. }),
                height: px(22.),
                flex_shrink: 0.,
                border: px(1.).all(),
                padding: UiRect::horizontal(px(3.)),
                align_items: AlignItems::Center,
                column_gap: px(5.),
                ..default()
            },
        ))
        .observe(activate)
        .id();
    if !enabled {
        commands
            .entity(entity)
            .try_insert(bevy::ui::InteractionDisabled);
    }
    let check = commands
        .spawn((
            Pickable::IGNORE,
            BackgroundColor(Color::srgb_u8(44, 44, 44)),
            BorderColor::all(Color::srgb_u8(112, 112, 112)),
            Node {
                width: px(12.),
                height: px(12.),
                flex_shrink: 0.,
                border: px(1.).all(),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
        ))
        .id();
    if checked {
        for (x, y) in [
            (1., 5.),
            (2., 6.),
            (3., 7.),
            (4., 6.),
            (5., 5.),
            (6., 4.),
            (7., 3.),
            (8., 2.),
        ] {
            commands.entity(check).with_child((
                Pickable::IGNORE,
                BackgroundColor(Color::srgb_u8(220, 220, 220)),
                Node {
                    position_type: PositionType::Absolute,
                    left: px(x),
                    top: px(y),
                    width: px(1.),
                    height: px(2.),
                    ..default()
                },
            ));
        }
    }
    let text = commands
        .spawn(source::text(
            caption(label),
            source::font(skin.font.clone(), true),
        ))
        .id();
    if !enabled {
        commands
            .entity(text)
            .try_insert(TextColor(Color::srgb_u8(135, 135, 135)));
    }
    commands.entity(entity).add_children(&[check, text]);
    commands.entity(parent).add_child(entity);
}

pub(super) fn portrait_controls(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    generation: u64,
    state: &State,
) {
    use animation::Control::*;
    let moving = state.playback.moving;
    for (action, label, x, y, w) in [
        (
            Movement(!moving),
            if moving {
                "Movement off"
            } else {
                "Movement on"
            },
            3.,
            3.,
            98.,
        ),
        (Left, "<", 3., 164., 20.),
        (Right, ">", 309., 164., 20.),
    ] {
        let control = button(
            commands,
            skin,
            parent,
            generation,
            Kind::Preview(action),
            label,
        );
        commands.entity(control).try_insert((
            Name::new(match label {
                "<" => "Turn left",
                ">" => "Turn right",
                _ => label,
            }),
            Node {
                position_type: PositionType::Absolute,
                left: px(x),
                top: px(y),
                width: px(w),
                height: px(20.),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..default()
            },
        ));
        if let Some(turn) = ["<", ">"].iter().position(|sign| *sign == label) {
            commands.entity(control).try_insert(TURN[turn]);
        }
    }
    if state.show_bars {
        let bars = commands
            .spawn((
                Name::new("outfit.preview.bars"),
                Pickable::IGNORE,
                BackgroundColor(Color::BLACK),
                Node {
                    position_type: PositionType::Absolute,
                    left: px(151.),
                    top: px(149.),
                    width: px(27.),
                    height: px(7.),
                    flex_direction: FlexDirection::Column,
                    padding: px(1.).all(),
                    row_gap: px(1.),
                    ..default()
                },
            ))
            .id();
        for (amount, color) in [
            (state.levels[0], Color::srgb_u8(0, 175, 0)),
            (state.levels[1], Color::srgb_u8(0, 90, 255)),
        ] {
            commands.entity(bars).with_child((
                Pickable::IGNORE,
                BackgroundColor(color),
                Node {
                    width: percent(amount as f32),
                    height: px(2.),
                    ..default()
                },
            ));
        }
        commands.entity(parent).add_child(bars);
    }
}
