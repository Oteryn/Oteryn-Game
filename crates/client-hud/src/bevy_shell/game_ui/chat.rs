//! Interactive console projected from the retained chat owner; no local message echoes.
use super::modal::ModalGuard;
use super::{
    super::{owner::HostOwner, ui::Skins},
    GameRegions,
};
use crate::bevy_shell::gameplay_dialogs::scale::{Module, ModuleScale};
use crate::bevy_shell::hints::Hint;
use bevy::{
    input::mouse::MouseWheel,
    input_focus::{FocusCause, InputFocus},
    prelude::*,
    text::EditableText,
    ui::InteractionDisabled,
};
use oteryn_client_ui::chat::{ChannelEntry, ComposerMode, ConsoleTab, Mode};
use oteryn_client_ui_bevy as source;

mod channels;
pub mod commands;
mod console_clicks;
pub mod history;
mod keys;
#[cfg(test)]
mod layout_tests;
mod second_tab;
mod skin;
pub mod submission;
mod tab_drag;
pub mod widgets;

#[cfg(any(test, feature = "test-support"))]
pub use widgets::fixture_transcript_text;

#[derive(Resource)]
pub struct ChatState {
    pub generation: Option<u64>,
    pub mode: Mode,
    pub tabs: Vec<commands::Tab>,
    pub labels: Vec<String>,
    pub focus: bool,
    pub value: String,
    /// The console's count of ended drafts that the message editor has followed.
    pub drafts: u64,
    pub pending: Option<submission::Pending>,
    pub history: SentHistory,
    /// The sent lines the server has not answered yet, oldest first.
    pub awaiting: Vec<submission::Awaiting>,
    pub rows: Vec<widgets::RenderedRow>,
    pub row_entities: Vec<Entity>,
    pub source: Option<(u64, ConsoleTab, Option<oteryn_client_ui::chat::ChannelTab>)>,
    pub npc_target: Option<oteryn_session::EntityRef>,
    /// The NPCs that spoke in this session; one that left the view stays an NPC in the log.
    pub npcs: Vec<oteryn_session::ChatSpeaker>,
    /// Whether a second pane shows one of the tabs.
    pub mirroring: bool,
    /// The name of the tab in the second pane.
    pub second: Option<String>,
    pub menu: Option<Entity>,
    /// The highlighted entry of the channel dialog. Its row number can change under it.
    pub chosen: Option<ChannelEntry>,
}
impl Default for ChatState {
    fn default() -> Self {
        Self {
            generation: None,
            mode: Mode::Say,
            tabs: Vec::new(),
            labels: Vec::new(),
            focus: false,
            value: String::new(),
            drafts: 0,
            pending: None,
            history: default(),
            awaiting: Vec::new(),
            rows: Vec::new(),
            row_entities: Vec::new(),
            source: None,
            npc_target: None,
            npcs: Vec::new(),
            mirroring: false,
            second: None,
            menu: None,
            chosen: None,
        }
    }
}
impl ChatState {
    /// Notes the NPCs in view that said one of the lines.
    fn meet_npcs(&mut self, lines: &[oteryn_session::ChatLine], view: &crate::play::PlayView) {
        for line in lines {
            if let oteryn_session::ChatLine::Local { speaker, .. } = line
                && !self.npcs.contains(speaker)
                && view.is_npc(speaker.identity, speaker.generation.get())
            {
                self.npcs.push(*speaker);
            }
        }
    }
}
use history::SentHistory;
use submission::{install_history, request};
#[derive(Component)]
pub struct ChatRoot;
#[derive(Component)]
pub struct Tabs;
#[derive(Component)]
pub struct UnreadTab;
/// The tab bar: scroll buttons, the tabs, and the channel list and close buttons.
#[derive(Component)]
struct TabRow;
/// The input row: mode button, text field and Chat On/Off.
#[derive(Component)]
pub struct ComposeRow;
#[derive(Component)]
pub struct Transcript;
#[derive(Component)]
pub struct TranscriptRoot;
#[derive(Component)]
pub struct HistoryScroll;
/// The read-only copy of one console tab beside the transcript.
#[derive(Component)]
pub struct MirrorPane;
#[derive(Component)]
pub struct MirrorText;
#[derive(Component)]
pub struct ModeButton;
#[derive(Component)]
pub struct ChatModeButton;
#[derive(Component, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Message,
    Recipient,
}
#[derive(Clone)]
pub enum Action {
    ComposerMode,
    Mode,
    Link(widgets::ChatLink),
    PreviousTab,
    NextTab,
    Channels,
    Close,
    Conversation,
    ChannelCancel,
    Tab(commands::Tab),
    Entry(ChannelEntry),
}
#[derive(Component)]
pub struct Control {
    pub action: Action,
    pub generation: u64,
}

