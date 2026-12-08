//! Assignment edits call the retained local owners; no native platform dialog is opened.
use super::*;
use crate::bevy_shell::game_ui::modal::ModalGuard;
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

mod assign;
mod catalog;
mod objects;
#[cfg(test)]
use assign::REFUSED;
use assign::{add_to_multi, apply, toggle_multi};
#[cfg(test)]
mod equip_tests;
#[cfg(test)]
mod tests;

#[derive(Resource, Default)]
pub(super) struct EditorState {
    selected: Option<(usize, u64)>,
    rendered: Option<(usize, u64)>,
    message: String,
    page: usize,
    catalog_key: Option<catalog::Key>,
    pending: Option<Pending>,
    /// The multiaction being composed: spells and objects collect here until it is saved.
    multi: Option<Vec<BarAction>>,
}
impl EditorState {
    pub(super) fn active(&self) -> bool {
        self.selected.is_some()
    }
    pub(super) fn open(&mut self, slot: usize, generation: u64) {
        self.pending = None;
        self.selected = Some((slot, generation));
        self.message.clear();
        self.page = 0;
        self.catalog_key = None;
        self.multi = None;
    }
}
#[derive(Component)]
pub(super) struct EditorRoot;
#[derive(Component)]
pub(super) struct Field(usize);
#[derive(Component)]
pub(super) struct Description;
#[derive(Component)]
pub(super) struct Feedback;
#[derive(Component, Clone, Copy, PartialEq, Eq)]
enum Edit {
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

struct Pending {
    selected: (usize, u64),
    anchor: Entity,
    action: Edit,
    fields: Vec<(Entity, usize)>,
    assignment: SlotSnapshot,
}
fn editing(text: &EditableText) -> bool {
    text.pending_paste.is_some()
        || text
            .pending_edits
            .iter()
            .any(bevy::text::TextEdit::is_destructive)
}

pub(super) fn setup(mut commands: Commands, skins: Res<Skins>) {
    let root = commands
        .spawn((
            EditorRoot,
            super::super::GameModal,
            GlobalZIndex(120),
            Node {
                position_type: PositionType::Absolute,
                width: percent(100.),
                height: percent(100.),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                display: Display::None,
                ..default()
            },
            BackgroundColor(Color::srgba(0., 0., 0., 0.65)),
        ))
        .id();
    let panel = commands
        .spawn((
            source::frame(skins.frame.clone(), [4., 17., 4., 4.]),
            TabGroup {
                order: 5,
                modal: true,
            },
            bevy::ui_widgets::ScrollArea,
            Node {
                width: px(530.),
                max_width: percent(98.),
                max_height: percent(98.),
                padding: UiRect {
                    left: px(12.),
                    right: px(12.),
                    top: px(25.),
                    bottom: px(12.),
                },
                flex_direction: FlexDirection::Column,
                row_gap: px(5.),
                overflow: Overflow::scroll_y(),
                ..default()
            },
        ))
        .id();
    commands.entity(root).add_child(panel);
    source::dialog_caption(&mut commands, panel, "Assign Action", skins.font.clone());
    let description = commands
        .spawn((
            Description,
            source::text("", source::font(skins.font.clone(), false)),
        ))
        .insert(TextLayout::default())
        .id();
    commands.entity(panel).add_child(description);
    for (index, caption) in [
        "Search spells by name or words",
        "Objects carried (choose one, then an object action)",
        "Text",
        "Keyboard chord",
        "Item subtype (blank: any)",
        "Equip upgrade tier (0–10 on tiered worlds, otherwise blank)",
    ]
    .into_iter()
    .enumerate()
    {
        let label = commands
            .spawn(source::text(
                caption,
                source::font(skins.font.clone(), false),
            ))
            .id();
        let frame = commands
            .spawn((
                source::frame(skins.inset.clone(), [1.; 4]),
                Node {
                    width: percent(100.),
                    height: px(24.),
                    min_height: px(24.),
                    display: if index == 1 {
                        Display::None
                    } else {
                        Display::Flex
                    },
                    ..default()
                },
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
                Node {
                    width: percent(100.),
                    height: px(24.),
                    padding: px(4.).all(),
                    ..default()
                },
            ))
            .id();
        commands.entity(frame).add_child(field);
        commands.entity(panel).add_children(&[label, frame]);
        if index == 0 {
            catalog::spawn_parameter_field(&mut commands, panel, &skins);
            let choices = commands
                .spawn((
                    catalog::CatalogRoot,
                    Node {
                        width: percent(100.),
                        height: px(92.),
                        min_height: px(92.),
                        flex_wrap: FlexWrap::Wrap,
                        column_gap: px(3.),
                        row_gap: px(3.),
                        overflow: Overflow::scroll_y(),
                        ..default()
                    },
                    bevy::ui_widgets::ScrollArea,
                ))
                .id();
            commands.entity(panel).add_child(choices);
        }
        if index == 1 {
            let objects = commands
                .spawn((
                    objects::ObjectsRoot,
                    Node {
                        width: percent(100.),
                        max_height: px(62.),
                        flex_wrap: FlexWrap::Wrap,
                        column_gap: px(3.),
                        row_gap: px(3.),
                        overflow: Overflow::scroll_y(),
                        ..default()
                    },
                    bevy::ui_widgets::ScrollArea,
                ))
                .id();
            commands.entity(panel).add_child(objects);
        }
    }
    let actions = commands
        .spawn(Node {
            flex_wrap: FlexWrap::Wrap,
            column_gap: px(4.),
            row_gap: px(4.),
            ..default()
        })
        .id();
    for (action, caption) in [
        (Edit::PreviousSpells, "Previous spells"),
        (Edit::NextSpells, "Next spells"),
        (Edit::Text, "Send text"),
        (Edit::InsertText, "Insert text"),
        (Edit::Equip, "Equip"),
        (Edit::Use, "Use item"),
        (Edit::ToggleContainer, "Open / close container"),
        (Edit::CursorPosition, "Use position"),
        (Edit::SelfActor, "Use on self"),
        (Edit::Target, "Use on target"),
        (Edit::Cursor, "Use at cursor"),
        (Edit::Instinct, "Instinct"),
        (Edit::Harmony, "Harmony"),
        (Edit::Serene, "Serene"),
        (
            Edit::GiftOfLife,
            oteryn_client_ui::localization::tr("Gift of Life"),
        ),
        (
            Edit::Special(crate::play::SpecialAction::ToggleChat),
            crate::play::SpecialAction::ToggleChat.label(),
        ),
        (
            Edit::Special(crate::play::SpecialAction::AttackNext),
            crate::play::SpecialAction::AttackNext.label(),
        ),
        (
            Edit::Special(crate::play::SpecialAction::AttackPrevious),
            crate::play::SpecialAction::AttackPrevious.label(),
        ),
        (
            Edit::Special(crate::play::SpecialAction::ToggleChase),
            crate::play::SpecialAction::ToggleChase.label(),
        ),
        (Edit::AimTarget, "Towards target"),
        (Edit::AimFacing, "Facing"),
        (Edit::AimCursor, "Towards cursor"),
        (
            Edit::AimSelfOrigin,
            crate::play::SpellAim::SelfOrigin.option().label(),
        ),
        (Edit::Multi, "Multiaction"),
        (Edit::Key, "Bind key"),
        (Edit::Clear, "Clear"),
        (Edit::Close, "Close"),
    ] {
        let button = commands
            .spawn((source::button(skins.buttons.clone(), 90.), action))
            .observe(activate)
            .id();
        let caption = commands
            .spawn(source::button_caption(caption, skins.font.clone()))
            .id();
        commands.entity(button).add_child(caption);
        commands.entity(actions).add_child(button);
    }
    let feedback = commands
        .spawn((
            Feedback,
            source::text("", source::font(skins.font.clone(), false)),
        ))
        .insert(TextLayout::default())
        .id();
    commands.entity(panel).add_children(&[actions, feedback]);
}

fn slot_binding(slot: usize) -> Option<crate::play::PreferenceBinding> {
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
        state.selected = None;
        state.pending = None;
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
            let message = toggle_multi(&play.link, slot, saved, &mut state.multi);
            state.message = message;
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
    let mut values: [String; 6] = Default::default();
    for (_, field, text) in &fields {
        if let Some(value) = values.get_mut(field.0) {
            *value = text.value().to_string();
        }
    }
    let message = apply(&mut owner, slot, *action, &values, &mut state.multi);
    state.message = message;
}

// Bevy injects the editor owner, disjoint widget queries and focus/input resources separately.
#[allow(clippy::too_many_arguments)]
pub(super) fn project(
    owner: NonSend<HostOwner>,
    mut state: ResMut<EditorState>,
    mut root: Query<&mut Node, With<EditorRoot>>,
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
        state.selected = None;
        state.pending = None;
        focus.clear();
    }
    for mut node in &mut root {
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
            let mut values: [String; catalog::PARAMETER_FIELD + 1] = Default::default();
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
            for (entity, field, mut text) in &mut fields {
                text.pending_edits.clear();
                text.pending_paste = None;
                text.editor_mut().set_text(&values[field.0]);
                if field.0 == 0 {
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

fn keyboard(
    guard: ModalGuard,
    roots: Query<Entity, With<EditorRoot>>,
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
        state.selected = None;
        state.pending = None;
        focus.clear();
    }
}
fn finish(
    mut owner: NonSendMut<HostOwner>,
    guard: ModalGuard,
    mut state: ResMut<EditorState>,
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
    let mut values: [String; 6] = Default::default();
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
    let message = apply(
        &mut owner,
        pending.selected.0,
        pending.action,
        &values,
        &mut state.multi,
    );
    state.message = message;
}
pub(super) fn install(app: &mut App) {
    app.add_systems(Update, keyboard.before(project));
    app.add_systems(PostUpdate, finish.after(bevy::text::EditableTextSystems));
    app.add_systems(Update, catalog::project.after(project));
    app.add_systems(Update, objects::project.after(project));
}

#[cfg(test)]
mod gift_of_life_tests {
    use super::super::tests::{fixture, secondary_click, slot};
    use super::tests::{TestResult, captioned};
    use super::*;
    use crate::play::{BarDock, play_channel};

    const GIFT: &str = r#"{"kind":"Passive","ability":"GiftOfLife"}"#;

    #[test]
    fn gift_of_life_native_editor_menu_routes_and_tile() -> TestResult {
        for (choice, occupied, selected) in [
            (MenuChoice::AssignSpell, false, true),
            (MenuChoice::AssignObject, false, false),
            (MenuChoice::SetText, true, true),
            (MenuChoice::EditHotkey, true, false),
        ] {
            let (mut app, _) = fixture()?;
            let (link, mut commands, outbox) = play_channel();
            outbox.bevy_wheel_state(oteryn_client_ui::wheel_allocation::WheelPanel {
                selected,
                ..Default::default()
            });
            assert!(link.bar_gesture(BarGesture::Configure {
                bar: 0,
                dock: BarDock::Bottom,
                enabled: true,
                locked: false,
            }));
            if occupied {
                outbox.bevy_journal_catalogue(assign::spell_catalogue()?)?;
                assert!(link.assign_spell_slot(0, Some(71)));
            }
            app.world_mut()
                .non_send_mut::<HostOwner>()
                .play
                .as_mut()
                .ok_or("play")?
                .link = link;
            app.update();
            let tile = slot(&mut app, 0)?;
            app.world_mut().trigger(secondary_click(tile));
            app.update();
            let entry = app
                .world_mut()
                .query::<(Entity, &MenuEntry)>()
                .iter(app.world())
                .find_map(|(entity, entry)| (entry.choice == choice).then_some(entity))
                .ok_or("assignment menu entry")?;
            app.world_mut().trigger(Activate { entity: entry });
            app.update();
            let gift = captioned(&mut app, "Gift of Life")?;
            app.world_mut().trigger(Activate { entity: gift });
            {
                let mut owner = app.world_mut().non_send_mut::<HostOwner>();
                let owner = &mut *owner;
                let link = &owner.play.as_ref().ok_or("play")?.link;
                owner.settings.sync_bar_actions(link);
                assert_eq!(
                    owner
                        .settings
                        .preferences
                        .bar_actions
                        .0
                        .get(&0)
                        .map(serde_json::to_value)
                        .transpose()?,
                    Some(serde_json::from_str(GIFT)?)
                );
                assert!(link.spell_slot_tooltips()[0].contains("Gift of Life"));
                assert!(link.slot_spell_cells().iter().all(|(slot, _)| *slot != 0));
            }
            assert!(
                commands.try_recv().is_err(),
                "assigning a passive is a local edit"
            );
            app.update();
            assert!(
                app.world_mut()
                    .query::<(&SlotCaption, &Text)>()
                    .iter(app.world())
                    .any(|(slot, text)| slot.0 == 0 && text.0.lines().next() == Some("Gift"))
            );

            let close = captioned(&mut app, "Close")?;
            app.world_mut().trigger(Activate { entity: close });
            app.update();
            let tile = slot(&mut app, 0)?;
            app.world_mut().trigger(Activate { entity: tile });
            app.world_mut().trigger(Activate { entity: tile });
            if selected {
                assert!(matches!(commands.try_recv()?,
                    crate::combat_input::PlayCommand::Wheel(read)
                        if read.kind == oteryn_session::wheel_presentation::COMMAND_TYPE_WHEEL_GIFT_OF_LIFE_STATUS
                        && read.payload.is_empty() && !read.mutation));
            }
            assert!(commands.try_recv().is_err());
        }
        Ok(())
    }

    #[test]
    fn gift_of_life_deferred_editor_uses_assignment_identity() -> TestResult {
        for cancellation in [
            "settle",
            "replace",
            "close",
            "escape",
            "reopen",
            "generation",
            "modal",
            "anchor",
            "field removed",
            "field changed",
            "label setting",
        ] {
            let (mut app, mut commands) = fixture()?;
            let generation = app.world().non_send::<HostOwner>().generation();
            app.world_mut()
                .resource_mut::<EditorState>()
                .open(0, generation);
            app.update();
            let gift = captioned(&mut app, "Gift of Life")?;
            let field = app
                .world_mut()
                .query::<(Entity, &Field)>()
                .iter(app.world())
                .find_map(|(entity, field)| (field.0 == 2).then_some(entity))
                .ok_or("text field")?;
            app.world_mut()
                .get_mut::<EditableText>(field)
                .ok_or("editor")?
                .queue_edit(bevy::text::TextEdit::Insert("pending".into()));
            app.world_mut().trigger(Activate { entity: gift });
            assert!(app.world().resource::<EditorState>().pending.is_some());
            let _modal = if cancellation == "modal" {
                Some(
                    app.world()
                        .non_send::<HostOwner>()
                        .play
                        .as_ref()
                        .ok_or("play")?
                        .link
                        .bevy_server_modal_fixture(),
                )
            } else {
                None
            };
            match cancellation {
                "replace" => {
                    let owner = app.world().non_send::<HostOwner>();
                    let link = &owner.play.as_ref().ok_or("play")?.link;
                    assert!(link.assign_bar_action(
                        0,
                        BarAction::Passive {
                            ability: PassiveAbility::Harmony
                        }
                    ));
                }
                "close" => {
                    let close = captioned(&mut app, "Close")?;
                    app.world_mut().trigger(Activate { entity: close });
                }
                "escape" => {
                    let mut keys = ButtonInput::<KeyCode>::default();
                    keys.press(KeyCode::Escape);
                    app.insert_resource(keys);
                }
                "reopen" => app
                    .world_mut()
                    .resource_mut::<EditorState>()
                    .open(1, generation),
                "generation" => {
                    app.world_mut().resource_mut::<EditorState>().selected =
                        Some((0, generation.wrapping_add(1)))
                }
                "anchor" => {
                    app.world_mut().despawn(gift);
                }
                "field removed" => {
                    app.world_mut().despawn(field);
                }
                "field changed" => {
                    app.world_mut().entity_mut(field).insert(Field(1));
                }
                "label setting" => {
                    let mut owner = app.world_mut().non_send_mut::<HostOwner>();
                    owner.settings.preferences.action_bar.labels = false;
                    owner
                        .settings
                        .sync_local_preferences(&owner.play.as_ref().ok_or("play")?.link);
                }
                _ => {}
            }
            if let Some(mut editable) = app.world_mut().get_mut::<EditableText>(field) {
                editable.pending_edits.clear();
            }
            app.update();
            let link = &app
                .world()
                .non_send::<HostOwner>()
                .play
                .as_ref()
                .ok_or("play")?
                .link;
            assert_eq!(
                link.spell_slot_tooltips()[0].contains("Gift of Life"),
                matches!(cancellation, "settle" | "label setting"),
                "{cancellation}"
            );
            assert!(
                app.world().resource::<EditorState>().pending.is_none(),
                "{cancellation}"
            );
            assert!(commands.try_recv().is_err());
        }
        Ok(())
    }
    #[test]
    fn gift_of_life_deferred_edit_survives_auto_insert_in_another_slot() -> TestResult {
        use bevy::text::{EditableTextSystems, FontCx, LayoutCx, apply_text_edits};

        let (mut app, _) = fixture()?;
        app.init_resource::<FontCx>()
            .init_resource::<LayoutCx>()
            .init_resource::<bevy::clipboard::Clipboard>()
            .add_systems(PostUpdate, apply_text_edits.in_set(EditableTextSystems));
        let (link, mut commands, outbox) = play_channel();
        assert!(link.spell_bar_bind(&[const { String::new() }; 4]));
        assert!(link.assign_bar_action(
            0,
            BarAction::Passive {
                ability: PassiveAbility::Harmony,
            },
        ));
        let generation = {
            let mut owner = app.world_mut().non_send_mut::<HostOwner>();
            owner.settings.preferences.action_bar.auto_insert = true;
            owner.settings.sync_local_preferences(&link);
            owner.play.as_mut().ok_or("play")?.link = link;
            owner.generation()
        };
        app.world_mut()
            .resource_mut::<EditorState>()
            .open(0, generation);
        app.update();

        let gift = captioned(&mut app, "Gift of Life")?;
        let field = app
            .world_mut()
            .query::<(Entity, &Field)>()
            .iter(app.world())
            .find_map(|(entity, field)| (field.0 == 2).then_some(entity))
            .ok_or("text field")?;
        app.world_mut()
            .get_mut::<EditableText>(field)
            .ok_or("editor")?
            .queue_edit(bevy::text::TextEdit::Insert("pending".into()));
        app.world_mut().trigger(Activate { entity: gift });
        assert!(app.world().resource::<EditorState>().pending.is_some());

        outbox.bevy_journal_catalogue(assign::spell_catalogue()?)?;
        let labels = app
            .world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .spell_slot_labels();
        assert!(labels[0].contains("Harmony"));
        assert!(labels[1].contains("Mending"));

        app.update();
        assert_eq!(
            app.world()
                .get::<EditableText>(field)
                .ok_or("editor")?
                .value(),
            "pending"
        );
        assert_eq!(
            app.world().resource::<EditorState>().message,
            "Saved action assignment"
        );
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        let owner = &mut *owner;
        let link = &owner.play.as_ref().ok_or("play")?.link;
        owner.settings.sync_bar_actions(link);
        assert_eq!(
            owner.settings.preferences.bar_actions.0.get(&0),
            Some(&BarAction::Passive {
                ability: PassiveAbility::GiftOfLife
            }),
        );
        assert!(link.spell_slot_labels()[1].contains("Mending"));
        assert!(commands.try_recv().is_err());
        Ok(())
    }

    #[test]
    fn gift_of_life_deferred_selection_survives_wheel_reply() -> TestResult {
        use oteryn_client_runtime::wheel_allocation::{CommandStatus, WheelResponse};
        let (mut app, _) = fixture()?;
        let (link, mut commands, outbox) = play_channel();
        outbox.bevy_wheel_state(oteryn_client_ui::wheel_allocation::WheelPanel {
            selected: true,
            ..Default::default()
        });
        assert!(link.assign_bar_action(0, serde_json::from_str(GIFT)?));
        let generation = {
            let mut owner = app.world_mut().non_send_mut::<HostOwner>();
            owner.play.as_mut().ok_or("play")?.link = link;
            owner.generation()
        };
        app.world_mut()
            .resource_mut::<EditorState>()
            .open(0, generation);
        app.update();
        let gift = captioned(&mut app, "Gift of Life")?;
        let field = app
            .world_mut()
            .query::<(Entity, &Field)>()
            .iter(app.world())
            .find_map(|(entity, field)| (field.0 == 2).then_some(entity))
            .ok_or("text field")?;
        app.world_mut()
            .get_mut::<EditableText>(field)
            .ok_or("editor")?
            .queue_edit(bevy::text::TextEdit::Insert("pending".into()));
        app.world_mut().trigger(Activate { entity: gift });
        assert!(app.world().resource::<EditorState>().pending.is_some());
        let link = &app
            .world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link;
        link.cast_spell_slot(std::num::NonZeroU32::MIN);
        let crate::combat_input::PlayCommand::Wheel(read) = commands.try_recv()? else {
            return Err("expected Wheel status query".into());
        };
        outbox.bevy_wheel_result(&WheelResponse {
            kind: read.kind,
            status: CommandStatus::Accepted,
            payload: [&[2][..], &0_u64.to_le_bytes()].concat(),
            wheel: None,
            atelier: None,
            resources: None,
            gift_activation: None,
        });
        assert!(link.spell_slot_tooltips()[0].contains("Stage 2"));
        app.world_mut()
            .get_mut::<EditableText>(field)
            .ok_or("editor")?
            .pending_edits
            .clear();
        app.update();
        assert_eq!(
            app.world().resource::<EditorState>().message,
            "Saved action assignment"
        );
        assert!(app.world().resource::<EditorState>().pending.is_none());
        assert!(commands.try_recv().is_err());
        Ok(())
    }
    #[test]
    fn gift_of_life_editor_deferral_uses_identity_even_for_existing_passives() -> TestResult {
        let (mut app, _) = fixture()?;
        let (link, mut commands, outbox) = play_channel();
        assert!(link.assign_bar_action(
            0,
            BarAction::Passive {
                ability: PassiveAbility::Harmony
            }
        ));
        let update = |harmony| {
            outbox.bevy_hud_fixture(
                &[],
                Some(oteryn_session::ActorVitals {
                    harmony,
                    health: 100,
                    max_health: 100,
                    ..Default::default()
                }),
            )
        };
        update(1);
        let generation = {
            let mut owner = app.world_mut().non_send_mut::<HostOwner>();
            owner.play.as_mut().ok_or("play")?.link = link;
            owner.generation()
        };
        app.world_mut()
            .resource_mut::<EditorState>()
            .open(0, generation);
        app.update();
        let field = app
            .world_mut()
            .query::<(Entity, &Field)>()
            .iter(app.world())
            .find_map(|(entity, field)| (field.0 == 2).then_some(entity))
            .ok_or("text field")?;
        app.world_mut()
            .get_mut::<EditableText>(field)
            .ok_or("editor")?
            .queue_edit(bevy::text::TextEdit::Insert("pending".into()));
        let serene = captioned(&mut app, "Serene")?;
        app.world_mut().trigger(Activate { entity: serene });
        assert!(app.world().resource::<EditorState>().pending.is_some());
        update(2);
        let link = &app
            .world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link;
        assert!(link.spell_slot_labels()[0].contains("Harmony 2/5"));
        app.world_mut()
            .get_mut::<EditableText>(field)
            .ok_or("editor")?
            .pending_edits
            .clear();
        app.update();
        assert_eq!(
            app.world().resource::<EditorState>().message,
            "Saved action assignment"
        );
        let link = &app
            .world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link;
        assert!(link.spell_slot_tooltips()[0].contains("Serene"));
        assert!(commands.try_recv().is_err());
        Ok(())
    }
}
