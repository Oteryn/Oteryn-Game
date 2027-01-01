//! A bounded search/picker over the current server catalogue, retaining display identity.
use super::*;
use crate::bevy_shell::game_ui::{modal::ModalGuard, spell_art};
use crate::bevy_shell::ui::sheet;
use crate::play::SpellAim;
use bevy::ui::{Checked, ScrollPosition};
use oteryn_session::spell_catalog::SpellCatalogEntry;

const PAGE: usize = 12;
/// What OTClient writes into the parameter field for Levitate; it is no parameter itself.
const LEVITATE_HINT: &str = "up|down";
/// The spell window lists one spell under the other, in rows of 34 pixels without a gap.
const ROW_HEIGHT: f32 = 34.;
/// The height of the list in the spell window.
const LIST_HEIGHT: f32 = 338.;
/// The light ground of the chosen spell.
const CHOSEN: Color = Color::srgb_u8(88, 88, 88);
pub const PARAMETER_FIELD: usize = 6;

#[derive(Component)]
pub struct ParameterControl;
#[derive(Component)]
pub struct CatalogRoot;
#[derive(Component, Clone)]
pub struct Choice {
    pub slot: usize,
    pub generation: u64,
    pub cast_index: u32,
    pub name: String,
    pub words: String,
}
#[derive(PartialEq, Eq)]
pub struct Key {
    pub selected: (usize, u64),
    pub query: String,
    page: usize,
    pub entries: Vec<Row>,
}
#[derive(PartialEq, Eq)]
pub struct Row {
    pub cast_index: u32,
    pub name: String,
    pub words: String,
    pub level: u32,
    pub available: bool,
    cell: Option<u8>,
}
/// The spell chosen in the spell window; "Ok" and "Apply" assign it.
#[derive(Clone)]
pub struct Picked {
    pub cast_index: u32,
    pub name: String,
    pub words: String,
    pub aim: SpellAim,
    pub(super) cell: Option<u8>,
}
impl Picked {
    pub fn new(entry: &SpellCatalogEntry, aim: SpellAim) -> Self {
        Self {
            cast_index: entry.cast_index,
            name: entry.name.clone(),
            words: entry.words.clone(),
            aim,
            cell: crate::spell::catalogue_icon_cell(entry),
        }
    }
}

fn default_aim(entry: &SpellCatalogEntry) -> SpellAim {
    if entry.needs_direction == Some(true) {
        SpellAim::Facing
    } else {
        SpellAim::Target
    }
}

/// The spell the slot already casts.
fn saved_spell(owner: &HostOwner, entries: &[SpellCatalogEntry], slot: usize) -> Option<Picked> {
    let link = &owner.play.as_ref()?.link;
    let by_index = |index: u32| {
        entries
            .iter()
            .find(|entry| entry.cast_index == index)
            .map(|entry| Picked::new(entry, default_aim(entry)))
    };
    match owner.settings.preferences.bar_actions.0.get(&slot) {
        Some(BarAction::Spell { name, words, aim }) => entries
            .iter()
            .find(|entry| entry.name == *name && entry.words == *words)
            .map(|entry| Picked::new(entry, *aim)),
        Some(action) => by_index(link.stored_spell(action.sent_text()?)?),
        None => by_index(link.slot_snapshot(slot)?.cast_index?.get()),
    }
}

/// The learned spell of a slot without a saved action, as an action of its own.
pub(in crate::bevy_shell::game_ui::actions) fn bound_spell(
    owner: &HostOwner,
    slot: usize,
) -> Option<BarAction> {
    let panel = owner.play.as_ref()?.link.spell_catalog_panel();
    let spell = saved_spell(owner, panel.catalog.entries(), slot)?;
    Some(BarAction::Spell {
        name: spell.name,
        words: spell.words,
        aim: spell.aim,
    })
}