pub fn install(app: &mut App) {
    app.init_resource::<crate::bevy_shell::game_ui::clipboard_writer::ClipboardWriter>();
    app.init_resource::<ChatState>()
        .init_resource::<bevy::clipboard::Clipboard>()
        .add_systems(Startup, widgets::setup.after(super::setup))
        .add_systems(PostStartup, skin::attach)
        .add_systems(
            PreUpdate,
            settle_scroll
                .run_if(wheel_turned)
                .before(bevy::picking::PickingSystems::Hover),
        )
        .add_systems(Last, skin::update.after(widgets::overflow_colors))
        .add_systems(
            Update,
            (
                keyboard,
                submission::insert_text,
                project,
                mirror,
                second_tab::update,
                widgets::tab_colors,
                widgets::tools,
                widgets::placeholder,
                widgets::composer_feedback,
                widgets::auto_release,
                keys::hold_focus,
            )
                .chain(),
        )
        .add_systems(
            PostUpdate,
            submission::finish.after(bevy::text::EditableTextSystems),
        )
        // Update arrow captions after UI layout and the shared button caption styling.
        .add_systems(Last, (widgets::overflow_colors, widgets::reveal_tab));
    widgets::copy_link::install(app);
    widgets::messages::install(app);
    keys::install(app);
    install_history(app);
    channels::install(app);
}
pub fn set_text(text: &mut EditableText, value: &str) {
    text.pending_edits.clear();
    text.pending_paste = None;
    text.editor_mut().set_text(value);
    text.queue_edit(bevy::text::TextEdit::TextEnd(false));
}

/// Empties the message field, as OTClient does when the chat is turned off.
fn clear_message(fields: &mut Query<(Entity, &Field, &mut EditableText), Without<Transcript>>) {
    for (_, field, mut text) in fields {
        if *field == Field::Message {
            set_text(&mut text, "");
        }
    }
}

/// The held keys, the menus of the shared popup and what closes them.
pub type MenuKeys<'w, 's> = (
    Option<Res<'w, ButtonInput<KeyCode>>>,
    Query<'w, 's, (), With<super::hud_panes::context_menu::CursorAnchor>>,
    Commands<'w, 's>,
);

