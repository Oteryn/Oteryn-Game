//! A local marker editor bound to the exact viewed minimap coordinate.
use super::*;
use crate::bevy_shell::{
    game_ui::hud_panes::context_menu,
    gameplay_dialogs::popup::{Item, context_caption},
};
use crate::play::feature_local_minimap::state::Marker;
use bevy::ui::Checked;
use bevy::{
    input_focus::InputFocus,
    text::EditableText,
    ui_widgets::{Activate, TextInput},
};
type MarkerKey = (u64, (i32, i32, i16), u64);
#[derive(Resource, Default)]
pub(super) struct Editor {
    at: Option<MarkerKey>,
    root: Option<(MarkerKey, Entity)>,
    pending: Option<Entity>,
    color: u8,
}
#[derive(Component)]
struct Field;
#[derive(Component)]
struct IconLabel;
#[derive(Component)]
struct Control {
    key: MarkerKey,
    action: Action,
}
#[derive(Clone, Copy)]
enum Action {
    Save,
    Remove,
    Cancel,
    ChooseIcon(u8),
}
pub(super) fn install(app: &mut App) {
    app.init_resource::<Editor>()
        .add_systems(Update, (project, project_icon_selection).chain())
        .add_systems(
            PostUpdate,
            finish
                .after(bevy::text::EditableTextSystems)
                .before(bevy::ui::UiSystems::Stack),
        );
}
/// An entry of the menu that a right click on the minimap opens.
#[derive(Component, Clone, Copy)]
struct Choice {
    key: MarkerKey,
    delete: bool,
}
/// As OTClient's `UIMinimap`, a right click opens a menu at the pointer: a mark can be deleted (and
/// edited here), any other place gets a new one.
pub(super) fn click(
    event: On<PointerClick>,
    mut commands: Commands,
    nodes: Query<(&MiniImage, &RelativeCursorPosition)>,
    owner: NonSend<HostOwner>,
    guard: super::super::modal::ModalGuard,
    skins: Res<Skins>,
    scale: Option<Res<UiScale>>,
) {
    if event.button != bevy::picking::pointer::PointerButton::Secondary
        || owner.modal_active()
        || !guard.allows(event.entity)
    {
        return;
    }
    let Ok((node, cursor)) = nodes.get(event.entity) else {
        return;
    };
    let Some(point) = image_position(cursor) else {
        return;
    };
    let Some(play) = &owner.play else {
        return;
    };
    if node.0 != owner.generation() || play.view.gameplay_input_blocked(&play.link) {
        return;
    }
    let pixel = (point.as_dvec2() * SIZE.as_dvec2()).as_ivec2();
    let Some(at) = play.view.minimap_marker_edit_position(pixel.x, pixel.y) else {
        return;
    };
    let key = (
        owner.generation(),
        at,
        play.view.minimap_binding_generation(),
    );
    let marked = has_world_mark(&play.view, at) || play.view.remembered_minimap_mark(at).is_some();
    let choices: &[_] = if marked {
        &[
            (context_caption("Delete mark", "Usuń znacznik"), true),
            (context_caption("Edit mark", "Edytuj znacznik"), false),
        ]
    } else {
        &[(context_caption("Create mark", "Utwórz znacznik"), false)]
    };
    let rows = choices
        .iter()
        .map(|(caption, delete)| {
            let delete = *delete;
            (Item::entry(*caption), Some(Choice { key, delete }))
        })
        .collect();
    context_menu::open_with(
        &mut commands,
        &skins,
        (event.pointer.position, scale.as_deref()),
        rows,
        choose,
    );
}
fn choose(
    event: On<Activate>,
    choices: Query<&Choice>,
    mut owner: NonSendMut<HostOwner>,
    guard: super::super::modal::ModalGuard,
    mut editor: ResMut<Editor>,
) {
    let Ok(choice) = choices.get(event.entity) else {
        return;
    };
    if !guard.allows(event.entity) {
        return;
    }
    if choice.delete {
        remove(&mut owner, choice.key);
    } else {
        editor.open(choice.key);
    }
}
impl Editor {
    fn open(&mut self, key: MarkerKey) {
        self.at = Some(key);
    }

