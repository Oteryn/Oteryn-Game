//! OTClient opens one small window per assignment (`logics/ActionAssignmentWindows.lua`). They
//! share this editor's root: each part of it is shown only for its own windows.
use super::*;
use crate::bevy_shell::game_ui::{ItemIcon, spell_art};
use crate::bevy_shell::ui::sheet;
use crate::play::SpecialAction;
use bevy::ui::InteractionDisabled;
use oteryn_session::ItemEntry;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EditorKind {
    #[default]
    Multi,
    Spell,
    Object,
    Text,
    Hotkey,
    Passive,
    Action,
}
/// The windows a part of the editor belongs to.
#[derive(Component)]
pub struct ShownFor(pub &'static [EditorKind]);
/// The window's caption bar; its child holds the text.
#[derive(Component)]
pub struct Title;
/// The window itself, whose width follows the assignment.
#[derive(Component)]
pub struct Panel;
/// The picture of the picked spell or object.
#[derive(Component)]
pub struct Preview;
/// The words beside the picture.
#[derive(Component)]
pub struct PreviewText;
/// A radio row: how the object is used, or which passive ability is shown.
#[derive(Component, Clone, Copy)]
pub struct ModeRow(pub Edit);
/// The check mark of a radio row or of the "Send automatically" box.
#[derive(Component, Clone, Copy)]
pub struct Mark(pub Entity);

/// OTClient's order and words (`html/object.html`); the last row is this client's own.
const OBJECT_ROWS: [(Edit, &str); 7] = [
    (Edit::SelfActor, "Use on yourself"),
    (Edit::Target, "Use on target"),
    (Edit::Cursor, "With crosshair"),
    (Edit::CursorPosition, "Use at cursor position"),
    (Edit::Equip, "Equip/Unequip"),
    (Edit::Use, "Use"),
    (Edit::ToggleContainer, "Open / close container"),
];

/// The widths of the windows in Tibia's own client; the last two are this client's own.
pub const fn width(kind: EditorKind) -> f32 {
    match kind {
        EditorKind::Spell => 374.,
        EditorKind::Object => 298.,
        EditorKind::Text | EditorKind::Passive => 274.,
        EditorKind::Hotkey => 398.,
        EditorKind::Action => 298.,
        EditorKind::Multi => 530.,
    }
}

/// The side of the frame around the picked object and the width of its button.
const OBJECT_FRAME: f32 = 86.;

fn title(kind: EditorKind, slot: usize) -> String {
    let button = format!("{}.{:02}", slot / ROW_SLOTS + 1, slot % ROW_SLOTS + 1);
    match kind {
        EditorKind::Multi => format!("Assign Multi-Action to Action Button {button}"),
        EditorKind::Spell => format!("Assign Spell to Action Button {button}"),
        EditorKind::Object => format!("Assign Object to Action Button {button}"),
        EditorKind::Text => format!("Assign Text to Action Button {button}"),
        EditorKind::Hotkey => format!("Edit Hotkey for \"Action Button {button}\""),
        EditorKind::Passive => format!("Assign Passive to Action Button {button}"),
        EditorKind::Action => format!("Assign Action to Action Button {button}"),
    }
}

/// A column inside the window that only the given windows show.
pub(super) fn section(
    commands: &mut Commands,
    panel: Entity,
    kinds: &'static [EditorKind],
) -> Entity {
    let section = commands
        .spawn((
            ShownFor(kinds),
            sheet::styled(
                "action_editor.section",
                Node {
                    width: percent(100.),
                    flex_direction: FlexDirection::Column,
                    flex_shrink: 0.,
                    display: Display::None,
                    ..default()
                },
            ),
        ))
        .id();
    commands.entity(panel).add_child(section);
    section
}

/// The line over the last row and that row, whose buttons stand at the right.
pub(super) fn spawn_footer(commands: &mut Commands, panel: Entity, skins: &Skins) -> Entity {
    let line = commands
        .spawn((
            source::frame(skins.inset.clone(), [1.; 4]),
            sheet::styled(
                "action_editor.separator",
                Node {
                    width: percent(100.),
                    flex_shrink: 0.,
                    ..default()
                },
            ),
        ))
        .id();
    let footer = commands
        .spawn(sheet::styled(
            "action_editor.footer",
            Node {
                width: percent(100.),
                justify_content: JustifyContent::FlexEnd,
                flex_shrink: 0.,
                ..default()
            },
        ))
        .id();
    commands.entity(panel).add_children(&[line, footer]);
    footer
}

/// 43 x 20, or as wide as a longer translated word needs.
pub(super) fn footer_button() -> impl Bundle {
    sheet::styled(
        "action_editor.footer_button",
        Node {
            flex_shrink: 0.,
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            ..default()
        },
    )
}

fn row(
    commands: &mut Commands,
    parent: Entity,
    skins: &Skins,
    caption: &str,
    radio: bool,
) -> Entity {
    let row = commands
        .spawn(source::button_width(skins.buttons.clone(), percent(100.)))
        .try_insert(if radio {
            sheet::layout(
                "action_editor.radio",
                Node {
                    width: percent(100.),
                    align_items: AlignItems::Center,
                    flex_shrink: 0.,
                    ..default()
                },
            )
        } else {
            sheet::layout(
                "action_editor.check",
                Node {
                    width: percent(100.),
                    ..source::checkbox_row(true)
                },
            )
        })
        .id();
    // A choice has no button around it; the check box stands in a sunk frame.
    if radio {
        commands
            .entity(row)
            .remove::<(source::Frame, ImageNode)>()
            .try_insert(Name::new("action_editor.radio"));
    } else {
        commands
            .entity(row)
            .remove::<source::ButtonImages>()
            .try_insert((
                Name::new("action_editor.check"),
                source::frame(skins.inset.clone(), [1.; 4]),
            ));
    }
    let mark = commands
        .spawn((
            source::checkbox_indicator(skins.unchecked.clone()),
            Mark(row),
        ))
        .id();
    let text = commands
        .spawn(source::button_caption(caption, skins.font.clone()))
        .id();
    if radio {
        commands
            .entity(mark)
            .try_insert(crate::bevy_shell::local_art::controls::RadioMark);
    }
    commands.entity(row).add_children(&[mark, text]);
    commands.entity(parent).add_child(row);
    row
}

pub(super) fn spawn_preview(commands: &mut Commands, panel: Entity, skins: &Skins) {
    let section = section(commands, panel, &[EditorKind::Spell, EditorKind::Hotkey]);
    commands.entity(section).try_insert(sheet::styled(
        "action_editor.object_row",
        Node {
            width: percent(100.),
            align_items: AlignItems::Center,
            flex_shrink: 0.,
            display: Display::None,
            ..default()
        },
    ));
    let picture = preview(commands);
    let text = preview_text(commands, skins);
    commands.entity(section).add_children(&[picture, text]);
}

fn preview(commands: &mut Commands) -> Entity {
    commands
        .spawn((
            Preview,
            ImageNode {
                color: Color::NONE,
                ..default()
            },
            sheet::styled(
                "action_editor.preview",
                Node {
                    flex_shrink: 0.,
                    ..default()
                },
            ),
            Pickable::IGNORE,
        ))
        .id()
}

fn preview_text(commands: &mut Commands, skins: &Skins) -> Entity {
    commands
        .spawn((
            PreviewText,
            source::text("", source::font(skins.font.clone(), false)),
        ))
        .try_insert(TextLayout::default())
        .id()
}

/// The object in a frame of 86 pixels with its button below, and the choices at the right.
fn spawn_object(commands: &mut Commands, panel: Entity, skins: &Skins) -> Entity {
    let part = section(commands, panel, &[EditorKind::Object]);
    let columns = commands
        .spawn(sheet::styled("action_editor.columns", Node::default()))
        .id();
    let left = commands
        .spawn(sheet::styled(
            "action_editor.object",
            Node {
                width: px(OBJECT_FRAME),
                flex_direction: FlexDirection::Column,
                flex_shrink: 0.,
                ..default()
            },
        ))
        .id();
    let frame = commands
        .spawn((
            source::frame(skins.inset.clone(), [1.; 4]),
            sheet::styled(
                "action_editor.object_frame",
                Node {
                    width: px(OBJECT_FRAME),
                    height: px(OBJECT_FRAME),
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Center,
                    ..default()
                },
            ),
        ))
        .id();
    let picture = preview(commands);
    commands.entity(frame).add_child(picture);
    let select = commands
        .spawn((
            source::button(skins.buttons.clone(), OBJECT_FRAME),
            Edit::SelectObject,
        ))
        .observe(activate)
        .id();
    let caption = commands
        .spawn(source::button_caption("Select Object", skins.font.clone()))
        .id();
    commands.entity(select).add_child(caption);
    commands.entity(left).add_children(&[frame, select]);
    let choices = commands
        .spawn(sheet::styled(
            "action_editor.choices",
            Node {
                flex_direction: FlexDirection::Column,
                flex_grow: 1.,
                ..default()
            },
        ))
        .id();
    commands.entity(columns).add_children(&[left, choices]);
    let name = preview_text(commands, skins);
    commands.entity(part).add_children(&[columns, name]);
    choices
}

pub(super) fn spawn_rows(commands: &mut Commands, panel: Entity, skins: &Skins) {
    let objects = spawn_object(commands, panel, skins);
    for (mode, caption) in OBJECT_ROWS {
        let row = row(commands, objects, skins, caption, true);
        commands
            .entity(row)
            .try_insert(ModeRow(mode))
            .observe(choose_mode);
    }
    let passives = section(commands, panel, &[EditorKind::Passive]);
    for (mode, caption) in [
        (Edit::Instinct, "Instinct"),
        (Edit::Harmony, "Harmony"),
        (Edit::Serene, "Serene"),
        (
            Edit::GiftOfLife,
            oteryn_client_ui::localization::tr("Gift of Life"),
        ),
    ] {
        let row = row(commands, passives, skins, caption, true);
        commands
            .entity(row)
            .try_insert(ModeRow(mode))
            .observe(choose_mode);
    }
    let text = section(commands, panel, &[EditorKind::Text]);
    let row = row(commands, text, skins, "Send automatically", false);
    commands
        .entity(row)
        .try_insert(Edit::SendAutomatically)
        .observe(activate);
}

/// The buttons of every window but the multi-action one, which acts on each press.
pub fn buttons() -> [(Edit, &'static str, &'static [EditorKind]); 13] {
    use EditorKind::{Action, Hotkey, Object, Passive, Spell, Text};
    [
        (
            Edit::Special(SpecialAction::ToggleChat),
            SpecialAction::ToggleChat.label(),
            &[Action],
        ),
        (
            Edit::Special(SpecialAction::AttackNext),
            SpecialAction::AttackNext.label(),
            &[Action],
        ),
        (
            Edit::Special(SpecialAction::AttackPrevious),
            SpecialAction::AttackPrevious.label(),
            &[Action],
        ),
        (
            Edit::Special(SpecialAction::ToggleChase),
            SpecialAction::ToggleChase.label(),
            &[Action],
        ),
        (Edit::RemoveMulti(0), "Remove I", &[EditorKind::Multi]),
        (Edit::RemoveMulti(1), "Remove II", &[EditorKind::Multi]),
        (Edit::RemoveMulti(2), "Remove III", &[EditorKind::Multi]),
        (Edit::Key, "Ok", &[Hotkey]),
        (Edit::ClearKey, "Clear", &[Hotkey]),
        (Edit::Ok, "Ok", &[Spell, Object, Text, Passive]),
        (Edit::Apply, "Apply", &[Spell, Object, Text, Passive]),
        (Edit::Multi, "Multiaction", &[EditorKind::Multi]),
        (Edit::Clear, "Clear", &[EditorKind::Multi]),
    ]
}

fn choose_mode(
    event: On<Activate>,
    guard: ModalGuard,
    rows: Query<&ModeRow>,
    owner: NonSend<HostOwner>,
    mut state: ResMut<EditorState>,
) {
    let Ok(row) = rows.get(event.entity) else {
        return;
    };
    if guard.allows(event.entity)
        && !owner.modal_active()
        && state
            .selected
            .is_some_and(|(_, generation)| generation == owner.generation())
        && row_enabled(&owner, &state, row.0)
    {
        state.mode = Some(row.0);
    }
}

/// OTClient's `assignItem`: the item type decides which radio rows can be chosen. Without the
/// item's type (its assets are missing) only the server's equipment list decides.
fn row_enabled(owner: &HostOwner, state: &EditorState, mode: Edit) -> bool {
    use oteryn_client_ui::world_interaction::menu::Action;
    if state.kind != EditorKind::Object {
        return true;
    }
    let (Some(play), Some(item)) = (&owner.play, &state.object) else {
        return false;
    };
    let scene = play.view.scene();
    let kind = scene.smart_item_action(item.appearance_id);
    let known = scene.container_flag(item.appearance_id).is_some();
    let equipment = play
        .link
        .hotkey_equip_panel()
        .items
        .contains(&item.item_definition_ref.get());
    match mode {
        Edit::Equip => equipment && kind != Some(Action::Open),
        Edit::ToggleContainer => !known || kind == Some(Action::Open),
        Edit::Use => !known || matches!(kind, Some(Action::Open | Action::Use)),
        _ => !known || kind == Some(Action::UseWith),
    }
}

/// The mode the slot already has for this object.
fn saved_mode(owner: &HostOwner, state: &EditorState) -> Option<Edit> {
    let (slot, _) = state.selected?;
    let object = state.object.as_ref()?.item_definition_ref;
    match owner.settings.preferences.bar_actions.0.get(&slot)? {
        BarAction::Use {
            definition, mode, ..
        } if *definition == object => Some(match mode {
            ItemUseMode::SelfActor => Edit::SelfActor,
            ItemUseMode::Target => Edit::Target,
            ItemUseMode::Cursor => Edit::Cursor,
            ItemUseMode::CursorPosition => Edit::CursorPosition,
            ItemUseMode::Use => Edit::Use,
        }),
        BarAction::Equip { definition, .. } if *definition == object => Some(Edit::Equip),
        BarAction::ToggleContainer { definition } if *definition == object => {
            Some(Edit::ToggleContainer)
        }
        _ => None,
    }
}

/// The first choice of a window: the slot's own one, else equipment is equipped and everything
/// else takes the first row its type allows (on yourself for a potion or rune, use for food).
fn default_mode(owner: &HostOwner, state: &EditorState) -> Option<Edit> {
    if state.kind == EditorKind::Passive {
        let (slot, _) = state.selected?;
        return Some(match owner.settings.preferences.bar_actions.0.get(&slot) {
            Some(BarAction::Passive { ability }) => match ability {
                PassiveAbility::Harmony => Edit::Harmony,
                PassiveAbility::Serene => Edit::Serene,
                PassiveAbility::GiftOfLife => Edit::GiftOfLife,
                PassiveAbility::BattleInstinct | PassiveAbility::Unknown => Edit::Instinct,
            },
            _ => Edit::Instinct,
        });
    }
    let enabled = |mode: &Edit| row_enabled(owner, state, *mode);
    saved_mode(owner, state)
        .filter(enabled)
        .or_else(|| Some(Edit::Equip).filter(enabled))
        .or_else(|| OBJECT_ROWS.iter().map(|(mode, _)| *mode).find(enabled))
}

/// What "Ok" and "Apply" save in the open window.
pub(super) fn staged(state: &EditorState) -> Option<Edit> {
    match state.kind {
        EditorKind::Object | EditorKind::Passive => state.mode,
        EditorKind::Text if state.send => Some(Edit::Text),
        EditorKind::Text => Some(Edit::InsertText),
        _ => None,
    }
}

/// A saved object the player does not carry now, so only its number is known.
fn unseen(definition: std::num::NonZeroU32) -> ItemEntry {
    ItemEntry {
        appearance_id: 0,
        handle: std::num::NonZeroU64::MIN,
        item_definition_ref: definition,
        count: std::num::NonZeroU32::MIN,
        sub_type: 0,
    }
}

/// Fills the window for a newly opened slot.
pub(super) fn begin(owner: &HostOwner, state: &mut EditorState, slot: usize) {
    let saved = owner.settings.preferences.bar_actions.0.get(&slot);
    match state.kind {
        // A new text is said at once only when the player ticks the box.
        EditorKind::Text => {
            state.send = matches!(
                saved,
                Some(BarAction::Text {
                    send_automatically: true,
                    ..
                })
            );
        }
        EditorKind::Object if state.object.is_none() => {
            let shown = owner.play.as_ref().and_then(|play| {
                play.link
                    .slot_items()
                    .into_iter()
                    .find_map(|(index, item)| (index == slot).then_some(item))
            });
            let definition = match saved {
                Some(
                    BarAction::Use { definition, .. }
                    | BarAction::Equip { definition, .. }
                    | BarAction::ToggleContainer { definition },
                ) => Some(*definition),
                _ => None,
            };
            state.object = shown.or_else(|| definition.map(unseen));
            state.picking = state.object.is_none();
        }
        _ => {}
    }
}

// The windows share one root, so one system projects their disjoint parts.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    assets: Res<AssetServer>,
    mut state: ResMut<EditorState>,
    mut sections: Query<(&ShownFor, &mut Node), Without<Panel>>,
    mut panels: Query<&mut Node, With<Panel>>,
    titles: Query<&Children, With<Title>>,
    mut texts: Query<&mut Text>,
    preview_texts: Query<Entity, With<PreviewText>>,
    mut previews: Query<
        (Entity, &mut ImageNode, Option<&ItemIcon>),
        (With<Preview>, Without<Mark>),
    >,
    mut marks: Query<(&Mark, &mut ImageNode), Without<Preview>>,
    rows: Query<(Entity, &ModeRow, Has<InteractionDisabled>)>,
    buttons: Query<(Entity, &Edit, Has<InteractionDisabled>)>,
    fields: Query<(&Field, &EditableText)>,
    mut drawn_spell: Local<Option<u8>>,
) {
    let Some((slot, _)) = state.selected else {
        return;
    };
    let wide = px(width(state.kind));
    for mut node in &mut panels {
        if node.width != wide {
            node.width = wide;
        }
    }
    for (shown, mut node) in &mut sections {
        let display = if shown.0.contains(&state.kind) {
            Display::Flex
        } else {
            Display::None
        };
        if node.display != display {
            node.display = display;
        }
    }
    if matches!(state.kind, EditorKind::Object | EditorKind::Passive)
        && !state
            .mode
            .is_some_and(|mode| row_enabled(&owner, &state, mode))
    {
        let mode = default_mode(&owner, &state);
        if state.mode != mode {
            state.mode = mode;
        }
    }
    let mut write = |entity: Entity, value: String| {
        if let Ok(mut text) = texts.get_mut(entity)
            && text.0 != value
        {
            text.0 = value;
        }
    };
    for children in &titles {
        for child in children.iter() {
            write(child, title(state.kind, slot));
        }
    }
    let words = match state.kind {
        EditorKind::Spell => state.spell.as_ref().map_or_else(
            || "No spell selected".to_owned(),
            |spell| format!("{}\n{}", spell.name, spell.words),
        ),
        EditorKind::Object => state.object.map_or_else(String::new, |item| {
            objects::label(item.item_definition_ref, item.sub_type)
        }),
        EditorKind::Hotkey => {
            let chat_on = owner
                .play
                .as_ref()
                .is_some_and(|play| play.link.preference_chat_open());
            format!(
                "Mode: \"Chat {}\"\nPress the new key.",
                if chat_on { "On" } else { "Off" }
            )
        }
        _ => String::new(),
    };
    for entity in &preview_texts {
        write(entity, words.clone());
    }
    let object = state.object.filter(|_| state.kind == EditorKind::Object);
    let spell = state
        .spell
        .as_ref()
        .filter(|_| state.kind == EditorKind::Spell)
        .and_then(|spell| spell.cell);
    for (entity, mut image, icon) in &mut previews {
        if icon.map(|icon| icon.0) != object {
            if let Some(item) = object {
                commands.entity(entity).try_insert(ItemIcon(item));
            } else {
                commands
                    .entity(entity)
                    .remove::<(
                        ItemIcon,
                        crate::bevy_shell::game_ui::projection::RenderedItem,
                    )>()
                    .despawn_children();
            }
        }
        if *drawn_spell != spell {
            *image = spell.map_or_else(
                || ImageNode {
                    color: Color::NONE,
                    ..default()
                },
                |cell| spell_art::image(&assets, cell),
            );
        }
    }
    *drawn_spell = spell;
    for (entity, row, disabled) in &rows {
        set_disabled(
            &mut commands,
            entity,
            disabled,
            !row_enabled(&owner, &state, row.0),
        );
    }
    let empty = |index: usize| {
        fields
            .iter()
            .find(|(field, _)| field.0 == index)
            .is_none_or(|(_, text)| text.value().to_string().trim().is_empty())
    };
    let nothing = match state.kind {
        EditorKind::Spell => state.spell.is_none(),
        EditorKind::Text => empty(2),
        EditorKind::Object => state.object.is_none() || state.mode.is_none(),
        _ => false,
    };
    for (entity, edit, disabled) in &buttons {
        let off = match edit {
            Edit::Ok | Edit::Apply => nothing,
            Edit::Key => state.key_blocked,
            Edit::RemoveMulti(index) => state
                .multi
                .as_ref()
                .is_none_or(|draft| draft.len() <= *index),
            _ => continue,
        };
        set_disabled(&mut commands, entity, disabled, off);
    }
    for (mark, mut image) in &mut marks {
        let on = match (rows.get(mark.0), buttons.get(mark.0)) {
            (Ok((_, row, _)), _) => state.mode == Some(row.0),
            (_, Ok((_, Edit::SendAutomatically, _))) => state.send,
            _ => continue,
        };
        let next = if on { &skins.checked } else { &skins.unchecked };
        if image.image != *next {
            image.image = next.clone();
        }
    }
}