/// Saves the picked spell with the typed parameter.
pub fn assign(owner: &HostOwner, state: &EditorState, slot: usize, values: &[String]) -> String {
    let (Some(play), Some(spell)) = (&owner.play, &state.spell) else {
        return REFUSED.into();
    };
    let parameter = values
        .get(PARAMETER_FIELD)
        .filter(|_| play.link.spell_parameters_selected())
        .map(|value| value.replace('"', ""))
        .filter(|value| value != LEVITATE_HINT)
        .unwrap_or_default();
    let action = if parameter.is_empty() {
        BarAction::Spell {
            name: spell.name.clone(),
            words: spell.words.clone(),
            aim: spell.aim,
        }
    } else {
        let Some(action) =
            crate::play::PlayLink::parameter_spell_assignment(&spell.words, &parameter)
        else {
            return "Choose a spell that takes a parameter and enter up to 128 UTF-8 bytes without quotes or control characters.".into();
        };
        action
    };
    if play.link.assign_bar_action(slot, action) {
        SAVED.into()
    } else {
        "Spell catalogue changed; choose the spell again.".into()
    }
}

pub(super) fn spawn_parameter_field(commands: &mut Commands, panel: Entity, skins: &Skins) {
    let label = commands
        .spawn((
            ParameterControl,
            source::text("Spell parameter", source::font(skins.font.clone(), false)),
            sheet::styled(
                "action_editor.parameter.label",
                Node {
                    display: Display::None,
                    ..default()
                },
            ),
        ))
        .id();
    let frame = commands
        .spawn((
            ParameterControl,
            source::frame(skins.inset.clone(), [1.; 4]),
            sheet::styled(
                "action_editor.parameter",
                Node {
                    width: percent(100.),
                    display: Display::None,
                    ..default()
                },
            ),
        ))
        .id();
    let field = commands
        .spawn((
            Field(PARAMETER_FIELD),
            TextInput,
            EditableText {
                max_characters: Some(128),
                ..default()
            },
            source::font(skins.font.clone(), false),
            TextColor(source::TEXT_COLOR),
            TextLayout::no_wrap(),
            TextCursorStyle::default(),
            TabIndex(PARAMETER_FIELD as i32),
            sheet::styled(
                "action_editor.parameter.input",
                Node {
                    width: percent(100.),
                    ..default()
                },
            ),
        ))
        .id();
    commands.entity(frame).add_child(field);
    commands.entity(panel).add_children(&[label, frame]);
}

