//! Assignment edits call the retained local owners; no native platform dialog is opened.
use super::*;
use crate::bevy_shell::ui::sheet;
use crate::bevy_shell::{game_ui::modal::ModalGuard, pending_text::editing};
use crate::play::feature_local_spell_action_bar::view::SlotSnapshot;
use crate::play::{BarAction, ItemUseMode, PassiveAbility};
use bevy::{
    input_focus::{
        FocusCause, InputFocus,
        tab_navigation::{TabGroup, TabIndex},
    },
    text::{EditableText, TextCursorStyle},
    ui_widgets::TextInput,
};

pub mod assign;
pub mod capture;
pub mod catalog;
pub mod kinds;
pub mod multi_slots;
mod objects;
mod picker;
use assign::{REFUSED, SAVED, add_to_multi, apply, toggle_multi};
#[cfg(any(test, feature = "test-support"))]
pub use kinds::Panel;
use kinds::{EditorKind, ShownFor, section};

const FIELDS: usize = catalog::PARAMETER_FIELD + 1;

#[derive(Resource, Default)]
pub struct EditorState {
    pub selected: Option<(usize, u64)>,
    rendered: Option<(usize, u64)>,
    /// Which of the small assignment windows is open.
    pub kind: EditorKind,
    pub message: String,
    page: usize,
    catalog_key: Option<catalog::Key>,
    pub pending: Option<Pending>,
    /// The multiaction being composed: spells and objects collect here until it is saved.
    pub multi: Option<Vec<BarAction>>,
    /// The button that filled each place of the multiaction; it becomes empty once its actions are
    /// saved there. A place behind the end of this list was filled by no button.
    taken: Vec<Option<usize>>,
    /// The place of the multiaction that the player drags.
    held: Option<usize>,
    /// The spell picked in the spell window.
    pub spell: Option<catalog::Picked>,
    /// The radio choice of the object or passive window.
    pub mode: Option<Edit>,
    /// The text window's "Send automatically" box.
    pub send: bool,
    /// The object shown in the object window.
    pub object: Option<oteryn_session::ItemEntry>,
    /// The pressed key belongs to the client itself and cannot be taken.
    key_blocked: bool,
    /// The crosshair is out and the next click chooses an object.
    pub picking: bool,
}
impl EditorState {
    pub fn active(&self) -> bool {
        self.selected.is_some()
    }
    /// Whether the window that collects a multiaction is open.
    pub(super) fn composing(&self) -> bool {
        self.active() && self.kind == EditorKind::Multi && self.multi.is_some()
    }
    pub fn open(&mut self, slot: usize, generation: u64) {
        *self = Self {
            selected: Some((slot, generation)),
            ..Self::default()
        };
    }
    fn open_kind(&mut self, slot: usize, generation: u64, kind: EditorKind) {
        self.open(slot, generation);
        self.kind = kind;
    }
    /// "Assign Spell" and "Edit Spell".
    pub(super) fn open_spell(&mut self, slot: usize, generation: u64) {
        self.open_kind(slot, generation, EditorKind::Spell);
    }
    /// "Edit Object", or "Assign Object" for a slot without one: that starts the crosshair.
    pub(super) fn open_object(&mut self, slot: usize, generation: u64) {
        self.open_kind(slot, generation, EditorKind::Object);
    }
    /// The object window with an object the player dropped on the slot.
    pub(super) fn open_dropped(
        &mut self,
        slot: usize,
        generation: u64,
        item: oteryn_session::ItemEntry,
    ) {
        self.open_object(slot, generation);
        self.object = Some(item);
    }
    /// "Assign Text" and "Edit Text".
    pub fn open_text(&mut self, slot: usize, generation: u64) {
        self.open_kind(slot, generation, EditorKind::Text);
    }
    /// "Assign Hotkey" and "Edit Hotkey".
    pub fn open_hotkey(&mut self, slot: usize, generation: u64) {
        self.open_kind(slot, generation, EditorKind::Hotkey);
    }
    /// "Assign Passive Ability".
    pub fn open_passive(&mut self, slot: usize, generation: u64) {
        self.open_kind(slot, generation, EditorKind::Passive);
    }
    /// "Assign Action": the client's own actions, such as attack next.
    pub(super) fn open_action(&mut self, slot: usize, generation: u64) {
        self.open_kind(slot, generation, EditorKind::Action);
    }
    /// "Assign Multi-Action", with the actions the slot already has; a single one becomes the first.
    pub(super) fn open_multi(&mut self, slot: usize, generation: u64, saved: Option<&BarAction>) {
        self.open(slot, generation);
        let actions = multi_slots::parts(saved);
        self.message = assign::multi_message(&actions);
        self.multi = Some(actions);
    }
    pub fn close(&mut self) {
        self.selected = None;
        self.pending = None;
        self.picking = false;
    }
}
#[derive(Component)]
pub struct EditorRoot;
#[derive(Component)]
pub struct Field(pub usize);
#[derive(Component)]
pub struct Description;
#[derive(Component)]
pub struct Feedback;
#[derive(Component, Clone, Copy, PartialEq, Eq)]
pub enum Edit {
    /// Saves the window's choice and closes the window.
    Ok,
    /// Saves the window's choice and leaves the window open.
    Apply,
    SendAutomatically,
    SelectObject,
    RemoveMulti(usize),
    ClearKey,
    PreviousSpells,
    NextSpells,
    Text,
    InsertText,
    Equip,
    ToggleContainer,
    Use,
    CursorPosition,
    SelfActor,
    Target,
    Cursor,
    Special(crate::play::SpecialAction),
    Instinct,
    Harmony,
    Serene,
    GiftOfLife,
    AimTarget,
    AimFacing,
    AimCursor,
    AimSelfOrigin,
    Multi,
    Key,
    Clear,
    Close,
}