pub fn keyboard(
    mut keys: MessageReader<bevy::input::keyboard::KeyboardInput>,
    mut focus: ResMut<InputFocus>,
    mut fields: Query<(Entity, &Field, &mut EditableText), Without<Transcript>>,
    owner: NonSend<HostOwner>,
    mut state: ResMut<ChatState>,
    guard: ModalGuard,
    (pressed, layers, mut commands): MenuKeys<'_, '_>,
) {
    // A menu that the shared popup closed gives the keyboard back.
    if state.menu.is_some_and(|menu| !layers.contains(menu)) {
        state.menu = None;
    }
    if let Some(menu) = state.menu {
        if !owner.modal_active() && guard.allows(menu) {
            if keys.read().any(|key| {
                key.key_code == KeyCode::Escape
                    && key.state == bevy::input::ButtonState::Pressed
                    && !key.repeat
            }) {
                commands.entity(menu).try_despawn();
                state.menu = None;
            }
        } else {
            keys.clear();
        }
        return;
    }
    if !guard.allows_focus(focus.get()) {
        keys.clear();
        return;
    }
    let Some(play) = &owner.play else {
        keys.clear();
        return;
    };
    // The channel dialog works above the open options, too.
    let picking = play.link.chat_panel().console.dialog.open;
    if owner.input_locked()
        || owner.modal_active() && !picking
        || state.generation != Some(owner.generation())
    {
        keys.clear();
        return;
    }
    for key in keys.read() {
        // The sent lines scroll while Shift and the arrow are held.
        if key.state != bevy::input::ButtonState::Pressed
            || key.repeat && !matches!(key.key_code, KeyCode::ArrowUp | KeyCode::ArrowDown)
        {
            continue;
        }
        let focused = focus.get();
        match key.key_code {
            // Escape closes the front window or floating pane first; the typed text stays.
            KeyCode::Escape
                if guard.window_open() || guard.float_takes_escape(focused).is_some() => {}
            KeyCode::Escape => {
                let console = play.link.chat_panel().console;
                state.pending = None;
                if focused.is_some_and(|entity| fields.contains(entity)) {
                    focus.clear();
                }
                if console.dialog.open {
                    play.link.chat_channel_dialog_cancel();
                } else if matches!(console.mode, ComposerMode::On | ComposerMode::Temporary) {
                    // Escape turns the chat off, so that the letters walk again.
                    play.link.chat_set_mode(ComposerMode::Off);
                    clear_message(&mut fields);
                }
            }
            // The chat field of OTClient clears its line with Ctrl+A.
            KeyCode::KeyA
                if pressed.as_ref().is_some_and(|keys| {
                    keys.any_pressed([KeyCode::ControlLeft, KeyCode::ControlRight])
                        && !keys.any_pressed([
                            KeyCode::ShiftLeft,
                            KeyCode::ShiftRight,
                            KeyCode::AltLeft,
                            KeyCode::AltRight,
                        ])
                }) =>
            {
                if let Some(entity) = focused
                    && let Ok((_, Field::Message, mut text)) = fields.get_mut(entity)
                {
                    set_text(&mut text, "");
                }
            }
            KeyCode::Enter | KeyCode::NumpadEnter => {
                // A clicked transcript row is no input: Enter returns to the composer.
                let focused = focused.filter(|entity| !state.row_entities.contains(entity));
                if let Some(entity) = focused {
                    if let Ok((_, field, mut text)) = fields.get_mut(entity) {
                        // This Enter belongs to the input method.
                        if text.is_composing() {
                            continue;
                        }
                        request(&owner, &mut state, entity, *field, &mut text, false);
                        // Chat Auto: sending hands the keyboard back to the game.
                        if *field == Field::Message
                            && state.pending.is_none()
                            && play.link.chat_panel().console.mode == ComposerMode::Auto
                        {
                            focus.clear();
                        }
                    }
                } else if play.link.chat_panel().console.can_send() {
                    for (entity, field, _) in &fields {
                        if *field == Field::Message {
                            focus.set(entity, FocusCause::Navigated);
                            break;
                        }
                    }
                }
            }
            KeyCode::ArrowUp | KeyCode::ArrowDown
                if pressed.as_ref().is_some_and(|keys| {
                    // Shift alone; with another modifier the key is the player's own hotkey.
                    keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight])
                        && !keys.any_pressed([
                            KeyCode::ControlLeft,
                            KeyCode::ControlRight,
                            KeyCode::AltLeft,
                            KeyCode::AltRight,
                            KeyCode::SuperLeft,
                            KeyCode::SuperRight,
                        ])
                }) =>
            {
                if state.pending.is_none()
                    && let Some(entity) = focused
                    && let Ok((_, Field::Message, mut text)) = fields.get_mut(entity)
                    && !crate::bevy_shell::pending_text::editing(&text)
                {
                    state
                        .history
                        .navigate(key.key_code == KeyCode::ArrowUp, &mut text);
                }
            }
            _ => {}
        }
    }
}

