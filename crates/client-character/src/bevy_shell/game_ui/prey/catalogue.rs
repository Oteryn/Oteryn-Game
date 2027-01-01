//! The list of every creature behind a specific pick: its names follow the typed letters, the
//! chosen one is shown and the slot's Choose button sends it. The server checks the pick.
use super::*;
use crate::bevy_shell::game_ui::{
    species::{SPECIES, species},
    window_focus::KeepFocus,
};
use crate::bevy_shell::ui::sheet;
use bevy::ui_widgets::Button;

const MARK: Color = Color::srgb(0.345, 0.345, 0.345);
#[derive(Component)]
pub(super) struct Results {
    editor: Entity,
    slot: u8,
    query: Option<String>,
}
#[derive(Component)]
pub struct Row(pub &'static str);
/// What shows the chosen creature: the slot's title, its picture and the button that sends it.
#[derive(Component, Clone, Copy, PartialEq, Eq)]
pub(super) enum Shown {
    Title(u8),
    Picture,
    Send,
}

/// The search field, the picture of the chosen creature and the list of names.
pub(super) fn attach(commands: &mut Commands, skin: &Skins, face: Entity, slot: u8, search: &str) {
    let mut editor = EditableText::new(search);
    editor.max_characters = Some(256);
    let line = commands
        .spawn(sheet::styled(
            "prey.search.line",
            Node {
                width: percent(100.),
                flex_shrink: 0.,
                align_items: AlignItems::Center,
                ..default()
            },
        ))
        .id();
    let field = commands
        .spawn((
            ChildOf(line),
            TextInput,
            editor,
            KeepFocus("prey.search"),
            source::font(skin.font.clone(), false),
            TextColor(source::TEXT_COLOR),
            bevy::text::TextCursorStyle::default(),
            bevy::input_focus::tab_navigation::TabIndex(0),
            source::frame(skin.inset.clone(), [1.; 4]),
            sheet::styled(
                format!("prey.wildcard.creature.{slot}"),
                Node {
                    min_width: px(0.),
                    flex_grow: 1.,
                    flex_basis: px(0.),
                    ..default()
                },
            ),
        ))
        .id();
    crate::bevy_shell::game_ui::parts::clear_button(commands, skin, line, field);
    let picture = commands
        .spawn((
            Shown::Picture,
            sheet::styled(
                "prey.wildcard.picture",
                Node {
                    flex_shrink: 0.,
                    ..default()
                },
            ),
        ))
        .id();
    let results = commands
        .spawn((
            Results {
                editor: field,
                slot,
                query: None,
            },
            Name::new(format!("prey.catalogue.list.{slot}")),
            bevy::ui_widgets::ScrollArea,
            sheet::styled_as(
                "prey.catalogue.list",
                Node {
                    width: percent(100.),
                    flex_grow: 1.,
                    flex_basis: px(0.),
                    min_height: px(0.),
                    overflow: Overflow::scroll_y(),
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
        ))
        .id();
    commands
        .entity(face)
        .add_children(&[line, picture, results]);
}

pub(super) fn project(
    mut commands: Commands,
    skin: Res<Skins>,
    fields: Query<&EditableText>,
    mut state: ResMut<State>,
    mut results: Query<(Entity, &mut Results, &mut ScrollPosition)>,
) {
    for (root, mut list, mut scroll) in &mut results {
        let Ok(field) = fields.get(list.editor) else {
            continue;
        };
        if super::super::super::pending_text::editing(field) {
            continue;
        }
        let entered = field.value().to_string();
        let query = entered.trim().to_lowercase();
        if list.query.as_ref() == Some(&query) {
            continue;
        }
        scroll.0 = Vec2::ZERO;
        commands.entity(root).despawn_children();
        for species in SPECIES
            .iter()
            .filter(|s| s.name.to_lowercase().contains(&query))
        {
            let row = commands
                .spawn((
                    Button,
                    Row(species.key),
                    Name::new(format!("prey.catalogue.{}", species.key)),
                    source::text(species.name, source::font(skin.font.clone(), false)),
                    BackgroundColor(Color::NONE),
                ))
                .try_insert((
                    Pickable::default(),
                    sheet::styled_as(
                        "prey.catalogue.row",
                        Node {
                            width: percent(100.),
                            flex_shrink: 0.,
                            ..default()
                        },
                    ),
                ))
                .observe(choose)
                .id();
            commands.entity(root).add_child(row);
        }
        state.search = entered;
        list.query = Some(query);
    }
}
fn choose(
    event: On<Activate>,
    guard: ModalGuard,
    rows: Query<(&Row, &ChildOf)>,
    results: Query<&Results>,
    mut state: ResMut<State>,
) {
    if !guard.allows(event.entity) {
        return;
    }
    if let Ok((row, parent)) = rows.get(event.entity)
        && let Ok(list) = results.get(parent.parent())
        && state.picker == Some(list.slot)
    {
        state.picked = Some(row.0);
    }
}
/// Marks the chosen name and shows its creature on the slot.
pub(super) fn mark(
    mut commands: Commands,
    state: Res<State>,
    mut rows: Query<(&Row, &mut BackgroundColor)>,
    shown: Query<(Entity, Ref<Shown>)>,
    mut texts: Query<&mut Text>,
    mut last: Local<Option<&'static str>>,
) {
    let changed = *last != state.picked;
    *last = state.picked;
    for (row, mut background) in &mut rows {
        let colour = if Some(row.0) == state.picked {
            MARK
        } else {
            Color::NONE
        };
        if background.0 != colour {
            background.0 = colour;
        }
    }
    let Some(picked) = state.picked.and_then(species) else {
        return;
    };
    for (entity, part) in &shown {
        if !changed && !part.is_added() {
            continue;
        }
        match *part {
            Shown::Title(slot) => {
                if let Ok(mut text) = texts.get_mut(entity) {
                    text.0 = format!("{} {slot} · {}", local("Slot", "Miejsce"), picked.name);
                }
            }
            Shown::Picture => {
                commands.entity(entity).despawn_children();
                portraits::attach_sized(&mut commands, entity, picked.key, 48.);
            }
            Shown::Send => {
                commands.entity(entity).remove::<InteractionDisabled>();
            }
        }
    }
}