pub struct Pending {
    pub selected: (usize, u64),
    anchor: Entity,
    pub action: Edit,
    fields: Vec<(Entity, usize)>,
    assignment: SlotSnapshot,
}

/// The windows with their measured widths; the parts of each are in `kinds`.
pub fn setup(mut commands: Commands, skins: Res<Skins>) {
    let root = commands
        .spawn((
            EditorRoot,
            super::super::GameModal,
            GlobalZIndex(120),
            sheet::styled(
                "action_editor.overlay",
                Node {
                    position_type: PositionType::Absolute,
                    width: percent(100.),
                    height: percent(100.),
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    display: Display::None,
                    ..default()
                },
            ),
            BackgroundColor(multi_slots::SCRIM),
        ))
        .id();
    let panel = commands
        .spawn((
            crate::bevy_shell::game_ui::dialog::dialog_frame(skins.frame.clone()),
            TabGroup {
                order: 5,
                modal: true,
            },
            bevy::ui_widgets::ScrollArea,
            kinds::Panel,
            // The window goes aside when it lies over the buttons the player wants to drag.
            crate::bevy_shell::window_drag::DraggableDialog,
            sheet::styled(
                "action_editor.multi",
                Node {
                    width: px(kinds::width(EditorKind::Multi)),
                    max_width: percent(98.),
                    max_height: percent(98.),
                    flex_direction: FlexDirection::Column,
                    overflow: Overflow::scroll_y(),
                    ..default()
                },
            ),
        ))
        .id();
    commands.entity(root).add_child(panel);
    let title = source::dialog_caption(
        &mut commands,
        panel,
        "Assign Multi-Action",
        skins.font.clone(),
    );
    commands.entity(title).try_insert(kinds::Title);
    kinds::spawn_preview(&mut commands, panel, &skins);
    let overview = section(&mut commands, panel, &[EditorKind::Multi]);
    let description = commands
        .spawn((
            Description,
            source::text("", source::font(skins.font.clone(), false)),
        ))
        .try_insert(TextLayout::default())
        .id();
    commands.entity(overview).add_child(description);
    multi_slots::spawn(&mut commands, overview, &skins);
    // Field order is their index: search, object, text, chord, subtype, tier.
    const FIELD_ROWS: [(&str, &[EditorKind]); 6] = [
        ("Type to search", &[EditorKind::Multi, EditorKind::Spell]),
        (
            "Objects carried (choose one, then an object action)",
            &[EditorKind::Multi],
        ),
        ("Text:", &[EditorKind::Multi, EditorKind::Text]),
        ("Keyboard chord", &[EditorKind::Hotkey]),
        (
            "Item subtype (blank: any)",
            &[EditorKind::Multi, EditorKind::Object],
        ),
        (
            "Equip upgrade tier (0–10 on tiered worlds, otherwise blank)",
            &[EditorKind::Multi, EditorKind::Object],
        ),
    ];
    for (index, (caption, kinds)) in FIELD_ROWS.into_iter().enumerate() {
        let part = section(&mut commands, panel, kinds);
        let label = commands
            .spawn(source::text(
                caption,
                source::font(skins.font.clone(), false),
            ))
            .id();
        let frame = commands
            .spawn((
                source::frame(skins.inset.clone(), [1.; 4]),
                sheet::styled(
                    "action_editor.field",
                    Node {
                        width: percent(100.),
                        display: if index == 1 {
                            Display::None
                        } else {
                            Display::Flex
                        },
                        ..default()
                    },
                ),
            ))
            .id();
        let field = commands
            .spawn((
                Field(index),
                TextInput,
                EditableText {
                    max_characters: Some(if index == 2 { 1020 } else { 64 }),
                    ..default()
                },
                source::font(skins.font.clone(), false),
                TextColor(source::TEXT_COLOR),
                TextLayout::no_wrap(),
                TextCursorStyle::default(),
                TabIndex(index as i32),
                sheet::styled(
                    "action_editor.input",
                    Node {
                        width: percent(100.),
                        ..default()
                    },
                ),
            ))
            .id();
        if index == 3 {
            // The window reads the keys itself; nobody types into its display.
            commands
                .entity(field)
                .try_insert(Pickable::IGNORE)
                .remove::<TabIndex>();
        }
        commands.entity(frame).add_child(field);
        commands.entity(part).add_children(&[label, frame]);
        if index == 0 {
            catalog::spawn_parameter_field(&mut commands, part, &skins);
            let choices = commands
                .spawn((
                    catalog::CatalogRoot,
                    sheet::styled(
                        "action_editor.spells",
                        Node {
                            width: percent(100.),
                            height: px(92.),
                            min_height: px(92.),
                            flex_wrap: FlexWrap::Wrap,
                            overflow: Overflow::scroll_y(),
                            ..default()
                        },
                    ),
                    bevy::ui_widgets::ScrollArea,
                ))
                .id();
            commands.entity(part).add_child(choices);
        }
        if index == 1 {
            let objects = commands
                .spawn((
                    objects::ObjectsRoot,
                    sheet::styled(
                        "action_editor.objects",
                        Node {
                            width: percent(100.),
                            flex_wrap: FlexWrap::Wrap,
                            overflow: Overflow::scroll_y(),
                            ..default()
                        },
                    ),
                    bevy::ui_widgets::ScrollArea,
                ))
                .id();
            commands.entity(part).add_child(objects);
        }
    }
    kinds::spawn_rows(&mut commands, panel, &skins);
    let actions = section(
        &mut commands,
        panel,
        &[EditorKind::Multi, EditorKind::Spell, EditorKind::Action],
    );
    commands.entity(actions).try_insert(sheet::styled(
        "action_editor.buttons",
        Node {
            flex_wrap: FlexWrap::Wrap,
            flex_shrink: 0.,
            ..default()
        },
    ));
    let footer = kinds::spawn_footer(&mut commands, panel, &skins);
    const MULTI: &[EditorKind] = &[EditorKind::Multi];
    const SPELLS: &[EditorKind] = &[EditorKind::Multi, EditorKind::Spell];
    let shared = [
        (Edit::PreviousSpells, "Previous spells", MULTI),
        (Edit::NextSpells, "Next spells", MULTI),
        (Edit::Equip, "Equip", MULTI),
        (Edit::Use, "Use item", MULTI),
        (Edit::CursorPosition, "Use at cursor position", MULTI),
        (Edit::SelfActor, "Use on self", MULTI),
        (Edit::Target, "Use on target", MULTI),
        (Edit::Cursor, "Use with crosshair", MULTI),
        (Edit::Text, tr!("Send text"), MULTI),
        (Edit::InsertText, tr!("Insert text into chat"), MULTI),
        (Edit::AimTarget, "Towards target", SPELLS),
        (Edit::AimFacing, "Facing", SPELLS),
        (Edit::AimCursor, "Towards cursor", SPELLS),
        (
            Edit::AimSelfOrigin,
            crate::play::SpellAim::SelfOrigin.option().label(),
            SPELLS,
        ),
    ];
    let close: [(Edit, &str, &'static [EditorKind]); 2] = [
        (
            Edit::Close,
            "Close",
            &[EditorKind::Multi, EditorKind::Action],
        ),
        (
            Edit::Close,
            "Cancel",
            &[
                EditorKind::Spell,
                EditorKind::Object,
                EditorKind::Text,
                EditorKind::Hotkey,
                EditorKind::Passive,
            ],
        ),
    ];
    for (action, caption, kinds) in shared.into_iter().chain(kinds::buttons()).chain(close) {
        let button = commands
            .spawn((
                source::button(skins.buttons.clone(), 90.),
                action,
                ShownFor(kinds),
            ))
            .observe(activate)
            .id();
        let caption = commands
            .spawn(source::button_caption(caption, skins.font.clone()))
            .id();
        commands.entity(button).add_child(caption);
        let ends = matches!(
            action,
            Edit::Ok | Edit::Apply | Edit::Key | Edit::ClearKey | Edit::Close
        );
        if ends {
            commands.entity(button).try_insert(kinds::footer_button());
        }
        commands
            .entity(if ends { footer } else { actions })
            .add_child(button);
    }
    let feedback = commands
        .spawn((
            Feedback,
            source::text("", source::font(skins.font.clone(), false)),
        ))
        .try_insert(TextLayout::default())
        .id();
    commands.entity(panel).add_child(feedback);
}

pub fn slot_binding(slot: usize) -> Option<crate::play::PreferenceBinding> {
    let id = format!("local-spell-action-bar-spell-{}", slot + 1);
    crate::play::preference_bindings()
        .ok()?
        .into_iter()
        .find(|binding| binding.id == id)
}

pub(super) fn slot_chord<'a>(
    prefs: &'a crate::play::ReferencePreferences,
    binding: &'a crate::play::PreferenceBinding,
    slot: usize,
    chat_on: bool,
) -> &'a str {
    if binding.is_extra_action_bar_slot() {
        return prefs.binding_chord(binding);
    }
    if let Some(chord) = prefs.legacy_action_chord(slot, chat_on) {
        return chord;
    }
    prefs
        .binding_maps(chat_on)
        .ok()
        .and_then(|(primary, _)| primary.get(binding.id))
        .map_or(binding.default_chord, String::as_str)
}

