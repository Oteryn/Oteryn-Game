//! The preset list and its dialogs. A preset is a file of this computer: loading one changes
//! the drawn points only, and OK or Apply sends them.
use super::{
    parts::{FillCell, SearchSpec, check_box, search},
    shell::{DIM, SHORT, button, group, label},
    *,
};
use crate::bevy_shell::gameplay_dialogs::popup::context_caption as words;
use crate::bevy_shell::pending_text::editing;
use crate::bevy_shell::ui::sheet;
use bevy::{input_focus::tab_navigation::TabGroup, ui::Checked, ui_widgets::ValueChange};
use oteryn_client_ui_bevy as source;

/// Over the window and under its questions.
const LAYER: GlobalZIndex = GlobalZIndex(300);
const EMPTY: usize = 0;
const COPY: usize = 1;
const IMPORT: usize = 2;

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    New,
    Import,
    Rename,
    Delete,
    /// The drawn points into the current preset.
    Save,
    Export,
    /// The clipboard takes this line of the export dialog.
    Copy(usize),
    Accept,
    Cancel,
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Task {
    New,
    Rename,
    Export,
}
/// The name, source and code of a new preset.
type Accepted = (String, usize, String);
pub struct Dialog {
    pub root: Entity,
    task: Task,
    name: String,
    code: String,
    source: usize,
    /// The preset that is renamed or copied.
    current: String,
    choices: Vec<(usize, Entity)>,
    field: Option<Entity>,
    /// The fields of the name and of the code.
    inputs: [Option<Entity>; 2],
    /// The player accepted the dialog while typed text was still on its way here.
    accept: bool,
    /// The lines of the export dialog.
    codes: Vec<String>,
    /// The accepted preset is on its way to the file.
    saving: Option<Accepted>,
    /// Why it did not get there.
    failed: String,
    buttons: Region<bool>,
    hint: Region<String>,
}

impl Dialog {
    /// Each field with the text the dialog has of it.
    fn drafts<'a>(
        &'a self,
        fields: &'a Query<&EditableText>,
    ) -> impl Iterator<Item = (&'a EditableText, &'a str)> {
        self.inputs
            .iter()
            .zip([&self.name, &self.code])
            .filter_map(move |(field, text)| Some((fields.get((*field)?).ok()?, text.as_str())))
    }
    /// Whether a field does not have all that the player typed.
    fn typing(&self, fields: &Query<&EditableText>) -> bool {
        self.drafts(fields)
            .any(|(field, _)| editing(field) || field.is_composing())
    }
}

/// Whether the dialog is accepted later, with the text that is still on its way to it.
pub(super) fn waits_for_text(state: &mut State, fields: &Query<&EditableText>) -> bool {
    let Some(dialog) = &mut state.dialog else {
        return false;
    };
    let waits = dialog.typing(fields)
        || dialog
            .drafts(fields)
            .any(|(field, text)| field.value() != text);
    dialog.accept = waits;
    waits
}

fn entered(dialog: &Dialog) -> Accepted {
    let name = dialog.name.trim().to_owned();
    (name, dialog.source, dialog.code.clone())
}
fn copied(dialog: &Dialog) -> NewWheelPreset {
    match dialog.source {
        COPY => NewWheelPreset::Copy(dialog.current.clone()),
        IMPORT => NewWheelPreset::Code(dialog.code.clone()),
        _ => NewWheelPreset::Empty,
    }
}
/// Why the dialog cannot be accepted yet.
fn refusal(dialog: &Dialog, link: &PlayLink, panel: &WheelPanel) -> Option<&'static str> {
    if dialog.task == Task::Export {
        return None;
    }
    if dialog.saving.is_some() {
        return Some("");
    }
    if dialog.task == Task::New && panel.preset_book.is_full() {
        return Some(tr!("At most 32 presets"));
    }
    let name = dialog.name.trim();
    if name.chars().count() < 2
        || name.len() > 64
        || (panel.preset_book.0.contains_key(name)
            && (dialog.task == Task::New || name != dialog.current))
    {
        return Some(tr!(
            "Preset names must be unique and have at least two letters."
        ));
    }
    if dialog.task != Task::New || dialog.source != IMPORT || link.wheel_code_valid(&dialog.code) {
        return None;
    }
    Some(if link.wheel_code_of_other_vocation(&dialog.code) {
        tr!("The code does not match the vocation of your character.")
    } else {
        tr!("The code does not match a valid Wheel of Destiny.")
    })
}

