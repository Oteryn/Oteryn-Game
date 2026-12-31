//! OTClient's hotkey list and radio rows (`game_hotkeys`, `updateHotkeyLabel` and
//! `updateHotkeyForm`): each row tells its key and action in the colour of its kind, and the
//! type of the object decides which uses can be chosen.
use super::*;
use oteryn_client_ui::world_interaction::menu::Action;

/// What a key can do; the index is the editor's mode.
pub(super) const MODES: [&str; 11] = [
    "Text",
    "Use on self",
    "Use on target",
    "Use with crosshair",
    "Use object",
    "Use at pointer",
    "Toggle WASD/chat mode",
    "Attack next battle target",
    "Attack previous battle target",
    "Toggle chase mode",
    "Equip object",
];
/// The mode after those of the special actions.
pub(super) const EQUIP: usize = 10;
/// `HotkeyColors` of OTClient.
const TEXT: Color = Color::srgb_u8(0x88, 0x88, 0x88);
const TEXT_SENT: Color = Color::srgb_u8(0xFF, 0xFF, 0xFF);
const USE: Color = Color::srgb_u8(0x88, 0x88, 0xFF);
const USE_SELF: Color = Color::srgb_u8(0x00, 0xFF, 0x00);
const USE_TARGET: Color = Color::srgb_u8(0xFF, 0x00, 0x00);
const USE_WITH: Color = Color::srgb_u8(0xF5, 0xB3, 0x25);
const ACTION: Color = Color::srgb_u8(0xF9, 0x7A, 0xCD);
const FREE: Color = Color::srgb(0.22, 0.22, 0.22);
const CHOSEN: Color = Color::srgb(0.4, 0.4, 0.4);

#[derive(Clone, PartialEq)]
pub(super) struct Row {
    pub(super) key: String,
    pub(super) text: String,
    pub(super) color: Color,
    /// The picture of the object; known only while the player carries one.
    pub(super) item: Option<ItemEntry>,
}

/// Short keys first, then by name, as OTClient sorts them.
pub(super) fn rows(p: &ReferencePreferences, carried: &[ItemEntry]) -> Vec<Row> {
    let mut rows: Vec<_> = p
        .custom_hotkeys
        .iter()
        .map(|(key, action)| {
            let (what, color) = match action {
                CustomAction::Unassigned => (String::new(), TEXT),
                CustomAction::Text { text, send } => {
                    (text.clone(), if *send { TEXT_SENT } else { TEXT })
                }
                CustomAction::Object { target, .. } => {
                    let (what, color) = match target {
                        ObjectTarget::SelfActor => ("(use object on yourself)", USE_SELF),
                        ObjectTarget::CurrentTarget => ("(use object on target)", USE_TARGET),
                        ObjectTarget::Cursor => ("(use object with crosshair)", USE_WITH),
                        ObjectTarget::CursorPosition => {
                            ("(use object at cursor position)", USE_WITH)
                        }
                        ObjectTarget::Equip => ("(equip object)", USE),
                        ObjectTarget::Use => ("(use object)", USE),
                    };
                    (what.to_owned(), color)
                }
                CustomAction::Special { action } => (action.label().to_owned(), ACTION),
                CustomAction::Utility { action } => (action.label().to_owned(), ACTION),
                CustomAction::ActionBar { slot } => (format!("Action button {slot}"), ACTION),
                CustomAction::Passive { .. } | CustomAction::PassiveStatus { .. } => {
                    ("Passive ability".to_owned(), ACTION)
                }
            };
            let item = match action {
                CustomAction::Object { definition, .. } => carried
                    .iter()
                    .find(|item| item.item_definition_ref.get() == *definition)
                    .map(|item| ItemEntry {
                        handle: std::num::NonZeroU64::MIN,
                        count: std::num::NonZeroU32::MIN,
                        ..*item
                    }),
                _ => None,
            };
            Row {
                key: key.clone(),
                text: format!("{key}: {what}"),
                color,
                item,
            }
        })
        .collect();
    rows.sort_by(|a, b| (a.key.len(), &a.key).cmp(&(b.key.len(), &b.key)));
    rows
}

pub(super) fn spawn(commands: &mut Commands, list: Entity, skins: &Skins, row: &Row) {
    let entity = button(commands, list, skins, "", Control::Select(row.key.clone()));
    let text = label(commands, entity, skins, &row.text);
    commands.entity(text).try_insert(TextColor(row.color));
    if let Some(item) = row.item {
        let icon = commands
            .spawn((
                super::super::ItemIcon(item),
                ImageNode {
                    color: Color::NONE,
                    ..default()
                },
                Node {
                    width: px(32.),
                    height: px(32.),
                    ..default()
                },
                Pickable::IGNORE,
            ))
            .id();
        commands.entity(entity).insert_children(0, &[icon]);
    }
}

/// What a use of the object does; `None` when its type is not known here.
fn kind(owner: &HostOwner, item: &ItemEntry) -> Option<Option<Action>> {
    let scene = owner.play.as_ref()?.view.scene();
    scene.container_flag(item.appearance_id)?;
    Some(scene.smart_item_action(item.appearance_id))
}

/// The first use of a newly chosen object: with the crosshair, or a plain use.
pub(super) fn fitting(owner: &HostOwner, item: &ItemEntry) -> Option<usize> {
    kind(owner, item).map(|kind| if kind == Some(Action::UseWith) { 3 } else { 4 })
}

/// Whether the radio row can be chosen: the uses need an object, and one whose type is known
/// takes only the uses of that type.
pub(super) fn allowed(owner: &HostOwner, definition: &str, mode: usize) -> bool {
    if !(1..=5).contains(&mode) && mode != EQUIP {
        return true;
    }
    let Some(definition) = definition.trim().parse::<u32>().ok().filter(|id| *id > 0) else {
        return false;
    };
    // Whether an object can be worn is for the server to say.
    if mode == EQUIP {
        return true;
    }
    owner
        .play
        .as_ref()
        .and_then(|play| {
            object_picker::carried(&play.link)
                .into_iter()
                .find(|item| item.item_definition_ref.get() == definition)
        })
        .and_then(|item| kind(owner, &item))
        .is_none_or(|kind| (kind == Some(Action::UseWith)) == (mode != 4))
}

/// Marks the selected hotkey and what it does, and greys the uses its object does not have.
pub(super) fn marks(
    owner: NonSend<HostOwner>,
    editors: Query<&Editor>,
    fields: Query<(&Field, &EditableText)>,
    mut controls: Query<(&Control, &Children, &mut BackgroundColor)>,
    mut texts: Query<&mut TextColor>,
) {
    let Some(editor) = editors.iter().next() else {
        return;
    };
    let definition = fields
        .iter()
        .find(|(field, _)| field.0 == 2)
        .map(|(_, text)| text.value().to_string())
        .unwrap_or_default();
    for (control, children, mut background) in &mut controls {
        let chosen = match control {
            Control::Mode(mode) => {
                let color = if allowed(&owner, &definition, *mode) {
                    source::TEXT_COLOR
                } else {
                    TEXT
                };
                for child in children.iter() {
                    if let Ok(mut text) = texts.get_mut(child)
                        && text.0 != color
                    {
                        text.0 = color;
                    }
                }
                editor.mode == *mode
            }
            Control::Select(key) => editor.selected.as_ref() == Some(key),
            _ => continue,
        };
        let color = if chosen { CHOSEN } else { FREE };
        if background.0 != color {
            background.0 = color;
        }
    }
}