fn activate(
    event: On<Activate>,
    guard: ModalGuard,
    edits: Query<&Edit>,
    fields: Query<(Entity, &Field, &EditableText)>,
    mut owner: NonSendMut<HostOwner>,
    mut state: ResMut<EditorState>,
    mut focus: ResMut<InputFocus>,
) {
    if !guard.allows(event.entity) {
        return;
    }
    let Ok(action) = edits.get(event.entity) else {
        return;
    };
    let Some((slot, generation)) = state.selected else {
        return;
    };
    if owner.modal_active() || generation != owner.generation() {
        return;
    }
    if matches!(action, Edit::Close) {
        state.close();
        focus.clear();
        return;
    }
    let Some(play) = &owner.play else {
        return;
    };
    match action {
        Edit::PreviousSpells => {
            state.page = state.page.saturating_sub(1);
            return;
        }
        Edit::NextSpells => {
            state.page = state.page.saturating_add(1);
            return;
        }
        Edit::Multi => {
            state.pending = None;
            let saved = owner.settings.preferences.bar_actions.0.get(&slot);
            let moved = state.multi.clone().unwrap_or_default();
            let message = toggle_multi(&play.link, slot, saved, &mut state.multi);
            state.message = message;
            // The window closes once the actions are saved, as OTClient's does.
            if state.multi.is_none() {
                multi_slots::clear_sources(&owner, &state.taken, &moved);
                state.close();
                focus.clear();
            }
            return;
        }
        Edit::RemoveMulti(index) => {
            state.pending = None;
            if let Some(draft) = &mut state.multi
                && *index < draft.len()
            {
                draft.remove(*index);
                let message = assign::multi_message(draft);
                state.message = message;
                if *index < state.taken.len() {
                    state.taken.remove(*index);
                }
            }
            return;
        }
        Edit::SendAutomatically => {
            state.send = !state.send;
            return;
        }
        Edit::SelectObject => {
            state.pending = None;
            state.picking = true;
            return;
        }
        Edit::AimTarget | Edit::AimFacing | Edit::AimCursor | Edit::AimSelfOrigin
            if state.kind == EditorKind::Spell =>
        {
            if let (Some(spell), Some(aim)) = (&mut state.spell, assign::aim(*action)) {
                spell.aim = aim;
            }
            return;
        }
        _ => {}
    }
    state.pending = None;
    if fields.iter().any(|(_, _, text)| editing(text)) {
        let Some(assignment) = play.link.slot_snapshot(slot) else {
            return;
        };
        state.pending = Some(Pending {
            selected: (slot, generation),
            anchor: event.entity,
            action: *action,
            fields: fields
                .iter()
                .map(|(entity, field, _)| (entity, field.0))
                .collect(),
            assignment,
        });
        return;
    }
    let mut values: [String; FIELDS] = Default::default();
    for (_, field, text) in &fields {
        if let Some(value) = values.get_mut(field.0) {
            *value = text.value().to_string();
        }
    }
    commit(&mut owner, &mut state, slot, *action, &values);
    if !state.active() {
        focus.clear();
    }
}

