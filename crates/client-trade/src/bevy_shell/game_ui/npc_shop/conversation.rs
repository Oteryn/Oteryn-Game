//! The existing NPC conversation owner shares the shop's one floating window.
use super::*;
use bevy::input::keyboard::KeyboardInput;
use oteryn_client_ui::npc_dialogue::DialoguePanel;
use oteryn_session::EntityRef;
mod history;
mod menu;
mod submission;
pub mod widgets;
#[cfg(any(test, feature = "test-support"))]
pub use menu::Copied;
pub use widgets::{Widgets, build};
#[derive(Component)]
pub struct Message(pub u64);
#[derive(Component, Clone)]
pub struct Control {
    pub generation: u64,
    pub target: Option<EntityRef>,
    pub kind: Kind,
    pub lines: Vec<String>,
}
#[derive(Clone)]
pub enum Kind {
    ChatMode,
    Repair,
    Keyword(String),
}
#[derive(Default)]
pub struct Ui {
    pub generation: Option<u64>,
    target: Option<EntityRef>,
    field: Option<Entity>,
    /// The words of the row of pictures.
    signs: Vec<&'static str>,
    /// What the NPC of this conversation offers, from its keywords and its trade.
    services: std::collections::BTreeSet<widgets::Service>,
    lines: Vec<String>,
    feedback: String,
    pending: Option<submission::Pending>,
    history: history::History,
}
impl Ui {
    /// Why the last words were not said.
    pub fn feedback(&self) -> &str {
        &self.feedback
    }
    pub(super) fn clear_feedback(&mut self) {
        self.feedback.clear();
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn lines(&self) -> &[String] {
        &self.lines
    }
}
pub fn install(app: &mut App) {
    app.add_message::<KeyboardInput>()
        .add_systems(
            Update,
            (
                keyboard.before(super::project),
                escape.after(crate::bevy_shell::input::RouteInput),
            ),
        )
        .add_systems(
            PostUpdate,
            submission::finish.after(bevy::text::EditableTextSystems),
        );
}
/// Escape closes the window; an open menu fences the window and takes the key first. Every
/// ordinary window stands in front of this one, so the key closes that window alone.
fn escape(
    owner: NonSend<HostOwner>,
    guard: ModalGuard,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    panels: Query<Entity, With<Panel>>,
    mut state: ResMut<State>,
) {
    if !keys.is_some_and(|keys| keys.just_pressed(KeyCode::Escape))
        || owner.input_locked()
        || guard.window_open()
        || !panels.iter().any(|panel| guard.allows(panel))
    {
        return;
    }
    if let Some(play) = &owner.play {
        close(&play.link, &mut state);
    }
}
pub fn close(link: &crate::play::PlayLink, state: &mut State) {
    state.stop_sales();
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
    if owner.generation() != generation || owner.input_locked() {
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
        Kind::Repair => {
            if let Some(play) = &owner.play {
                play.link.timed_item_open_repair(actor, &control.lines);
            }
        }
        Kind::Keyword(word) => {
            if !state.conversation.signs.contains(&word.as_str()) {
                return;
            }
            state.pending = None;
            state.conversation.pending = None;
            if history::say(&owner, &mut state, actor, &control.lines, word)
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
pub fn project(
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
    if let Ok(mut node) = nodes.get_mut(root.trade) {
        frame::show(&mut node, shop_visible);
    }
    let widgets = root.conversation;
    use oteryn_client_ui::chat::ComposerMode;
    let mode = play.link.npc_chat_mode();
    let enabled = mode != ComposerMode::Off;
    if enabled {
        commands
            .entity(widgets.message)
            .remove::<bevy::ui::InteractionDisabled>();
    } else {
        commands
            .entity(widgets.message)
            .try_insert(bevy::ui::InteractionDisabled);
    }
    if !enabled && focus.get() == Some(widgets.message) {
        focus.clear();
    }
    if let Ok(children) = children.get(widgets.chat_mode)
        && let Some(caption) = children.first()
        && let Ok(mut caption) = text.get_mut(*caption)
    {
        let value = match mode {
            ComposerMode::On | ComposerMode::Temporary => context_caption("Chat on", "Czat wł."),
            ComposerMode::Auto => context_caption("Chat auto", "Czat auto"),
            ComposerMode::Off => context_caption("Chat off", "Czat wył."),
        };
        if caption.0 != value {
            caption.0 = value.into();
        }
    }
    let visible = dialogue.selected && dialogue.visible();
    if let Ok(mut node) = nodes.get_mut(widgets.controls) {
        frame::show(&mut node, visible && dialogue.target.is_some());
    }
    if let Ok(mut node) = nodes.get_mut(widgets.repair) {
        let offered = dialogue
            .target
            .is_some_and(|target| play.link.timed_item_repair_available(target));
        frame::show(&mut node, visible && offered);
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
    let signs = if visible && dialogue.target.is_some() {
        let services = &mut state.conversation.services;
        services.extend(widgets::services(&dialogue.keywords()));
        if shop_visible {
            services.insert(widgets::Service::Trade);
        }
        widgets::signs(services)
    } else {
        Vec::new()
    };
    if context_changed || signs != state.conversation.signs {
        commands.entity(widgets.keywords).despawn_children();
        if let Some(actor) = dialogue.target {
            widgets::keywords(
                &mut commands,
                &skins,
                widgets.keywords,
                generation,
                actor,
                &signs,
                &dialogue.lines,
            );
        }
        state.conversation.signs = signs;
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
    let progress = if state.conversation.pending.is_some() {
        context_caption("Waiting for text input…", "Oczekiwanie na tekst…")
    } else if dialogue.pending {
        context_caption("Waiting for NPC…", "NPC odpowiada…")
    } else {
        ""
    };
    if let Ok(mut caption) = text.get_mut(widgets.progress)
        && caption.0 != progress
    {
        caption.0 = progress.into();
    }
}