pub fn act(
    commands: &mut Commands,
    skins: &Skins,
    link: &PlayLink,
    state: &mut State,
    action: Action,
) {
    let panel = link.wheel_panel();
    let current = panel.preset_fields[0].clone();
    let known = panel.preset_book.0.contains_key(&current);
    match action {
        Action::New | Action::Import => {
            let source = if action == Action::Import {
                IMPORT
            } else if known {
                COPY
            } else {
                EMPTY
            };
            let copy = known.then_some(current);
            open(commands, skins, state, Task::New, copy, source, Vec::new());
        }
        Action::Rename if known => {
            open(
                commands,
                skins,
                state,
                Task::Rename,
                Some(current),
                EMPTY,
                Vec::new(),
            );
        }
        Action::Delete if known && panel.preset_book.0.len() > 1 => {
            if let Some(root) = state.window.as_ref().map(|window| window.root) {
                let message = lfmt!(
                    "Do you really want to delete the preset '{current}'?",
                    current = current
                );
                let asking = commands
                    .spawn((Asked::DeletePreset(current), ChildOf(root)))
                    .observe(answered)
                    .id();
                parts::ask(commands, skins, asking, tr!("Delete Preset"), &message);
            }
        }
        Action::Save if known => {
            link.wheel_preset_bound(&panel, 0, [current, String::new()]);
        }
        Action::Export => {
            let code = panel.build_code();
            let url = code.replacen("OW1:", "oteryn://wheel/v1/", 1);
            let mut codes = vec![code, url];
            // Only some vocations have a code of the other format.
            if link.wheel_preset_bound(&panel, 7, [current, String::new()]) {
                let other = link.wheel_panel().preset_fields[1].clone();
                if !other.is_empty() {
                    codes.push(other);
                }
            }
            open(commands, skins, state, Task::Export, None, EMPTY, codes);
        }
        Action::Accept => {
            let Some(dialog) = &mut state.dialog else {
                return;
            };
            if refusal(dialog, link, &panel).is_some() {
                return;
            }
            let name = dialog.name.trim();
            let done = match dialog.task {
                Task::New => {
                    let source = copied(dialog);
                    dialog.saving = link
                        .wheel_new_preset(name, &source)
                        .then(|| entered(dialog));
                    let feedback = link.wheel_panel().preset_feedback;
                    if dialog.saving.is_none() && feedback != panel.preset_feedback {
                        dialog.failed = feedback;
                    }
                    // The dialog closes when the preset is in the file.
                    false
                }
                Task::Rename => {
                    name == dialog.current
                        || (current == dialog.current
                            && link.wheel_preset_bound(&panel, 6, [name.into(), String::new()]))
                }
                Task::Export => true,
            };
            if done {
                close(commands, state);
            }
        }
        Action::Cancel => close(commands, state),
        // The clipboard belongs to `activate`; the rest has no preset to act on.
        Action::Copy(_) | Action::Rename | Action::Delete | Action::Save => {}
    }
}

fn close(commands: &mut Commands, state: &mut State) {
    if let Some(dialog) = state.dialog.take() {
        commands.entity(dialog.root).try_despawn();
    }
}