type MirrorPanes<'w, 's> = Query<
    'w,
    's,
    (
        &'static mut Node,
        &'static ComputedNode,
        &'static mut ScrollPosition,
    ),
    (With<MirrorPane>, Without<HistoryScroll>),
>;

type MirrorTarget = (u64, ConsoleTab, Option<oteryn_client_ui::chat::ChannelTab>);

/// What the read-only copy of a tab shows now.
#[derive(Default)]
struct Mirrored {
    target: Option<MirrorTarget>,
    panel: Option<oteryn_client_ui::chat::ChatPanel>,
    npcs: usize,
    rows: Vec<widgets::RenderedRow>,
}

/// Shows the mirrored tab's live transcript, or hides the pane when nothing is mirrored.
/// The copy takes the right half of the console and the original transcript keeps the
/// other, so neither covers the other and each scrolls within its own width.
fn mirror(
    owner: NonSend<HostOwner>,
    (mut commands, skins, state): (Commands, Res<Skins>, Option<Res<ChatState>>),
    scale: Option<Res<ModuleScale>>,
    mut panes: MirrorPanes<'_, '_>,
    mut histories: Query<&mut Node, (With<HistoryScroll>, Without<MirrorPane>)>,
    texts: Query<Entity, With<MirrorText>>,
    mut shown: Local<Mirrored>,
) {
    let panel = owner
        .play
        .as_ref()
        // The panel is a copy of the whole transcript.
        .filter(|_| state.as_ref().is_some_and(|state| state.mirroring))
        .map(|play| play.link.chat_transcript().0)
        .filter(|panel| panel.open);
    let target = panel.as_ref().and_then(|panel| {
        let console = &panel.console;
        let tab = console.mirror?;
        Some((owner.generation(), tab, console.mirror_channel.clone()))
    });
    let open = target.is_some();
    let retargeted = shown.target != target;
    let display = if open { Display::Flex } else { Display::None };
    // The pane lies between the tab and input rows, which follow the chat module's scale.
    let factor = scale.map_or(1., |scale| scale.get(Module::Chat));
    let (top, bottom) = (
        px(widgets::TAB_HEIGHT * factor + widgets::BUFFER_GAP),
        px(widgets::INPUT_TOP + widgets::INPUT_HEIGHT * factor + widgets::INPUT_BOTTOM),
    );
    for (mut node, _, _) in &mut panes {
        if node.display != display {
            node.display = display;
        }
        if node.top != top || node.bottom != bottom {
            node.top = top;
            node.bottom = bottom;
        }
    }
    let width = percent(if open { 50. } else { 100. });
    for mut node in &mut histories {
        if node.width != width {
            node.width = width;
        }
    }
    let npcs = state.as_ref().map_or(&[][..], |state| &state.npcs);
    if !retargeted && (!open || (shown.panel == panel && shown.npcs == npcs.len())) {
        return;
    }
    let rows = match (&panel, &target) {
        (Some(panel), Some((_, tab, channel))) => {
            let mut view = panel.clone();
            view.console.tab = *tab;
            view.console.current.clone_from(channel);
            widgets::spoken_rows(&view, npcs)
        }
        _ => Vec::new(),
    };
    let changed = retargeted || shown.rows != rows;
    if changed {
        for parent in &texts {
            commands.entity(parent).despawn_children();
            for row in &rows {
                let entity = widgets::mirror_row(&mut commands, &skins, owner.generation(), row);
                commands.entity(parent).add_child(entity);
            }
        }
        for (_, node, mut position) in &mut panes {
            if retargeted || at_end(node, &position) {
                position.y = 1_000_000.;
            }
        }
    }
    *shown = Mirrored {
        target,
        panel,
        npcs: npcs.len(),
        rows,
    };
}