// The list, its parameter field and the picked row are drawn from one catalogue snapshot.
#[allow(clippy::too_many_arguments)]
pub fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    assets: Res<AssetServer>,
    mut state: ResMut<EditorState>,
    mut roots: Query<(Entity, &mut Node), With<CatalogRoot>>,
    mut fields: Query<(&Field, &mut EditableText)>,
    mut controls: Query<&mut Node, (With<ParameterControl>, Without<CatalogRoot>)>,
    choices: Query<(Entity, &Choice, Has<Checked>)>,
) {
    let Some((slot, generation)) = state.selected else {
        return;
    };
    let Some(play) = &owner.play else {
        return;
    };
    let parameters_selected = play.link.spell_parameters_selected();
    let display = if parameters_selected {
        Display::Flex
    } else {
        Display::None
    };
    for mut node in &mut controls {
        if node.display != display {
            node.display = display;
        }
    }
    if parameters_selected
        && state.catalog_key.is_none()
        && let Some(text) = owner
            .settings
            .preferences
            .bar_actions
            .0
            .get(&slot)
            .and_then(BarAction::sent_text)
        && let Some(parameter) = play.link.stored_spell_parameter(text)
        && let Some((_, mut field)) = fields
            .iter_mut()
            .find(|(field, _)| field.0 == PARAMETER_FIELD)
    {
        field.editor_mut().set_text(&parameter);
    }
    let query = fields
        .iter()
        .find(|(field, _)| field.0 == 0)
        .map_or(String::new(), |(_, text)| {
            text.value().to_string().to_lowercase()
        });
    let window = state.kind == EditorKind::Spell;
    // The spell window searches from the third letter on and lists every spell by name.
    let query = if window && query.chars().count() < 3 {
        String::new()
    } else {
        query
    };
    let page_size = if window { usize::MAX } else { PAGE };
    let searched = state
        .catalog_key
        .as_ref()
        .is_none_or(|key| key.query != query);
    if searched && state.catalog_key.is_some() {
        state.page = 0;
    }
    let panel = play.link.spell_catalog_panel();
    let mut entries: Vec<_> = panel
        .catalog
        .entries()
        .iter()
        .filter(|entry| !window || entry.rune_item.is_none())
        .filter(|entry| {
            entry.name.to_lowercase().contains(&query)
                || entry.words.to_lowercase().contains(&query)
        })
        .collect();
    if window {
        entries.sort_by(|a, b| (&a.name, &a.words).cmp(&(&b.name, &b.words)));
        if state.spell.is_none() {
            state.spell = saved_spell(&owner, panel.catalog.entries(), slot).or_else(|| {
                entries
                    .first()
                    .map(|entry| Picked::new(entry, default_aim(entry)))
            });
        }
    }
    for (entity, choice, checked) in &choices {
        let picked = window
            && state
                .spell
                .as_ref()
                .is_some_and(|spell| spell.cast_index == choice.cast_index);
        if picked && !checked {
            commands
                .entity(entity)
                .try_insert((Checked, BackgroundColor(CHOSEN)));
        } else if !picked && checked {
            commands
                .entity(entity)
                .remove::<Checked>()
                .try_insert(BackgroundColor(Color::NONE));
        }
    }
    state.page = state.page.min(entries.len().saturating_sub(1) / page_size);
    let key = Key {
        selected: (slot, generation),
        query,
        page: state.page,
        entries: entries
            .iter()
            .skip(state.page * page_size)
            .take(page_size)
            .map(|entry| Row {
                cast_index: entry.cast_index,
                name: entry.name.clone(),
                words: entry.words.clone(),
                level: entry.level,
                available: entry.available,
                cell: crate::spell::catalogue_icon_cell(entry),
            })
            .collect(),
    };
    if state.catalog_key.as_ref() == Some(&key) {
        return;
    }
    for (root, mut node) in &mut roots {
        let height = px(if window { LIST_HEIGHT } else { 92. });
        node.height = height;
        node.min_height = height;
        node.row_gap = px(if window { 0. } else { 3. });
        // The rows keep their place at the top of the list.
        node.align_content = if window {
            AlignContent::FlexStart
        } else {
            AlignContent::DEFAULT
        };
        if searched {
            // The slot's own spell starts in view.
            let line = key
                .entries
                .iter()
                .position(|row| {
                    state
                        .spell
                        .as_ref()
                        .is_some_and(|spell| spell.cast_index == row.cast_index)
                })
                .unwrap_or_default();
            commands
                .entity(root)
                .try_insert(ScrollPosition(Vec2::new(0., line as f32 * ROW_HEIGHT)));
        }
        commands.entity(root).despawn_children();
        for row in &key.entries {
            let choice = Choice {
                slot,
                generation,
                cast_index: row.cast_index,
                name: row.name.clone(),
                words: row.words.clone(),
            };
            let button = commands
                .spawn((source::button(skins.buttons.clone(), 150.), choice))
                .observe(choose)
                .id();
            if window {
                spell_row(&mut commands, &skins, &assets, button, row);
            } else {
                let text = commands
                    .spawn(source::button_caption(&row.name, skins.font.clone()))
                    .try_insert(sheet::styled(
                        "action_editor.spell.name",
                        Node {
                            overflow: Overflow::clip(),
                            ..default()
                        },
                    ))
                    .id();
                commands.entity(button).add_child(text);
            }
            commands.entity(root).add_child(button);
        }
        if key.entries.is_empty() {
            let text = commands
                .spawn(source::text(
                    "No matching spell in the current catalogue.",
                    source::font(skins.font.clone(), false),
                ))
                .id();
            commands.entity(root).add_child(text);
        }
    }
    state.catalog_key = Some(key);
}