fn open(
    commands: &mut Commands,
    skins: &Skins,
    state: &mut State,
    task: Task,
    current: Option<String>,
    source: usize,
    codes: Vec<String>,
) {
    close(commands, state);
    let (title, height) = match task {
        Task::New => (tr!("New Preset"), 225.),
        Task::Rename => (tr!("Rename Preset"), 135.),
        Task::Export => (tr!("Export Preset"), 200.),
    };
    let root = commands
        .spawn((
            GameModal,
            Name::new(title),
            LAYER,
            TabGroup {
                order: 3,
                modal: true,
            },
            sheet::styled_as("wheel.preset.overlay", Node::default()),
        ))
        .id();
    let frame = commands
        .spawn((
            crate::bevy_shell::window_drag::DraggableDialog,
            crate::bevy_shell::game_ui::dialog::dialog_frame(skins.frame.clone()),
            sheet::styled(
                "wheel.preset",
                Node {
                    min_height: px(height),
                    ..default()
                },
            ),
            ChildOf(root),
        ))
        .id();
    source::dialog_caption(commands, frame, title, skins.font.clone());
    let mut choices = Vec::new();
    let mut field = None;
    let mut code_field = None;
    let name = match (&current, task) {
        (Some(current), Task::Rename) => current.clone(),
        _ => String::new(),
    };
    if task == Task::Export {
        for (index, code) in codes.iter().enumerate() {
            let caption = [tr!("Export code"), "URL", tr!("Tibia code")];
            label(commands, skins, frame, caption[index.min(2)], None);
            let row = group(commands, frame, sheet::named("wheel.preset.code"));
            search(
                commands,
                skins,
                row,
                SearchSpec {
                    text: code,
                    width: px(530.),
                    max: 2048,
                    ..default()
                },
            );
            let kind = Kind::Preset(Action::Copy(index));
            button(commands, skins, row, kind, tr!("Copy"), 43., true);
        }
    } else {
        label(commands, skins, frame, tr!("Preset name:"), None);
        let spec = SearchSpec {
            text: &name,
            max: 64,
            ..default()
        };
        let place = group(commands, frame, sheet::named("wheel.preset.field"));
        let entity = search(commands, skins, place, spec);
        example(
            commands,
            skins,
            (place, entity),
            words("Enter a unique name", "Wpisz niepowtarzalną nazwę"),
        );
        commands
            .entity(entity)
            .try_insert(Name::new("Preset name"))
            .observe(named);
        field = Some(entity);
    }
    if task == Task::New {
        let mut rows = vec![(EMPTY, tr!("Use empty Wheel of Destiny").to_owned())];
        if let Some(current) = &current {
            rows.push((COPY, lfmt!("Copy preset '{current}'", current = current)));
        }
        rows.push((IMPORT, tr!("Import").into()));
        for (index, caption) in rows {
            let row = check_box(commands, skins, frame, &caption, index == source);
            commands.entity(row).observe(
                move |_: On<ValueChange<bool>>, mut state: ResMut<State>| {
                    if let Some(dialog) = &mut state.dialog {
                        dialog.source = index;
                    }
                },
            );
            choices.push((index, row));
        }
        let spec = SearchSpec {
            max: 2048,
            ..default()
        };
        let place = group(commands, frame, sheet::named("wheel.preset.field"));
        let entity = search(commands, skins, place, spec);
        example(
            commands,
            skins,
            (place, entity),
            words(
                "Enter copied export code or URL of the planner",
                "Wklej skopiowany kod lub adres URL planera",
            ),
        );
        commands
            .entity(entity)
            .try_insert(Name::new("Preset code"))
            .observe(coded);
        code_field = Some(entity);
    }
    let foot = group(commands, frame, sheet::named("wheel.preset.footer"));
    let part = |commands: &mut Commands, flex_grow| {
        group(
            commands,
            foot,
            sheet::styled(
                "wheel.preset.footer.part",
                Node {
                    flex_grow,
                    ..default()
                },
            ),
        )
    };
    let hint = part(commands, 1.);
    let buttons = part(commands, 0.);
    state.dialog = Some(Dialog {
        root,
        task,
        name,
        code: String::new(),
        source,
        current: current.unwrap_or_default(),
        choices,
        field,
        inputs: [field, code_field],
        accept: false,
        codes,
        saving: None,
        failed: String::new(),
        buttons: Region::new(buttons),
        hint: Region::new(hint),
    });
}

/// The grey text that says what belongs into the field it names.
#[derive(Component)]
pub struct Example(Entity);

