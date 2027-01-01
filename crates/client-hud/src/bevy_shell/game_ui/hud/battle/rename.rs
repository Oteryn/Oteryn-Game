//! The small window that asks for the name of a battle list (`openEditNameDialog` of
//! game_battle/battle.lua with style/changeListName.otui).
use super::*;
use crate::bevy_shell::{
    game_ui::{GameModal, dialog::ReportFrame},
    gameplay_dialogs::popup::context_caption,
    pending_text,
    ui::{sheet, window_layout::WindowLayer},
};
use bevy::{
    input::{ButtonState, keyboard::KeyboardInput},
    input_focus::{
        FocusCause, InputFocus,
        tab_navigation::{TabGroup, TabIndex},
    },
    text::{EditableText, TextCursorStyle},
    ui_widgets::{SelectAllOnFocus, TextInput},
};

#[derive(Component)]
pub struct NameDialog {
    generation: u64,
    pub field: Entity,
    ready: bool,
    answer: Option<bool>,
}
/// The dialog of this button, and whether the button is Ok.
#[derive(Component)]
struct Answer(Entity, bool);

fn open(
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    frame: Option<Res<ReportFrame>>,
    dialogs: Query<(), With<NameDialog>>,
    mut commands: Commands,
) {
    if !dialogs.is_empty() || owner.input_locked() {
        return;
    }
    let Some(name) = owner
        .play
        .as_ref()
        .and_then(|play| play.link.battle_list_naming())
    else {
        return;
    };
    let layer = commands
        .spawn((
            GameModal,
            WindowLayer("battle_list_name"),
            GlobalZIndex(220),
            TabGroup {
                order: 0,
                modal: true,
            },
            sheet::named("battle.name.layer"),
        ))
        .id();
    let window = commands
        .spawn((
            Name::new("Battle list name"),
            source::frame(
                frame.map_or_else(|| skins.frame.clone(), |frame| frame.0.clone()),
                [4., 17., 4., 4.],
            ),
            sheet::styled_as("battle.name.window", Node::default()),
            ChildOf(layer),
        ))
        .id();
    let font = || source::font(skins.font.clone(), false);
    commands
        .spawn((
            source::text(context_caption("Edit Name", "Edytuj nazwę"), font()),
            ChildOf(window),
        ))
        .try_insert((
            sheet::named("battle.name.title"),
            TextLayout::justify(Justify::Center),
        ));
    commands
        .spawn((
            source::text(
                context_caption(
                    "Enter a new name for this list. Leave empty to reset the name:",
                    "Podaj nową nazwę tej listy. Pozostaw puste, aby przywrócić nazwę:",
                ),
                font(),
            ),
            ChildOf(window),
        ))
        .try_insert((sheet::named("battle.name.hint"), TextLayout::default()));
    let field = commands
        .spawn((
            TextInput,
            SelectAllOnFocus,
            EditableText::new(name),
            TextCursorStyle::default(),
            font(),
            TextColor(source::TEXT_COLOR),
            TextLayout::no_wrap(),
            TabIndex(0),
            sheet::named("battle.name.field"),
            sheet::background("battle.name.field"),
            sheet::border_color("battle.name.field"),
            ChildOf(window),
        ))
        .id();
    commands.spawn((
        sheet::named("battle.name.line"),
        sheet::background("battle.name.line"),
        ChildOf(window),
    ));
    let buttons = commands
        .spawn((sheet::named("battle.name.buttons"), ChildOf(window)))
        .id();
    for (ok, caption) in [(true, tr!("Ok")), (false, tr!("Cancel"))] {
        let button = commands
            .spawn((
                source::button(skins.buttons.clone(), 43.),
                Answer(layer, ok),
                ChildOf(buttons),
            ))
            .id();
        commands.spawn((
            source::button_caption(caption, skins.font.clone()),
            ChildOf(button),
        ));
    }
    commands.entity(layer).try_insert(NameDialog {
        generation: owner.generation(),
        field,
        ready: false,
        answer: None,
    });
}

fn press(
    event: On<Activate>,
    buttons: Query<&Answer>,
    mut dialogs: Query<&mut NameDialog>,
    guard: ModalGuard,
) {
    if guard.allows(event.entity)
        && let Ok(&Answer(dialog, ok)) = buttons.get(event.entity)
        && let Ok(mut dialog) = dialogs.get_mut(dialog)
    {
        dialog.answer = Some(ok);
    }
}

#[allow(clippy::too_many_arguments)] // Dialog, editor, keyboard and focus are separate ECS sources.
fn update(
    mut dialogs: Query<(Entity, &mut NameDialog)>,
    fields: Query<&EditableText>,
    mut keys: MessageReader<KeyboardInput>,
    mut focus: ResMut<InputFocus>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    failed: Option<Res<pending_text::FailedPastes>>,
    mut commands: Commands,
) {
    let (mut enter, mut escape) = (false, false);
    for key in keys.read() {
        if key.state == ButtonState::Pressed && !key.repeat {
            enter |= matches!(key.key_code, KeyCode::Enter | KeyCode::NumpadEnter);
            escape |= key.key_code == KeyCode::Escape;
        }
    }
    for (root, mut dialog) in &mut dialogs {
        let link = owner
            .play
            .as_ref()
            .filter(|_| dialog.generation == owner.generation())
            .map(|play| &play.link);
        if let Some(link) = link.filter(|link| link.battle_list_naming().is_some()) {
            if !guard.allows(root) {
                continue;
            }
            // The Enter that opened the dialog must not answer it as well.
            if !std::mem::replace(&mut dialog.ready, true) {
                focus.set(dialog.field, FocusCause::Navigated);
                continue;
            }
            if escape {
                dialog.answer = Some(false);
            } else if enter && focus.get() == Some(dialog.field) {
                dialog.answer = Some(true);
            }
            match dialog.answer {
                None => continue,
                Some(false) => link.battle_list_named(None),
                Some(true) => {
                    let Ok(text) = fields.get(dialog.field) else {
                        continue;
                    };
                    if pending_text::editing(text) {
                        continue;
                    }
                    if failed
                        .as_ref()
                        .is_some_and(|all| all.contains(dialog.field))
                    {
                        dialog.answer = None;
                        pending_text::paste_failed(link);
                        continue;
                    }
                    link.battle_list_named(Some(&text.value().to_string()));
                }
            }
        }
        if focus.get().is_some_and(|focused| guard.allows(focused)) {
            focus.clear();
        }
        commands.entity(root).try_despawn();
    }
}

pub(in crate::bevy_shell::game_ui::hud) fn install(app: &mut App) {
    app.add_systems(Update, open)
        .add_observer(press)
        .add_systems(PostUpdate, update.after(bevy::text::EditableTextSystems));
}