/// Icon, name, words and level; a spell the character cannot cast yet is grey.
fn spell_row(
    commands: &mut Commands,
    skins: &Skins,
    assets: &AssetServer,
    button: Entity,
    row: &Row,
) {
    commands
        .entity(button)
        .remove::<(source::Frame, ImageNode)>();
    commands.entity(button).try_insert(sheet::styled(
        "action_editor.spell",
        Node {
            width: percent(100.),
            height: px(ROW_HEIGHT),
            align_items: AlignItems::Center,
            flex_shrink: 0.,
            ..default()
        },
    ));
    let mut picture = row
        .cell
        .map_or_else(ImageNode::default, |cell| spell_art::image(assets, cell));
    if row.cell.is_none() {
        picture.color = Color::NONE;
    } else if !row.available {
        picture.color = Color::srgb(0.35, 0.35, 0.35);
    }
    let picture = commands
        .spawn((
            picture,
            sheet::styled(
                "action_editor.spell.picture",
                Node {
                    flex_shrink: 0.,
                    ..default()
                },
            ),
            Pickable::IGNORE,
        ))
        .id();
    let words = commands
        .spawn((
            sheet::styled(
                "action_editor.spell.words",
                Node {
                    flex_direction: FlexDirection::Column,
                    flex_grow: 1.,
                    overflow: Overflow::clip(),
                    ..default()
                },
            ),
            Pickable::IGNORE,
        ))
        .id();
    for line in [&row.name, &row.words] {
        let line = commands
            .spawn(source::button_caption(line, skins.font.clone()))
            .id();
        commands.entity(words).add_child(line);
    }
    let level = commands
        .spawn(source::button_caption(
            format!("Level: {}", row.level),
            skins.font.clone(),
        ))
        .id();
    commands
        .entity(button)
        .add_children(&[picture, words, level]);
}

pub fn choose(
    event: On<Activate>,
    guard: ModalGuard,
    choices: Query<&Choice>,
    mut fields: Query<(&Field, &mut EditableText)>,
    owner: NonSend<HostOwner>,
    mut state: ResMut<EditorState>,
) {
    if !guard.allows(event.entity) {
        return;
    }
    let Ok(choice) = choices.get(event.entity) else {
        return;
    };
    if owner.modal_active()
        || owner.generation() != choice.generation
        || state.selected != Some((choice.slot, choice.generation))
    {
        return;
    }
    let Some(play) = &owner.play else {
        return;
    };
    let catalog = play.link.spell_catalog_panel();
    let entry = catalog.catalog.entries().iter().find(|entry| {
        entry.cast_index == choice.cast_index
            && entry.name == choice.name
            && entry.words == choice.words
    });
    if state.kind == EditorKind::Spell {
        let Some(entry) = entry else {
            state.message = "Spell catalogue changed; choose the spell again.".into();
            return;
        };
        let changed = state
            .spell
            .as_ref()
            .is_none_or(|spell| spell.cast_index != entry.cast_index);
        if changed {
            state.spell = Some(Picked::new(entry, default_aim(entry)));
            state.message = String::new();
            // A parameter belongs to the spell it was typed for.
            for (field, mut text) in &mut fields {
                if field.0 == PARAMETER_FIELD {
                    text.pending_edits.clear();
                    text.pending_paste = None;
                    let hint = if entry.name.to_lowercase().contains("levitate") {
                        LEVITATE_HINT
                    } else {
                        ""
                    };
                    text.editor_mut().set_text(hint);
                }
            }
        }
        return;
    }
    let parameter = play
        .link
        .spell_parameters_selected()
        .then(|| {
            fields
                .iter()
                .find_map(|(field, text)| (field.0 == PARAMETER_FIELD).then_some(text))
        })
        .flatten();
    if parameter.is_some_and(editing) {
        state.message = "Finish entering the parameter, then choose the spell.".into();
        return;
    }
    let parameter = parameter
        .map(|text| text.value().to_string())
        .unwrap_or_default();
    let spell = if parameter.is_empty() {
        BarAction::Spell {
            name: choice.name.clone(),
            words: choice.words.clone(),
            aim: if entry.is_some_and(|entry| entry.needs_direction == Some(true)) {
                crate::play::SpellAim::Facing
            } else {
                crate::play::SpellAim::Target
            },
        }
    } else {
        let Some(spell) =
            crate::play::PlayLink::parameter_spell_assignment(&choice.words, &parameter)
        else {
            state.message = "Choose a spell that takes a parameter and enter up to 128 UTF-8 bytes without quotes or control characters.".into();
            return;
        };
        spell
    };
    let message = if entry.is_none() {
        "Spell catalogue changed; choose the spell again.".into()
    } else if let Some(draft) = state.multi.as_mut() {
        add_to_multi(draft, spell)
    } else if play.link.assign_bar_action(choice.slot, spell) {
        format!("Assigned {}", choice.name)
    } else {
        "Spell catalogue changed; choose the spell again.".into()
    };
    state.message = message;
}