/// Whether a scrolled log shows its last line.
fn at_end(node: &ComputedNode, position: &ScrollPosition) -> bool {
    position.y >= end(node) - 3.
}

/// The scroll position of a log that shows its last line.
pub fn end(node: &ComputedNode) -> f32 {
    ((node.content_size().y - node.size().y) * node.inverse_scale_factor).max(0.)
}

fn wheel_turned(wheel: Option<Res<Messages<MouseWheel>>>) -> bool {
    wheel.is_some_and(|wheel| !wheel.is_empty())
}

type ScrolledLog = Or<(With<HistoryScroll>, With<MirrorPane>)>;

/// A log that follows its last line has a position past its end. The wheel moves it from
/// that position, so it returns to the end first.
fn settle_scroll(mut logs: Query<(&ComputedNode, &mut ScrollPosition), ScrolledLog>) {
    for (node, mut position) in &mut logs {
        let end = end(node);
        if position.y > end {
            position.y = end;
        }
    }
}

// Queries describe independent retained console widgets, not separate chat owners.
#[allow(clippy::too_many_arguments)]
pub fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    mut state: ResMut<ChatState>,
    mut previous: Local<Option<oteryn_client_ui::chat::ChatPanel>>,
    mut fields: Query<(Entity, &Field, &mut EditableText), Without<Transcript>>,
    mut focus: ResMut<InputFocus>,
    transcripts: Query<Entity, With<TranscriptRoot>>,
    mut captions: Query<&mut Text, Without<Transcript>>,
    mode_buttons: Query<&Children, With<ModeButton>>,
    mut icons: Query<&mut crate::bevy_shell::gameplay_dialogs::art::ArtIcon>,
    mut chat_mode_buttons: Query<(&Children, &mut Hint), With<ChatModeButton>>,
    (guard, locked): (ModalGuard, Query<(), With<InteractionDisabled>>),
    tabs: Query<Entity, With<Tabs>>,
    controls: Query<(Entity, &Control, Has<UnreadTab>, Has<bevy::ui::Checked>)>,
    mut scroll: Query<(&ComputedNode, &mut ScrollPosition), With<HistoryScroll>>,
) {
    let Some(play) = &owner.play else {
        *previous = None;
        if let Some(menu) = state.menu.take() {
            commands.entity(menu).try_despawn();
        }
        if state.generation.take().is_some() {
            for (entity, _, mut text) in &mut fields {
                set_text(&mut text, "");
                if focus.get() == Some(entity) {
                    focus.clear();
                }
            }
            state.value.clear();
            state
                .history
                .save(owner.settings.sent_lines_path().as_deref());
            state.history.leave();
            state.awaiting.clear();
            state.focus = false;
        }
        return;
    };
    if state.generation != Some(owner.generation()) {
        *previous = None;
        state.generation = Some(owner.generation());
        state.mode = Mode::Say;
        state.focus = false;
        state.value.clear();
        state
            .history
            .load(owner.settings.sent_lines_path().as_deref());
        state.history.leave();
        state.awaiting.clear();
        state.tabs.clear();
        state.npcs.clear();
        state.rows.clear();
        if let Some(menu) = state.menu.take() {
            commands.entity(menu).try_despawn();
        }
        for (entity, _, mut text) in &mut fields {
            set_text(&mut text, "");
            if focus.get() == Some(entity) {
                focus.clear();
            }
        }
        play.link.open_chat();
        channels::open_saved_local_tabs(
            &play.link,
            owner.settings.preferences.console.local_channels,
        );
    }
    let (panel, npc_target) = play.link.chat_transcript();
    state.npc_target = npc_target;
    state.mirroring = panel.open && panel.console.mirror.is_some();
    if state.drafts != panel.console.drafts {
        state.drafts = panel.console.drafts;
        state.pending.take_if(|pending| pending.is_message());
        state.history.leave();
        for (_, field, mut text) in &mut fields {
            if *field == Field::Message {
                set_text(&mut text, "");
            }
        }
    }
    let mut changed = false;
    let switched = previous.as_ref().is_some_and(|old| {
        old.console.tab != panel.console.tab || old.console.current != panel.console.current
    });
    let met = state.npcs.len();
    state.meet_npcs(&panel.lines, &play.view);
    // Cache only the last projection; all edits and commands still belong to PlayLink.
    if previous.as_ref() != Some(&panel) || state.npcs.len() != met {
        state.source = Some((
            panel.scope,
            panel.console.tab,
            panel.console.current.clone(),
        ));
        let rows = widgets::spoken_rows(&panel, &state.npcs);
        if state.rows != rows {
            // Lines that stay keep their widget, and with it their marked text.
            let gone = if switched || state.row_entities.len() != state.rows.len() {
                state.rows.len()
            } else {
                (0..state.rows.len())
                    .find(|gone| rows.starts_with(&state.rows[*gone..]))
                    .unwrap_or(state.rows.len())
            };
            let kept = state.rows.len() - gone;
            for parent in &transcripts {
                if kept == 0 {
                    commands.entity(parent).despawn_children();
                    if focus
                        .get()
                        .is_some_and(|entity| state.row_entities.contains(&entity))
                    {
                        focus.clear();
                    }
                    state.row_entities.clear();
                } else {
                    for entity in state.row_entities.drain(..gone).collect::<Vec<_>>() {
                        if focus.get() == Some(entity) {
                            focus.clear();
                        }
                        commands.entity(entity).despawn();
                    }
                }
                for row in &rows[kept..] {
                    let entity =
                        widgets::message_row(&mut commands, &skins, owner.generation(), row);
                    commands.entity(parent).add_child(entity);
                    state.row_entities.push(entity);
                }
            }
            state.rows = rows;
            changed = true;
        }
    }
    // Follow new messages only when the user was already at the end of the log. Another tab
    // starts at its end.
    if changed || switched {
        for (node, mut position) in &mut scroll {
            if switched || at_end(node, &position) {
                position.y = 1_000_000.;
            }
        }
    }
    let pl =
        oteryn_client_ui::localization::current() == oteryn_client_ui::localization::Language::Pl;
    let composer_mode = match panel.console.mode {
        ComposerMode::On => {
            if pl {
                "Czat wł."
            } else {
                "Chat On"
            }
        }
        ComposerMode::Temporary => {
            if pl {
                "Czat wł.*"
            } else {
                "Chat On*"
            }
        }
        ComposerMode::Auto => {
            if pl {
                "Czat auto"
            } else {
                "Chat Auto"
            }
        }
        ComposerMode::Off => {
            if pl {
                "Czat wył."
            } else {
                "Chat Off"
            }
        }
    };
    let mode_hint = if panel.console.mode == ComposerMode::Off {
        oteryn_client_ui::tr!("Enable chat mode")
    } else {
        oteryn_client_ui::tr!("Disable chat mode, allow to walk using WASD")
    };
    for (children, mut hint) in &mut chat_mode_buttons {
        Hint::show(&mut hint, mode_hint);
        for child in children {
            if let Ok(mut text) = captions.get_mut(*child)
                && text.0 != composer_mode
            {
                text.0 = composer_mode.into();
            }
        }
    }
    let mode = widgets::mode_art(state.mode);
    for children in &mode_buttons {
        for child in children {
            if let Ok(mut icon) = icons.get_mut(*child)
                && icon.0 != mode
            {
                icon.0 = mode;
            }
        }
    }
    // Local Chat is the one fixed tab; opened channels follow it.
    let mut current_tabs = vec![commands::Tab::Fixed(ConsoleTab::All)];
    current_tabs.extend(
        panel
            .console
            .channels
            .iter()
            .cloned()
            .map(commands::Tab::Channel),
    );
    let labels = panel.console.tab_labels();
    let second = panel.console.mirror.and_then(|_| {
        let shown = panel.console.mirror_channel.clone();
        let tab = shown.map_or(
            commands::Tab::Fixed(ConsoleTab::All),
            commands::Tab::Channel,
        );
        let place = current_tabs.iter().position(|other| *other == tab)?;
        labels.get(place).cloned()
    });
    if state.second != second {
        state.second = second;
    }
    let selected = |tab: &commands::Tab| match tab {
        commands::Tab::Fixed(tab) => panel.console.current.is_none() && panel.console.tab == *tab,
        commands::Tab::Channel(tab) => panel.console.current.as_ref() == Some(tab),
    };
    let unread = |tab: &commands::Tab| match tab {
        commands::Tab::Fixed(_) => panel.console.tab_unread(None),
        commands::Tab::Channel(tab) => panel.console.tab_unread(Some(tab)),
    };
    let rebuilding = state.tabs != current_tabs || state.labels != labels;
    if rebuilding {
        for parent in &tabs {
            commands.entity(parent).despawn_children();
            for (tab, label) in current_tabs.iter().zip(&labels) {
                let layout = widgets::tab_layout(label);
                let width = layout.1.size.x;
                let button = widgets::button(
                    &mut commands,
                    &skins,
                    label,
                    width,
                    Action::Tab(tab.clone()),
                    owner.generation(),
                );
                commands
                    .entity(button)
                    .try_insert((layout, crate::bevy_shell::local_art::skin::ButtonColor::Tab))
                    .observe(super::hud_panes::context_menu::left_only)
                    .observe(widgets::messages::tab_menu)
                    .observe(tab_drag::dropped);
                if selected(tab) {
                    commands.entity(button).try_insert(bevy::ui::Checked);
                }
                if unread(tab) {
                    commands.entity(button).try_insert(UnreadTab);
                }
                commands.entity(parent).add_child(button);
            }
        }
        state.tabs = current_tabs;
        state.labels = labels;
    }
    if !rebuilding {
        // Old tab entities are already queued for deletion when the channel list changes.
        for (entity, control, was_unread, was_selected) in &controls {
            if let Action::Tab(tab) = &control.action {
                match (selected(tab), was_selected) {
                    (true, false) => {
                        commands.entity(entity).try_insert(bevy::ui::Checked);
                    }
                    (false, true) => {
                        commands.entity(entity).remove::<bevy::ui::Checked>();
                    }
                    _ => {}
                }
                match (unread(tab), was_unread) {
                    (true, false) => {
                        commands.entity(entity).try_insert(UnreadTab);
                    }
                    (false, true) => {
                        commands.entity(entity).remove::<UnreadTab>();
                    }
                    _ => continue,
                }
            }
        }
    }
    for (entity, field, text) in &mut fields {
        let disabled = match field {
            Field::Message => owner.modal_active() || !panel.console.accepts_input(),
            // The channel dialog works above the open options, too.
            Field::Recipient => owner.input_locked() || !panel.console.dialog.open,
        };
        if disabled {
            if !locked.contains(entity) {
                commands.entity(entity).try_insert(InteractionDisabled);
            }
            if focus.get() == Some(entity) {
                focus.clear();
            }
        } else if locked.contains(entity) {
            commands.entity(entity).remove::<InteractionDisabled>();
        }
        if *field == Field::Message {
            let focused = focus.get() == Some(entity) && !disabled && guard.allows(entity);
            // Chat Auto hands the keyboard to the chat only while the input holds the focus.
            if panel.console.mode == ComposerMode::Auto && panel.console.auto_focus != focused {
                play.link.chat_auto_focus(focused);
            }
            if text.value() != state.value.as_str() || state.focus != focused {
                state.value = text.value().to_string();
                state.focus = focused;
            }
            // Poll unchanged input too so a rate-limited typing start can retry.
            play.link.chat_composer(focused, state.value.clone());
        }
    }
    *previous = Some(panel);
}