fn example(
    commands: &mut Commands,
    skins: &Skins,
    (place, field): (Entity, Entity),
    text: &'static str,
) {
    let line = group(commands, place, sheet::named("wheel.preset.example"));
    commands
        .entity(line)
        .try_insert((Example(field), Pickable::IGNORE));
    let text = label(commands, skins, line, text, Some(DIM));
    commands.entity(text).try_insert(Pickable::IGNORE);
}
/// An example goes as soon as the player writes in its field.
pub(super) fn examples(
    mut lines: Query<(&Example, &mut Visibility)>,
    fields: Query<&EditableText>,
) {
    for (example, mut seen) in &mut lines {
        let empty = fields.get(example.0).is_ok_and(|field| field.value() == "");
        seen.set_if_neq(if empty {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
    }
}

fn named(event: On<ValueChange<String>>, mut state: ResMut<State>) {
    if let Some(dialog) = &mut state.dialog {
        dialog.name.clone_from(&event.value);
        dialog.failed.clear();
    }
}
/// Typing a code chooses the import, as in OTClient.
fn coded(event: On<ValueChange<String>>, mut state: ResMut<State>) {
    if let Some(dialog) = &mut state.dialog {
        dialog.code.clone_from(&event.value);
        dialog.source = IMPORT;
        dialog.failed.clear();
    }
}

/// The line of the export dialog the player copies.
pub fn copied_line(state: &State, index: usize) -> Option<&str> {
    let dialog = state.dialog.as_ref()?;
    dialog.codes.get(index).map(String::as_str)
}

pub(super) fn project_dialog(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    mut state: ResMut<State>,
    mut focus: ResMut<InputFocus>,
    mut last: Local<Option<Entity>>,
    (checked, fields): (Query<Has<Checked>>, Query<&EditableText>),
) {
    let Some(play) = &owner.play else {
        return;
    };
    if let Some(dialog) = &mut state.bypass_change_detection().dialog
        && dialog.accept
        && !dialog.typing(&fields)
    {
        dialog.accept = false;
        state.touched = true;
        let accept = Kind::Preset(Action::Accept);
        perform(&mut commands, &skins, &owner, &mut state, accept);
    }
    let Some(dialog) = &mut state.bypass_change_detection().dialog else {
        if let Some(field) = last.take()
            && focus.get() == Some(field)
        {
            focus.clear();
        }
        return;
    };
    if let Some(field) = dialog.field.take() {
        focus.set(field, FocusCause::Navigated);
        *last = Some(field);
    }
    for (index, row) in &dialog.choices {
        let wanted = *index == dialog.source;
        if checked.get(*row).is_ok_and(|checked| checked != wanted) {
            if wanted {
                commands.entity(*row).try_insert(Checked);
            } else {
                commands.entity(*row).try_remove::<Checked>();
            }
        }
    }
    // Text on its way may make another preset of this one.
    let saved = if play.link.wheel_presets_saving() || dialog.typing(&fields) {
        None
    } else {
        dialog.saving.take()
    };
    let panel = play.link.wheel_panel();
    if let Some(accepted) = saved {
        if !panel.preset_book.0.contains_key(&accepted.0) {
            dialog.failed.clone_from(&panel.preset_feedback);
        } else if entered(dialog) == accepted {
            close(&mut commands, state.bypass_change_detection());
            return;
        }
        // What the player entered since then is another preset.
    }
    let refused = refusal(dialog, &play.link, &panel);
    let export = dialog.task == Task::Export;
    let holder = dialog.buttons.entity;
    dialog
        .buttons
        .show(&mut commands, refused.is_none(), |commands, ready| {
            if export {
                let kind = Kind::Preset(Action::Cancel);
                button(commands, &skins, holder, kind, tr!("Close"), 43., true);
                return;
            }
            let kind = Kind::Preset(Action::Accept);
            button(commands, &skins, holder, kind, tr!("Ok"), 43., *ready);
            let kind = Kind::Preset(Action::Cancel);
            button(commands, &skins, holder, kind, tr!("Cancel"), 43., true);
        });
    let holder = dialog.hint.entity;
    // An untouched field is no mistake yet.
    let hint = refused.filter(|_| !dialog.name.is_empty() || !dialog.code.is_empty());
    dialog.hint.show(
        &mut commands,
        hint.unwrap_or(&dialog.failed).to_owned(),
        |commands, hint| {
            if !hint.is_empty() {
                label(commands, &skins, holder, hint.clone(), Some(SHORT));
            }
        },
    );
}

/// A row of the list: the name and the points.
pub fn row(event: On<FillCell>, state: Res<State>, skins: Res<Skins>, mut commands: Commands) {
    let Some(panel) = &state.seen else {
        return;
    };
    let Some((name, points)) = perks::presets_of(panel).into_iter().nth(event.index) else {
        return;
    };
    for (text, width) in [(name, 145.), (points.to_string(), 40.)] {
        let part = group(
            &mut commands,
            event.cell,
            sheet::styled(
                "wheel.preset.cell",
                Node {
                    width: px(width),
                    ..default()
                },
            ),
        );
        commands.entity(part).try_insert(Pickable::IGNORE);
        let line = label(&mut commands, &skins, part, text, None);
        commands
            .entity(line)
            .try_insert((TextLayout::no_wrap(), Pickable::IGNORE));
    }
}

/// A click on a row loads the preset; points that would be lost are asked about first.
pub fn chosen(
    event: On<ValueChange<usize>>,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    mut state: ResMut<State>,
    mut commands: Commands,
) {
    let Some(link) = acting(&owner, &state).filter(|_| state.saving.is_none()) else {
        // The list shows the loaded preset again.
        state.touched = true;
        return;
    };
    let panel = link.wheel_panel();
    let Some((name, _)) = perks::presets_of(&panel).into_iter().nth(event.value) else {
        return;
    };
    state.touched = true;
    let current = &panel.preset_fields[0];
    // Points the server already has may still be missing in the preset.
    let changed = *current != name
        && panel
            .preset_book
            .0
            .get(current)
            .is_some_and(|code| code.split('#').next() != Some(panel.build_code().as_str()));
    let Some(root) = state
        .window
        .as_ref()
        .map(|window| window.root)
        .filter(|_| changed)
    else {
        link.wheel_switch_preset(&name, None);
        return;
    };
    let message = lfmt!(
        "You have not saved the changes you made to preset '{current}'.\nDo you want to save your current changes and activate the preset?",
        current = current
    );
    let asking = commands
        .spawn((Asked::SwitchPreset(current.clone(), name), ChildOf(root)))
        .observe(answered)
        .id();
    parts::ask(&mut commands, &skins, asking, tr!("Save?"), &message);
}
