//! Hotkey editor over the existing scoped preference draft and dispatcher.
use super::super::{owner::HostOwner, ui::Skins};
use crate::bevy_shell::ui::sheet;
use crate::play::{CustomAction, ObjectTarget, ReferencePreferences};
use bevy::{
    prelude::*,
    text::EditableText,
    ui_widgets::{Activate, Button, TextInput},
};
use oteryn_client_runtime::depot::ItemEntry;
use oteryn_client_ui_bevy as source;
mod capture;
mod map_picker;
mod object_picker;
mod rows;
use capture::{capture, lock_input};
use object_picker::project as objects;
use rows::{EQUIP, MODES, Row, allowed, fitting, rows};

fn save(
    p: &mut ReferencePreferences,
    old: Option<&str>,
    key: &str,
    action: CustomAction,
) -> Result<(), String> {
    let mut candidate = p.clone();
    if let Some(old) = old {
        candidate.custom_hotkeys.remove(old);
    }
    candidate
        .assign_custom_hotkey(key, action)
        .map_err(|error| error.to_string())?;
    *p = candidate;
    Ok(())
}
fn action(
    mode: usize,
    text: &str,
    send: bool,
    definition: &str,
    subtype: &str,
) -> Option<CustomAction> {
    if mode == 0 {
        return Some(CustomAction::Text {
            text: text.into(),
            send,
        });
    }
    if let Some(action) = mode
        .checked_sub(6)
        .and_then(|index| crate::play::SpecialAction::ALL.get(index))
    {
        return Some(CustomAction::Special { action: *action });
    }
    Some(CustomAction::Object {
        definition: definition.parse().ok()?,
        sub_type: subtype.parse().ok()?,
        target: match mode {
            1 => ObjectTarget::SelfActor,
            2 => ObjectTarget::CurrentTarget,
            3 => ObjectTarget::Cursor,
            5 => ObjectTarget::CursorPosition,
            EQUIP => ObjectTarget::Equip,
            _ => ObjectTarget::Use,
        },
    })
}
/// The custom hotkeys of a new character.
pub(super) fn restore_defaults(prefs: &mut ReferencePreferences) {
    prefs.custom_hotkeys.clear();
    for (chord, action) in crate::play::default_custom_hotkeys() {
        let _ = prefs.assign_custom_hotkey(&chord, action);
    }
}
/// Takes the pressed key as the answer to "Capture key".
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct CaptureKey;
#[derive(Component)]
pub struct Editor {
    generation: u64,
    selected: Option<String>,
    mode: usize,
    send: bool,
    feedback: String,
    capturing: bool,
    picking: bool,
    map_pick: bool,
}
impl Editor {
    /// Whether the next key is the answer to "Capture key".
    pub fn capturing(&self) -> bool {
        self.capturing
    }
}
#[derive(Component)]
struct Field(usize);
#[derive(Component)]
struct Listing;
#[derive(Component)]
struct Caption;
#[derive(Component)]
struct Objects;
#[derive(Component)]
enum Control {
    Select(String),
    New,
    Capture,
    Pick,
    PickMap,
    Object(ItemEntry),
    /// A radio row: what the key does, an index into [`MODES`].
    Mode(usize),
    Auto,
    Save,
    Remove,
    ClearObject,
    Reset,
}

