//! The existing NPC conversation owner shares the shop's one floating window.
use super::*;
use bevy::{input::keyboard::KeyboardInput, input_focus::FocusCause};
use oteryn_client_ui::npc_dialogue::DialoguePanel;
use oteryn_session::EntityRef;
mod history;
mod submission;
mod widgets;
pub(super) use widgets::{Widgets, build};
#[derive(Component)]
pub(super) struct Message(pub u64);
#[derive(Component, Clone)]
pub(super) struct Control {
    pub generation: u64,
    pub target: Option<EntityRef>,
    pub kind: Kind,
    pub lines: Vec<String>,
}
#[derive(Clone)]
pub(super) enum Kind {
    ChatMode,
    Send,
    Trade,
    Repair,
    Keyword(String),
}
#[derive(Default)]
pub(super) struct Ui {
    generation: Option<u64>,
    target: Option<EntityRef>,
    field: Option<Entity>,
    keywords: Vec<String>,
    lines: Vec<String>,
    feedback: String,
    pending: Option<submission::Pending>,
    focus: Option<Entity>,
    history: history::History,
}
pub(super) fn install(app: &mut App) {
    app.add_message::<KeyboardInput>()
        .add_systems(
            Update,
            (
                keyboard.before(super::project),
                escape
                    .after(crate::bevy_shell::input::route)
                    .before(super::menu::close),
            ),
        )
        .add_systems(
            PostUpdate,
            (
                submission::finish.after(bevy::text::EditableTextSystems),
                autofocus,
            ),
        );
}
/// Escape closes the window; an open menu of the shop takes the key first.
fn escape(
    owner: NonSend<HostOwner>,
    guard: ModalGuard,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    menu: Res<super::menu::OpenMenu>,
    panels: Query<Entity, With<Panel>>,
    mut state: ResMut<State>,
) {
    if !keys.is_some_and(|keys| keys.just_pressed(KeyCode::Escape))
        || menu.is_open()
        || owner.modal_active()
        || !panels.iter().any(|panel| guard.allows(panel))
    {
        return;
    }
    if let Some(play) = &owner.play {
        close(&play.link, &mut state);
    }
}
pub(super) fn close(link: &crate::play::PlayLink, state: &mut State) {
    state.sales.clear();
    link.npc_dialogue_close();
    state.selection = None;
    state.conversation = Ui::default();
}
fn set_text(editor: &mut EditableText, value: &str) {
    editor.pending_edits.clear();
    editor.pending_paste = None;
    editor.editor_mut().set_text(value);
    editor.queue_edit(bevy::text::TextEdit::TextEnd(false));
}
fn current(owner: &HostOwner, generation: u64, actor: EntityRef) -> Option<DialoguePanel> {
    if owner.generation() != generation || owner.modal_active() {
        return None;
    }
    let panel = owner.play.as_ref()?.link.npc_dialogue_panel();
    (panel.selected && panel.open && !panel.pending && panel.target == Some(actor)).then_some(panel)
}
fn activate(
    event: On<Activate>,
    controls: Query<&Control>,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
    mut fields: Query<&mut EditableText, With<Message>>,
    guard: ModalGuard,
) {
    if !guard.allows(event.entity) {
        return;
    }
    let Ok(control) = controls.get(event.entity) else {
        return;
    };
    let Some(actor) = control.target else {
        return;
    };
    let Some(panel) = current(&owner, control.generation, actor) else {
        return;
    };
    if panel.lines != control.lines {
        return;
    }
    let Some(widgets) = state.widgets.map(|widgets| widgets.conversation) else {
        return;
    };
    match &control.kind {
        Kind::ChatMode => {
            if let Some(play) = &owner.play {
                play.link.chat_console_mode();
            }
        }
        Kind::Send => submission::request(&owner, &mut state, event.entity, widgets.message, actor),
        Kind::Repair => {
            if let Some(play) = &owner.play {
                play.link.timed_item_open_repair(actor, &control.lines);
            }
        }
        Kind::Trade | Kind::Keyword(_) => {
            let text = match &control.kind {
                Kind::Trade => "trade",
                Kind::Keyword(word) if panel.keywords().contains(&word.as_str()) => word,
                _ => return,
            };
            state.pending = None;
            state.conversation.pending = None;
            if history::say(&owner, &mut state, actor, &control.lines, text)
                && let Ok(mut editor) = fields.get_mut(widgets.message)
            {
                set_text(&mut editor, "");
            }
        }
    }
}
fn keyboard(
    mut keys: MessageReader<KeyboardInput>,
    focus: Res<InputFocus>,
    fields: Query<&Message>,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
    guard: ModalGuard,
) {
    if keys.is_empty() {
        return;
    }
    let Some(entity) = focus.get().filter(|entity| guard.allows(*entity)) else {
        keys.clear();
        return;
    };
    let Ok(field) = fields.get(entity) else {
        keys.clear();
        return;
    };
    let Some(actor) = state.conversation.target else {
        keys.clear();
        return;
    };
    if current(&owner, field.0, actor).is_none() {
        keys.clear();
        return;
    }
    for key in keys.read() {
        if key.state == bevy::input::ButtonState::Pressed
            && !key.repeat
            && matches!(key.key_code, KeyCode::Enter | KeyCode::NumpadEnter)
        {
            submission::request(&owner, &mut state, entity, entity, actor);
        }
    }
}
// A single retained dialogue projects into the existing NPC frame and two hidden trade regions.
#[allow(clippy::too_many_arguments)]
pub(super) fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    mut state: ResMut<State>,
    mut fields: Query<&mut EditableText, With<Message>>,
    mut nodes: Query<&mut Node>,
    mut text: Query<&mut Text>,
    children: Query<&Children>,
    mut focus: ResMut<InputFocus>,
    parents: Query<&ChildOf>,
) {
    let Some(root) = state.widgets else {
        state.conversation = Ui::default();
        return;
    };
    let Some(play) = &owner.play else {
        state.conversation = Ui::default();
        return;
    };
    let dialogue = play.link.npc_dialogue_panel();
    let shop_visible = play.link.npc_shop_is_open();
    for region in [root.trade, root.shop_controls] {
        if let Ok(mut node) = nodes.get_mut(region) {
            let display = if shop_visible {
                Display::Flex
            } else {
                Display::None
            };
            if node.display != display {
                node.display = display;
            }
        }
    }
    let widgets = root.conversation;
    use oteryn_client_ui::chat::ComposerMode;
    let mode = play.link.npc_chat_mode();
    let enabled = mode != ComposerMode::Off;
    for e in [widgets.message, widgets.send] {
        if enabled {
            commands.entity(e).remove::<bevy::ui::InteractionDisabled>();
        } else {
            commands.entity(e).try_insert(bevy::ui::InteractionDisabled);
        }
    }
    if !enabled && focus.get() == Some(widgets.message) {
        focus.clear();
    }
    if let Ok(children) = children.get(widgets.chat_mode)
        && let Some(caption) = children.first()
        && let Ok(mut caption) = text.get_mut(*caption)
    {
        let value = match mode {
            ComposerMode::On | ComposerMode::Temporary => "Chat on",
            ComposerMode::Auto => "Chat auto",
            ComposerMode::Off => "Chat off",
        };
        if caption.0 != value {
            caption.0 = value.into();
        }
    }
    let visible = dialogue.selected && dialogue.visible();
    if let Ok(mut node) = nodes.get_mut(widgets.controls) {
        let display = if visible && dialogue.target.is_some() {
            Display::Flex
        } else {
            Display::None
        };
        if node.display != display {
            node.display = display;
        }
    }
    if let Ok(mut node) = nodes.get_mut(widgets.repair) {
        let display = if visible
            && dialogue
                .target
                .is_some_and(|target| play.link.timed_item_repair_available(target))
        {
            Display::Flex
        } else {
            Display::None
        };
        if node.display != display {
            node.display = display;
        }
    }
    let generation = owner.generation();
    let changed = state.conversation.generation != Some(generation)
        || state.conversation.target != dialogue.target
        || state.conversation.field != Some(widgets.message);
    if changed {
        state.conversation = Ui {
            generation: Some(generation),
            target: dialogue.target,
            field: Some(widgets.message),
            focus: (enabled && visible).then_some(widgets.message),
            // The last words stay after the NPC ended the conversation.
            history: std::mem::take(&mut state.conversation.history),
            ..default()
        };
        if let Some(actor) = dialogue.target {
            state
                .conversation
                .history
                .open(play, actor, &dialogue.lines);
        }
        if let Ok(mut editor) = fields.get_mut(widgets.message) {
            set_text(&mut editor, "");
        }
    }
    let context_changed = changed || state.conversation.lines != dialogue.lines;
    if context_changed {
        state.conversation.lines.clone_from(&dialogue.lines);
        for (entity, kind) in [
            (widgets.send, Kind::Send),
            (widgets.trade, Kind::Trade),
            (widgets.repair, Kind::Repair),
            (widgets.chat_mode, Kind::ChatMode),
        ] {
            commands.entity(entity).try_insert(Control {
                generation,
                target: dialogue.target,
                kind,
                lines: dialogue.lines.clone(),
            });
        }
    }
    let words: Vec<String> = if visible {
        dialogue.keywords().into_iter().map(str::to_owned).collect()
    } else {
        Vec::new()
    };
    if context_changed || words != state.conversation.keywords {
        commands.entity(widgets.keywords).despawn_children();
        if let Some(actor) = dialogue.target {
            widgets::keywords(
                &mut commands,
                &skins,
                widgets.keywords,
                generation,
                actor,
                &words,
                &dialogue.lines,
            );
        }
        state.conversation.keywords = words;
    }
    if visible
        && state
            .conversation
            .history
            .follow(&play.link, dialogue.feedback.as_deref())
    {
        state
            .conversation
            .history
            .draw(&mut commands, &skins, widgets.transcript);
        // The newest line is shown; the layout clamps the offset to the real end.
        if let Ok(parent) = parents.get(widgets.transcript) {
            commands
                .entity(parent.parent())
                .try_insert(bevy::ui::ScrollPosition(Vec2::new(0., 1_000_000.)));
        }
    }
    let progress = if !state.conversation.feedback.is_empty() {
        state.conversation.feedback.as_str()
    } else if state.conversation.pending.is_some() {
        "Waiting for text input…"
    } else if dialogue.pending {
        "Waiting for NPC…"
    } else {
        ""
    };
    if let Ok(mut caption) = text.get_mut(widgets.progress)
        && caption.0 != progress
    {
        caption.0 = progress.into();
    }
}
fn autofocus(mut state: ResMut<State>, mut focus: ResMut<InputFocus>, guard: ModalGuard) {
    if let Some(entity) = state.conversation.focus.take()
        && guard.allows(entity)
    {
        focus.set(entity, FocusCause::Navigated);
    }
}
