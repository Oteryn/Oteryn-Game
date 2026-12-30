use super::*;

pub(super) fn input(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    field: Field,
    value: String,
    width: f32,
) {
    let mut text = EditableText::new(value);
    text.max_characters = Some(64);
    let input = commands
        .spawn((
            field,
            TextInput,
            text,
            source::font(skins.font.clone(), false),
            TextColor(source::TEXT_COLOR),
            TextLayout::no_wrap(),
            TextCursorStyle::default(),
            TabIndex(0),
            source::frame(skins.inset.clone(), [1.; 4]),
            Node {
                width: px(width),
                height: px(20.),
                padding: UiRect::all(px(3.)),
                flex_shrink: 0.,
                ..default()
            },
        ))
        .id();
    commands.entity(parent).add_child(input);
}

pub(super) fn caption(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    value: fn() -> &'static str,
) {
    let entity = label(commands, skins, parent, value());
    commands.entity(entity).try_insert(Caption(value));
}

pub(super) fn label(commands: &mut Commands, skins: &Skins, parent: Entity, value: &str) -> Entity {
    let child = commands
        .spawn(source::text(value, source::font(skins.font.clone(), false)))
        // A long sentence or translation wraps in its part.
        .try_insert(TextLayout::default())
        .id();
    commands.entity(parent).add_child(child);
    child
}

/// A line that takes no space until it has a text.
pub(super) fn note(commands: &mut Commands, skins: &Skins, parent: Entity) -> Entity {
    let note = label(commands, skins, parent, "");
    visibility(commands, note, false);
    note
}

/// The caption of a field, right-aligned before it.
pub(super) fn right_caption(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    value: fn() -> &'static str,
    width: f32,
) {
    let entity = label(commands, skins, parent, value());
    commands.entity(entity).try_insert((
        Caption(value),
        TextLayout::justify(Justify::Right),
        Node {
            width: px(width),
            align_self: AlignSelf::Center,
            ..default()
        },
    ));
}

/// The bar with the two pages, 36 pixels high.
pub(super) fn tab_bar(commands: &mut Commands, page: Entity) -> Entity {
    commands
        .spawn((
            Name::new("team_finder.tabs"),
            Node {
                height: px(36.),
                padding: px(1.).all(),
                column_gap: px(2.),
                flex_shrink: 0.,
                ..default()
            },
            BackgroundColor(Color::srgb_u8(54, 54, 54)),
            ChildOf(page),
        ))
        .id()
}

/// The open page's tab: 200 pixels wide, drawn pressed.
pub(super) fn active_tab(
    commands: &mut Commands,
    skins: &Skins,
    bar: Entity,
    value: fn() -> &'static str,
) {
    let tab = commands
        .spawn((
            source::frame(skins.buttons.down.clone(), [1.; 4]),
            Node {
                width: px(200.),
                height: px(34.),
                flex_shrink: 0.,
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
            ChildOf(bar),
        ))
        .id();
    caption(commands, skins, tab, value);
}

/// A framed part with its title in the frame's head.
pub(super) fn pane(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    title: fn() -> &'static str,
) -> Entity {
    let pane = commands
        .spawn((
            source::frame(skins.inset.clone(), [1.; 4]),
            Node {
                min_height: px(0.),
                padding: UiRect {
                    top: px(22.),
                    ..px(7.).all()
                },
                flex_direction: FlexDirection::Column,
                row_gap: px(5.),
                ..default()
            },
            ChildOf(parent),
        ))
        .id();
    let header = source::dialog_caption(commands, pane, title(), skins.font.clone());
    // The title follows the language like every other caption.
    commands
        .entity(header)
        .queue(move |header: EntityWorldMut| {
            if let Some(text) = header
                .get::<Children>()
                .and_then(|children| children.first())
                .copied()
            {
                header
                    .into_world_mut()
                    .entity_mut(text)
                    .insert(Caption(title));
            }
        });
    pane
}

/// The groove over the foot of the window: 5 pixels above it, 10 below.
pub(super) fn groove(commands: &mut Commands, parent: Entity) {
    commands.spawn((
        Node {
            width: percent(100.),
            height: px(2.),
            margin: UiRect {
                top: px(5.),
                bottom: px(10.),
                ..default()
            },
            border: UiRect::bottom(px(1.)),
            flex_shrink: 0.,
            ..default()
        },
        BackgroundColor(Color::srgb_u8(32, 32, 32)),
        BorderColor::all(Color::srgb_u8(105, 105, 105)),
        crate::bevy_shell::local_art::skin::Dress::Groove,
        ChildOf(parent),
    ));
}

pub(super) fn row(commands: &mut Commands, parent: Entity) -> Entity {
    let child = commands
        .spawn(Node {
            column_gap: px(5.),
            flex_wrap: FlexWrap::Wrap,
            row_gap: px(5.),
            flex_shrink: 0.,
            ..default()
        })
        .id();
    commands.entity(parent).add_child(child);
    child
}

pub(super) fn buttons<const N: usize>(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    width: f32,
) -> [Button; N] {
    std::array::from_fn(|_| button(commands, skins, parent, Some(width)))
}

/// A button at least this wide, or a row of a list without a width.
pub(super) fn button(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    width: Option<f32>,
) -> Button {
    let mut entity = commands.spawn(source::button(skins.buttons.clone(), 128.));
    let node = match width {
        // A longer translation widens its button.
        Some(width) => Node {
            min_width: px(width),
            min_height: px(20.),
            padding: UiRect::horizontal(px(4.)),
            border: px(1.).all(),
            flex_shrink: 0.,
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            ..default()
        },
        None => Node {
            width: percent(100.),
            min_height: px(16.),
            padding: UiRect::axes(px(2.), px(1.)),
            flex_shrink: 0.,
            align_items: AlignItems::Center,
            ..default()
        },
    };
    entity.try_insert(node);
    let child = entity.observe(activate).id();
    commands.entity(parent).add_child(child);
    let text = commands
        .spawn(source::button_caption("", skins.font.clone()))
        .id();
    if width.is_none() {
        commands.entity(text).try_insert((
            TextLayout::default(),
            Node {
                max_width: percent(100.),
                flex_shrink: 1.,
                ..default()
            },
        ));
    }
    commands.entity(child).add_child(text);
    Button {
        entity: child,
        text,
    }
}
