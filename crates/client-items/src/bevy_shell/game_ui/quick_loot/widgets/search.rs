use super::*;
use bevy::{
    input_focus::tab_navigation::TabIndex,
    text::{EditableText, TextCursorStyle},
    ui_widgets::TextInput,
};

#[derive(Component)]
pub(in crate::bevy_shell::game_ui::quick_loot) struct Search;
#[derive(Component)]
pub(in crate::bevy_shell::game_ui::quick_loot) struct Item {
    pub number: String,
    /// In lower case.
    pub name: String,
}

/// What the player typed, for the field of the next drawing.
#[derive(Default)]
pub(in crate::bevy_shell::game_ui::quick_loot) struct Typed {
    pub text: String,
    pub focused: bool,
}

fn field(text: &str) -> EditableText {
    let mut field = EditableText::new(text);
    field.max_characters = Some(40);
    field
}

pub(super) fn spawn(commands: &mut Commands, skins: &Skins, parent: Entity, typed: &Typed) {
    let line = row_node(commands, parent);
    commands.entity(line).try_insert((
        Node {
            width: percent(100.),
            height: px(22.),
            flex_shrink: 0.,
            align_items: AlignItems::Center,
            column_gap: px(3.),
            border: px(1.).all(),
            padding: UiRect::left(px(3.)),
            ..default()
        },
        BorderColor::all(Color::srgb_u8(23, 23, 23)),
        BackgroundColor(Color::srgb_u8(59, 59, 59)),
    ));
    text(commands, skins, line, if pl() { "Szukaj" } else { "Find" });
    let input = commands
        .spawn((
            Search,
            Name::new("quick_loot.search"),
            TextInput,
            field(&typed.text),
            TabIndex(0),
            source::font(skins.font.clone(), false),
            TextColor(source::TEXT_COLOR),
            TextLayout::no_wrap(),
            TextCursorStyle::default(),
            Node {
                height: px(20.),
                flex_basis: px(0.),
                flex_grow: 1.,
                min_width: px(0.),
                padding: px(3.).all(),
                ..default()
            },
        ))
        .id();
    if typed.focused {
        commands
            .entity(input)
            .try_insert(bevy::input_focus::AutoFocus);
    }
    let reset = commands
        .spawn((
            Name::new("quick_loot.reset"),
            source::button(skins.buttons.clone(), 20.),
        ))
        .observe(
            move |event: On<Activate>, guard: ModalGuard, mut commands: Commands| {
                if guard.allows(event.entity) {
                    commands.entity(input).try_insert(field(""));
                }
            },
        )
        .id();
    let caption = commands
        .spawn(source::button_caption("×", skins.font.clone()))
        .id();
    commands.entity(reset).add_child(caption);
    commands.entity(line).add_children(&[input, reset]);
}

pub(in crate::bevy_shell::game_ui::quick_loot) fn project(
    fields: Query<Ref<EditableText>, With<Search>>,
    mut rows: Query<(Ref<Item>, &mut Node)>,
) {
    let Ok(search) = fields.single() else { return };
    if !search.is_changed() && !rows.iter().any(|(item, _)| item.is_added()) {
        return;
    }
    let value = search.value().to_string();
    let query = value.trim().to_lowercase();
    for (item, mut node) in &mut rows {
        if search.is_changed() || item.is_added() {
            let shown = match query.strip_prefix('#') {
                Some(number) => item.number.contains(number),
                None => item.number.contains(&query) || item.name.contains(&query),
            };
            let display = if shown { Display::Flex } else { Display::None };
            if node.display != display {
                node.display = display;
            }
        }
    }
}