/// Runs a button that saves; "Ok" and the buttons that are a whole choice also close the window.
fn commit(
    owner: &mut HostOwner,
    state: &mut EditorState,
    slot: usize,
    action: Edit,
    values: &[String],
) {
    let message = match action {
        Edit::Ok | Edit::Apply if state.kind == EditorKind::Spell => {
            catalog::assign(owner, state, slot, values)
        }
        Edit::Ok | Edit::Apply => match kinds::staged(state) {
            Some(staged) => apply(owner, slot, staged, values, &mut None),
            None => REFUSED.into(),
        },
        _ => apply(owner, slot, action, values, &mut state.multi),
    };
    let closes = matches!(action, Edit::Ok | Edit::ClearKey | Edit::Special(_))
        || action == Edit::Key && state.kind == EditorKind::Hotkey;
    if closes && message == SAVED {
        state.close();
    }
    // "Clear" empties the places; an action added later comes from no button.
    let places = state.multi.as_ref().map_or(0, Vec::len);
    state.taken.truncate(places);
    state.message = message;
}

// Bevy injects the editor owner, disjoint widget queries and focus/input resources separately.
#[allow(clippy::too_many_arguments)]
pub fn project(
    owner: NonSend<HostOwner>,
    mut state: ResMut<EditorState>,
    mut root: Query<(Entity, &mut Node), With<EditorRoot>>,
    mut fields: Query<(Entity, &Field, &mut EditableText)>,
    mut descriptions: Query<&mut Text, (With<Description>, Without<Feedback>)>,
    mut feedback: Query<&mut Text, (With<Feedback>, Without<Description>)>,
    mut focus: ResMut<InputFocus>,
) {
    if state.active()
        && (owner.play.is_none()
            || state
                .selected
                .is_some_and(|(_, generation)| generation != owner.generation()))
    {
        state.close();
        focus.clear();
    }
    for (entity, mut node) in &mut root {
        if state.active()
            && matches!(
                state.kind,
                EditorKind::Hotkey | EditorKind::Object | EditorKind::Passive | EditorKind::Action
            )
            && state.rendered != state.selected
        {
            // Keep printable chords out of the spell search and text editors.
            focus.set(entity, FocusCause::Navigated);
        }
        let next = if state.active() {
            Display::Flex
        } else {
            Display::None
        };
        if node.display != next {
            node.display = next;
        }
    }
    if state.rendered != state.selected {
        state.pending = None;
        if let Some((slot, _)) = state.selected {
            let dropped = state.object.is_some();
            kinds::begin(&owner, &mut state, slot);
            let mut values: [String; FIELDS] = Default::default();
            if let Some(binding) = slot_binding(slot) {
                let chat_on = owner
                    .play
                    .as_ref()
                    .is_some_and(|play| play.link.preference_chat_open());
                values[3] =
                    slot_chord(&owner.settings.preferences, &binding, slot, chat_on).to_owned();
            }
            match owner.settings.preferences.bar_actions.0.get(&slot) {
                Some(BarAction::Text { text, .. }) => values[2].clone_from(text),
                Some(BarAction::Use {
                    definition,
                    sub_type,
                    ..
                }) => {
                    values[1] = definition.to_string();
                    values[4] = sub_type.map_or_else(String::new, |value| value.to_string());
                }
                Some(BarAction::Equip {
                    definition,
                    upgrade_tier,
                }) => {
                    values[1] = definition.to_string();
                    if *upgrade_tier != 0
                        || owner
                            .play
                            .as_ref()
                            .is_some_and(|play| play.link.hotkey_equip_panel().tiered)
                    {
                        values[5] = upgrade_tier.to_string();
                    }
                }
                _ => {}
            }
            if let Some(object) = state.object {
                let definition = object.item_definition_ref.to_string();
                // A dropped object replaces the saved one, with its subtype and tier.
                if values[1] != definition {
                    values[1] = definition;
                    values[4] = object.sub_type.to_string();
                    values[5] = String::new();
                } else if dropped {
                    values[4] = object.sub_type.to_string();
                    values[5] = String::new();
                }
            }
            let first = if state.kind == EditorKind::Text { 2 } else { 0 };
            let typed = matches!(
                state.kind,
                EditorKind::Multi | EditorKind::Spell | EditorKind::Text
            );
            for (entity, field, mut text) in &mut fields {
                text.pending_edits.clear();
                text.pending_paste = None;
                text.editor_mut().set_text(&values[field.0]);
                if field.0 == first && typed {
                    focus.set(entity, FocusCause::Navigated);
                }
            }
            let description = owner
                .play
                .as_ref()
                .and_then(|play| play.link.spell_slot_tooltips().get(slot).cloned())
                .unwrap_or_default();
            for mut text in &mut descriptions {
                text.0 = format!("Slot {}\n{}", slot + 1, description);
            }
        }
        state.rendered = state.selected;
    }
    for mut text in &mut feedback {
        if text.0 != state.message {
            text.0.clone_from(&state.message);
        }
    }
}