pub fn install(app: &mut App) {
    app.add_message::<bevy::input::keyboard::KeyboardInput>()
        .add_systems(
            Update,
            (
                capture.in_set(CaptureKey),
                lock_input,
                project,
                rows::marks,
                objects,
                map_picker::project,
            )
                .chain(),
        );
}
pub fn build(commands: &mut Commands, parent: Entity, skins: &Skins) {
    let root = commands
        .spawn((
            Editor {
                generation: 0,
                selected: None,
                mode: 0,
                send: false,
                feedback: String::new(),
                capturing: false,
                picking: false,
                map_pick: false,
            },
            sheet::styled(
                "hotkeys.editor",
                Node {
                    flex_direction: FlexDirection::Column,
                    width: percent(100.),
                    ..default()
                },
            ),
        ))
        .id();
    commands.entity(parent).add_child(root);
    label(commands, root, skins, "Current hotkeys:");
    let listing = commands
        .spawn((
            Listing,
            bevy::ui_widgets::ScrollArea,
            sheet::styled(
                "hotkeys.listing",
                Node {
                    overflow: Overflow::scroll_y(),
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
        ))
        .id();
    commands.entity(root).add_child(listing);
    let objects = commands
        .spawn((
            Objects,
            sheet::styled(
                "hotkeys.objects",
                Node {
                    display: Display::None,
                    overflow: Overflow::scroll_y(),
                    flex_wrap: FlexWrap::Wrap,
                    ..default()
                },
            ),
            bevy::ui_widgets::ScrollArea,
        ))
        .id();
    commands.entity(root).add_child(objects);
    for (index, title) in [
        "Key chord (for example F9)",
        "Text macro",
        "Object definition id",
        "Object subtype",
    ]
    .iter()
    .enumerate()
    {
        label(commands, root, skins, title);
        let field = commands
            .spawn((
                Field(index),
                TextInput,
                EditableText::new(if index == 3 { "0" } else { "" }),
                source::font(skins.font.clone(), false),
                TextColor(source::TEXT_COLOR),
                bevy::text::TextCursorStyle::default(),
                bevy::input_focus::tab_navigation::TabIndex(0),
                sheet::styled(
                    "hotkeys.field",
                    Node {
                        width: percent(100.),
                        ..default()
                    },
                ),
                BackgroundColor(Color::srgb(0.1, 0.1, 0.1)),
            ))
            .id();
        commands.entity(root).add_child(field);
    }
    let caption = label(commands, root, skins, "");
    commands.entity(caption).try_insert(Caption);
    let modes = commands
        .spawn(sheet::styled(
            "hotkeys.modes",
            Node {
                flex_wrap: FlexWrap::Wrap,
                ..default()
            },
        ))
        .id();
    commands.entity(root).add_child(modes);
    for (mode, title) in MODES.into_iter().enumerate() {
        button(commands, modes, skins, title, Control::Mode(mode));
    }
    let bar = commands
        .spawn(sheet::styled(
            "hotkeys.toolbar",
            Node {
                flex_wrap: FlexWrap::Wrap,
                ..default()
            },
        ))
        .id();
    commands.entity(root).add_child(bar);
    for (text, control) in [
        ("New", Control::New),
        ("Capture key", Control::Capture),
        ("Choose carried object", Control::Pick),
        ("Choose on map", Control::PickMap),
        ("Send automatically", Control::Auto),
        ("Add / Save", Control::Save),
        ("Remove", Control::Remove),
        ("Clear object", Control::ClearObject),
        ("Reset hotkeys", Control::Reset),
    ] {
        button(commands, bar, skins, text, control);
    }
}
fn label(commands: &mut Commands, parent: Entity, skins: &Skins, text: &str) -> Entity {
    let id = commands
        .spawn(source::text(text, source::font(skins.font.clone(), false)))
        .id();
    commands.entity(parent).add_child(id);
    id
}
fn button(
    commands: &mut Commands,
    parent: Entity,
    skins: &Skins,
    text: &str,
    control: Control,
) -> Entity {
    let id = commands
        .spawn((
            Button,
            control,
            Node {
                min_height: px(22.),
                padding: UiRect::all(px(3.)),
                ..default()
            },
            BackgroundColor(Color::srgb(0.22, 0.22, 0.22)),
            bevy::input_focus::tab_navigation::TabIndex(0),
        ))
        .observe(activate)
        .id();
    if !text.is_empty() {
        label(commands, id, skins, text);
    }
    commands.entity(parent).add_child(id);
    id
}
fn activate(
    event: On<Activate>,
    controls: Query<&Control>,
    mut editors: Query<&mut Editor>,
    mut fields: Query<(&Field, &mut EditableText)>,
    mut owner: NonSendMut<HostOwner>,
    guard: super::modal::ModalGuard,
    mut focus: ResMut<bevy::input_focus::InputFocus>,
) {
    if !guard.allows(event.entity) || owner.preferences_draft().is_none() {
        return;
    }
    let Ok(control) = controls.get(event.entity) else {
        return;
    };
    let Some(mut editor) = editors.iter_mut().next() else {
        return;
    };
    if editor.generation != owner.generation() {
        return;
    }
    if fields
        .iter()
        .any(|(_, text)| super::super::pending_text::editing(text))
    {
        editor.feedback = "Text is still updating; try again".into();
        return;
    }
    let mut values = [String::new(), String::new(), String::new(), String::new()];
    for (field, text) in &fields {
        values[field.0] = text.value().to_string();
    }
    if !matches!(control, Control::Capture) {
        editor.capturing = false;
    }
    match control {
        Control::Select(key) => {
            let Some(a) = owner
                .preferences_draft()
                .and_then(|p| p.custom_hotkeys.get(key))
            else {
                return;
            };
            editor.capturing = false;
            editor.picking = false;
            editor.feedback.clear();
            editor.selected = Some(key.clone());
            values = [key.clone(), String::new(), String::new(), "0".into()];
            editor.mode = 0;
            editor.send = false;
            match a {
                CustomAction::Text { text, send } => {
                    editor.mode = 0;
                    editor.send = *send;
                    values[1] = text.clone();
                }
                CustomAction::Special { action } => {
                    editor.mode = 6 + crate::play::SpecialAction::ALL
                        .iter()
                        .position(|value| value == action)
                        .unwrap_or(0);
                }
                CustomAction::Object {
                    definition,
                    sub_type,
                    target,
                } => {
                    editor.mode = match target {
                        ObjectTarget::SelfActor => 1,
                        ObjectTarget::CurrentTarget => 2,
                        ObjectTarget::Cursor => 3,
                        ObjectTarget::CursorPosition => 5,
                        ObjectTarget::Equip => EQUIP,
                        ObjectTarget::Use => 4,
                    };
                    values[2] = definition.to_string();
                    values[3] = sub_type.to_string();
                }
                _ => {
                    editor.feedback =
                        "Choose a text or object action to replace this binding".into();
                }
            }
        }
        Control::Capture => {
            editor.capturing = !editor.capturing;
            editor.picking = false;
            focus.clear();
            editor.feedback = if editor.capturing {
                "Press a key with optional modifiers; click Capture key again to cancel"
            } else {
                "Key capture cancelled"
            }
            .into();
        }
        Control::PickMap => {
            editor.map_pick = owner.play.is_some();
            editor.picking = false;
            editor.capturing = false;
            focus.clear();
        }
        Control::Pick => {
            editor.picking = !editor.picking;
            editor.capturing = false;
            editor.feedback = "Choose a carried object.".into();
        }
        Control::Object(item) => {
            if !editor.picking {
                return;
            }
            if !owner
                .play
                .as_ref()
                .is_some_and(|play| object_picker::carried(&play.link).contains(item))
            {
                editor.feedback = "Object is no longer carried; choose again".into();
                return;
            }
            editor.picking = false;
            // As in OTClient, an object used on something starts with the crosshair. A key that
            // equips goes on to equip the new object.
            if editor.mode != EQUIP {
                if let Some(mode) = fitting(&owner, item) {
                    editor.mode = mode;
                } else if !(1..=5).contains(&editor.mode) {
                    editor.mode = 4;
                }
            }
            values[2] = item.item_definition_ref.to_string();
            values[3] = item.sub_type.to_string();
            editor.feedback = tr!("Object selected; Add / Save to assign").into();
        }
        Control::New => {
            editor.capturing = false;
            editor.picking = false;
            editor.feedback.clear();
            editor.selected = None;
            values = [String::new(), String::new(), String::new(), "0".into()];
        }
        Control::Mode(mode) => {
            if !allowed(&owner, &values[2], *mode) {
                editor.feedback = tr!("Choose an object that can be used this way first").into();
                return;
            }
            editor.mode = *mode;
        }
        Control::Auto => editor.send = !editor.send,
        Control::ClearObject => {
            if let Some(key) = &editor.selected {
                owner.edit_preferences(|prefs| {
                    if let Some(action @ CustomAction::Object { .. }) =
                        prefs.custom_hotkeys.get_mut(key)
                    {
                        *action = CustomAction::Unassigned;
                    }
                });
            }
            editor.mode = 0;
            editor.send = false;
            editor.picking = false;
            values[1].clear();
            values[2].clear();
            values[3] = "0".into();
        }
        Control::Reset => {
            owner.edit_preferences(restore_defaults);
            editor.selected = None;
            editor.mode = 0;
            editor.picking = false;
            editor.send = false;
            editor.feedback = "Hotkeys reset".into();
            values = [String::new(), String::new(), String::new(), "0".into()];
        }
        Control::Remove => {
            if let Some(key) = editor.selected.take() {
                owner.edit_preferences(|p| {
                    p.custom_hotkeys.remove(&key);
                });
            }
        }
        Control::Save => {
            let Some(a) = action(editor.mode, &values[1], editor.send, &values[2], &values[3])
            else {
                editor.feedback = "Enter valid object ids".into();
                return;
            };
            let mut result = Ok(());
            owner.edit_preferences(|p| {
                result = save(p, editor.selected.as_deref(), &values[0], a);
            });
            editor.feedback = if result.is_ok() {
                editor.selected = Some(values[0].trim().to_ascii_uppercase());
                "Binding updated"
            } else {
                "Invalid or conflicting binding"
            }
            .into();
        }
    }
    // A choice changes the selected hotkey at once; only a typed text or key needs Add / Save.
    if matches!(
        control,
        Control::Mode(_) | Control::Auto | Control::Object(_)
    ) && let Some(key) = editor.selected.clone()
        && let Some(chosen) = action(editor.mode, &values[1], editor.send, &values[2], &values[3])
    {
        let mut result = Ok(());
        owner.edit_preferences(|p| result = save(p, Some(&key), &key, chosen));
        if result.is_ok() {
            editor.feedback = "Binding updated".into();
        }
    }
    for (field, mut text) in &mut fields {
        text.pending_edits.clear();
        text.pending_paste = None;
        text.editor_mut().set_text(&values[field.0]);
    }
}
// The retained editor, list and caption have separate ECS roles.
#[allow(clippy::too_many_arguments)]
fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    mut editors: Query<&mut Editor>,
    lists: Query<(Entity, Ref<Listing>)>,
    mut captions: Query<(&mut Text, &mut TextColor), With<Caption>>,
    mut held: Local<Vec<Row>>,
) {
    let Some(p) = owner.preferences_draft() else {
        for mut editor in &mut editors {
            editor.capturing = false;
            editor.picking = false;
            editor.map_pick = false;
        }
        held.clear();
        return;
    };
    let Some(mut editor) = editors.iter_mut().next() else {
        held.clear();
        return;
    };
    if editor.generation != owner.generation() {
        editor.map_pick = false;
        editor.capturing = false;
        editor.picking = false;
    }
    editor.generation = owner.generation();
    for (mut text, mut color) in &mut captions {
        let shown = if editor.feedback.contains("conflict") {
            Color::srgb(1., 0.3, 0.3)
        } else {
            source::TEXT_COLOR
        };
        if color.0 != shown {
            color.0 = shown;
        }
        let caption = format!(
            "Action: {} | Send automatically: {} | {}",
            MODES[editor.mode], editor.send, editor.feedback
        );
        if text.0 != caption {
            text.0 = caption;
        }
    }
    let carried = owner
        .play
        .as_ref()
        .map_or_else(Vec::new, |play| object_picker::carried(&play.link));
    let current = rows(p, &carried);
    // The page builds a new, empty list each time it opens.
    if current != *held || lists.iter().any(|(_, list)| list.is_added()) {
        for (list, _) in &lists {
            commands.entity(list).despawn_children();
            for row in &current {
                rows::spawn(&mut commands, list, &skins, row);
            }
        }
        *held = current;
    }
}

#[cfg(test)]
#[path = "hotkeys/tests.rs"]
mod tests;