    fn despawn(&mut self, commands: &mut Commands, focus: &mut InputFocus) {
        if let Some((_, root)) = self.root.take() {
            commands.entity(root).despawn();
            focus.clear();
        }
    }
}
fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    skin: Res<Skins>,
    mut editor: ResMut<Editor>,
    mut focus: ResMut<InputFocus>,
) {
    let binding = owner
        .play
        .as_ref()
        .map(|play| play.view.minimap_binding_generation());
    if editor
        .at
        .is_some_and(|key| key.0 != owner.generation() || Some(key.2) != binding)
    {
        editor.at = None;
        editor.pending = None;
    }
    if let Some(play) = &owner.play
        && let Some(at) = play.view.take_minimap_marker_edit()
    {
        editor.open((
            owner.generation(),
            at,
            play.view.minimap_binding_generation(),
        ));
    }
    if editor.root.map(|(key, _)| key) == editor.at {
        return;
    }
    editor.despawn(&mut commands, &mut focus);
    let Some(key) = editor.at else {
        return;
    };
    let root = commands
        .spawn((
            super::super::GameModal,
            GlobalZIndex(180),
            Node {
                position_type: PositionType::Absolute,
                left: percent(35.),
                top: percent(30.),
                width: px(320.),
                padding: px(12.).all(),
                flex_direction: FlexDirection::Column,
                row_gap: px(8.),
                ..default()
            },
            crate::bevy_shell::game_ui::install::dialog_frame(skin.frame.clone()),
        ))
        .id();
    let caption = commands
        .spawn(source::button_caption(
            format!("Map mark: {}, {}, floor {}", key.1.0, key.1.1, key.1.2),
            skin.font.clone(),
        ))
        .id();
    commands.entity(root).add_child(caption);
    let mut label = String::new();
    let mut existing = false;
    let mut remembered = false;
    editor.color = 0;
    if let Some(play) = &owner.play {
        play.view.satellite_map(|_, markers| {
            if let Some(mark) = markers.iter().find(|m| (m.x, m.y, m.floor) == key.1) {
                existing = true;
                label.clone_from(&mark.label);
                editor.color = mark.color;
            }
        });
        if !existing && let Some(mark) = play.view.remembered_minimap_mark(key.1) {
            existing = true;
            remembered = true;
            label.clone_from(&mark.label);
        }
    }
    if !existing {
        label = "Mark".into();
    }
    let mut text = EditableText::new(label);
    text.max_characters = Some(128);
    let field = commands
        .spawn((
            Field,
            TextInput,
            text,
            source::font(skin.font.clone(), false),
            TextColor(source::TEXT_COLOR),
            bevy::text::TextCursorStyle::default(),
            bevy::input_focus::tab_navigation::TabIndex(0),
            Node {
                min_height: px(25.),
                ..default()
            },
        ))
        .id();
    commands.entity(root).add_child(field);
    focus.set(field, bevy::input_focus::FocusCause::Navigated);
    // Older preference imports use a separate label-only format.
    if !remembered {
        icon_choices(&mut commands, &skin, root, key, editor.color);
    }
    for (action, name, label) in [
        (Action::Save, "Save mark", "Save mark"),
        (Action::Remove, "Remove mark", "Remove mark"),
        (Action::Cancel, "Cancel mark", "Cancel"),
    ] {
        if matches!(action, Action::Remove) && !existing {
            continue;
        }
        let button = commands
            .spawn((
                source::button(skin.buttons.clone(), 110.),
                Name::new(name),
                Control { key, action },
            ))
            .observe(activate)
            .id();
        let text = commands
            .spawn(source::button_caption(label, skin.font.clone()))
            .id();
        commands.entity(button).add_child(text);
        commands.entity(root).add_child(button);
    }
    editor.root = Some((key, root));
}
fn icon_choices(commands: &mut Commands, skin: &Skins, root: Entity, key: MarkerKey, selected: u8) {
    commands.spawn((
        ChildOf(root),
        IconLabel,
        source::text(icon_label(selected), source::font(skin.font.clone(), false)),
    ));
    let grid = commands
        .spawn((
            ChildOf(root),
            Node {
                display: Display::Grid,
                grid_template_columns: RepeatedGridTrack::px(10, 26.),
                row_gap: px(3.),
                column_gap: px(3.),
                ..default()
            },
        ))
        .id();
    for (id, icon) in Marker::ICONS.iter().enumerate() {
        let button = commands
            .spawn((
                ChildOf(grid),
                Name::new(icon.name),
                source::button(skin.buttons.clone(), 26.),
                Control {
                    key,
                    action: Action::ChooseIcon(id as u8),
                },
            ))
            .observe(activate)
            .id();
        if id == usize::from(selected) {
            commands.entity(button).try_insert(Checked);
        }
        let preview = commands
            .spawn((
                ChildOf(button),
                Node {
                    width: px(12.),
                    height: px(12.),
                    ..default()
                },
                Pickable::IGNORE,
            ))
            .id();
        for (x, y) in icon.pixels() {
            commands.spawn((
                ChildOf(preview),
                Pickable::IGNORE,
                Node {
                    position_type: PositionType::Absolute,
                    left: px(3. * x as f32),
                    top: px(3. * y as f32),
                    width: px(3.),
                    height: px(3.),
                    ..default()
                },
                BackgroundColor(palette_color(icon.palette)),
            ));
        }
    }
}

fn icon_label(id: u8) -> String {
    format!("Icon: {}", Marker::ICONS[usize::from(id)].name)
}