/// The crosshair's layer stands for the hidden window.
type EditorLayer = Or<(With<EditorRoot>, With<picker::Overlay>)>;

pub fn keyboard(
    guard: ModalGuard,
    roots: Query<Entity, EditorLayer>,
    owner: NonSend<HostOwner>,
    mut state: ResMut<EditorState>,
    mut focus: ResMut<InputFocus>,
    keys: Option<Res<ButtonInput<KeyCode>>>,
) {
    if state.active()
        && keys.is_some_and(|keys| keys.just_pressed(KeyCode::Escape))
        && !owner
            .play
            .as_ref()
            .is_some_and(|play| play.link.server_modal_active())
        && roots.iter().any(|entity| guard.allows(entity))
    {
        // Escape puts the crosshair away first.
        if state.picking && state.object.is_some() {
            state.picking = false;
            return;
        }
        state.close();
        focus.clear();
    }
}
fn finish(
    mut owner: NonSendMut<HostOwner>,
    guard: ModalGuard,
    mut state: ResMut<EditorState>,
    mut focus: ResMut<InputFocus>,
    fields: Query<(&Field, &EditableText)>,
    actions: Query<&Edit>,
) {
    let Some(pending) = state.pending.take() else {
        return;
    };
    if owner.modal_active()
        || owner.generation() != pending.selected.1
        || state.selected != Some(pending.selected)
        || !guard.allows(pending.anchor)
        || !actions
            .get(pending.anchor)
            .is_ok_and(|action| *action == pending.action)
    {
        return;
    }
    let Some(play) = &owner.play else {
        return;
    };
    if play.link.server_modal_active()
        || play.link.slot_snapshot(pending.selected.0).as_ref() != Some(&pending.assignment)
    {
        return;
    }
    let mut values: [String; FIELDS] = Default::default();
    let mut waiting = false;
    for &(entity, index) in &pending.fields {
        let Ok((field, text)) = fields.get(entity) else {
            return;
        };
        if field.0 != index {
            return;
        }
        waiting |= editing(text);
        if let Some(value) = values.get_mut(index) {
            *value = text.value().to_string();
        }
    }
    if waiting {
        state.pending = Some(pending);
        return;
    }
    commit(
        &mut owner,
        &mut state,
        pending.selected.0,
        pending.action,
        &values,
    );
    if !state.active() {
        focus.clear();
    }
}
pub fn install(app: &mut App) {
    app.add_systems(
        Update,
        (
            keyboard,
            kinds::enter,
            capture::capture,
            capture::mark_capture,
        )
            .chain()
            .before(project),
    );
    app.add_systems(PostUpdate, finish.after(bevy::text::EditableTextSystems));
    app.add_systems(
        Update,
        (
            catalog::project,
            objects::project,
            picker::project,
            kinds::project,
            multi_slots::open_bars,
            multi_slots::project,
        )
            .chain()
            .after(project),
    );
}