fn set_disabled(commands: &mut Commands, entity: Entity, disabled: bool, wanted: bool) {
    if wanted && !disabled {
        commands.entity(entity).try_insert(InteractionDisabled);
    } else if !wanted && disabled {
        commands.entity(entity).remove::<InteractionDisabled>();
    }
}

/// Enter saves the object, passive and hotkey windows (`ui.onEnter`); in the spell and text
/// windows it belongs to the text fields.
pub(super) fn enter(
    mut commands: Commands,
    guard: ModalGuard,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    state: Res<EditorState>,
    focus: Res<InputFocus>,
    buttons: Query<(Entity, &Edit, Has<InteractionDisabled>)>,
) {
    let wanted = match state.kind {
        EditorKind::Object | EditorKind::Passive => Edit::Ok,
        EditorKind::Hotkey => Edit::Key,
        _ => return,
    };
    // The window has to be up already: the Enter that opened it is not its own.
    if !state.active()
        || state.rendered != state.selected
        || state.picking
        || !keys.is_some_and(|keys| {
            keys.just_pressed(KeyCode::Enter) || keys.just_pressed(KeyCode::NumpadEnter)
        })
        || focus.get().is_some_and(|focused| buttons.contains(focused))
    {
        return;
    }
    if let Some((entity, _, false)) = buttons.iter().find(|(_, edit, _)| **edit == wanted)
        && guard.allows(entity)
    {
        commands.trigger(Activate { entity });
    }
}