fn project_icon_selection(
    mut commands: Commands,
    editor: Res<Editor>,
    controls: Query<(Entity, &Control, Has<Checked>)>,
    mut labels: Query<&mut Text, With<IconLabel>>,
) {
    if !editor.is_changed() {
        return;
    }
    for (button, control, checked) in &controls {
        if let Action::ChooseIcon(id) = control.action {
            let selected = id == editor.color;
            if selected && !checked {
                commands.entity(button).try_insert(Checked);
            } else if checked && !selected {
                commands.entity(button).remove::<Checked>();
            }
        }
    }
    for mut label in &mut labels {
        label.0 = icon_label(editor.color);
    }
}

fn activate(
    event: On<Activate>,
    controls: Query<&Control>,
    guard: super::super::modal::ModalGuard,
    mut editor: ResMut<Editor>,
    mut owner: NonSendMut<HostOwner>,
) {
    let Ok(control) = controls.get(event.entity) else {
        return;
    };
    if !guard.allows(event.entity) || editor.at != Some(control.key) {
        return;
    }
    match control.action {
        Action::ChooseIcon(id) => editor.color = id,
        Action::Save => editor.pending = Some(event.entity),
        Action::Cancel => {
            editor.at = None;
            editor.pending = None;
        }
        Action::Remove => {
            if !remove(&mut owner, control.key) {
                return;
            }
            editor.at = None;
            editor.pending = None;
        }
    }
}
/// Removes the mark at the place, unless the session or the map changed meanwhile.
fn remove(owner: &mut HostOwner, (generation, at, binding): MarkerKey) -> bool {
    if owner.generation() != generation || owner.modal_active() {
        return false;
    }
    let Some(play) = &mut owner.play else {
        return false;
    };
    if play.view.minimap_binding_generation() != binding
        || play.view.gameplay_input_blocked(&play.link)
    {
        return false;
    }
    if has_world_mark(&play.view, at) {
        return play.view.remove_minimap_marker(at).is_ok();
    }
    if let Some(index) = remembered_index(&play.view, &owner.settings, at) {
        if let Err(error) = play.view.require_minimap_preferences_writer() {
            owner.status = error.to_string();
            return false;
        }
        let mut preferences = owner.settings.preferences.clone();
        preferences.minimap.remove_mark(index);
        owner
            .settings
            .apply_minimap_marks_in_background(preferences);
        if let Err(error) = play
            .view
            .set_preferences(owner.settings.preferences.clone())
        {
            owner.status = error.to_string();
        }
    }
    true
}
fn finish(
    mut commands: Commands,
    mut owner: NonSendMut<HostOwner>,
    mut editor: ResMut<Editor>,
    mut focus: ResMut<InputFocus>,
    fields: Query<&EditableText, With<Field>>,
    guard: super::super::modal::ModalGuard,
) {
    let (Some(entity), Some((generation, at, binding))) = (editor.pending, editor.at) else {
        return;
    };
    if generation != owner.generation() || owner.modal_active() || !guard.allows(entity) {
        editor.pending = None;
        return;
    }
    let Ok(text) = fields.single() else {
        editor.pending = None;
        return;
    };
    if text.pending_paste.is_some()
        || text
            .pending_edits
            .iter()
            .any(bevy::text::TextEdit::is_destructive)
    {
        return;
    }
    editor.pending = None;
    let owner = &mut *owner;
    let Some(play) = &mut owner.play else {
        return;
    };
    if play.view.minimap_binding_generation() != binding
        || play.view.gameplay_input_blocked(&play.link)
    {
        return;
    }
    let label = text.value().to_string();
    if !has_world_mark(&play.view, at)
        && let Some(index) = remembered_index(&play.view, &owner.settings, at)
    {
        if let Err(error) = play.view.require_minimap_preferences_writer() {
            owner.status = error.to_string();
            return;
        }
        let mut preferences = owner.settings.preferences.clone();
        preferences.minimap.marks[index].label = label;
        if !preferences.minimap.valid() {
            owner.status = "Invalid marker: use a label of up to 64 bytes and a valid floor".into();
            return;
        }
        owner
            .settings
            .apply_minimap_marks_in_background(preferences);
        match play
            .view
            .set_preferences(owner.settings.preferences.clone())
        {
            Ok(()) => editor.at = None,
            Err(error) => owner.status = error.to_string(),
        }
    } else if play
        .view
        .edit_minimap_marker(at, label, editor.color)
        .is_ok()
    {
        editor.at = None;
    }
    if editor.at.is_none() {
        editor.despawn(&mut commands, &mut focus);
    }
}

fn has_world_mark(view: &crate::play::PlayView, at: (i32, i32, i16)) -> bool {
    view.satellite_map(|_, marks| marks.iter().any(|mark| (mark.x, mark.y, mark.floor) == at))
}

fn remembered_index(
    view: &crate::play::PlayView,
    settings: &crate::play::SettingsState,
    at: (i32, i32, i16),
) -> Option<usize> {
    let mark = view.remembered_minimap_mark(at)?;
    (settings.preferences.minimap.binding == view.preferences().minimap.binding)
        .then(|| {
            settings
                .preferences
                .minimap
                .marks
                .iter()
                .position(|saved| saved == mark)
        })
        .flatten()
}
