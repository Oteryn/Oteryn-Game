use super::*;
use bevy::input_focus::tab_navigation::TabGroup;
use bevy::ui_widgets::{Activate, ScrollArea};

const ROW: f32 = 16.;
const LIST_HEIGHT: f32 = super::super::otui::CHANNEL_SIZES[0];

#[derive(Component)]
struct Channels;
#[derive(Component)]
struct ChannelFrame;
#[derive(Component)]
struct Entries;
#[derive(Component)]
struct EntryIndex(usize);
#[derive(Resource, Default)]
struct Rows {
    open: bool,
    /// The open dialog has drawn its entries, so the chosen entry leads and not the row number.
    listed: bool,
    generation: Option<u64>,
    entries: Vec<ChannelEntry>,
    labels: Vec<String>,
    selected: Option<usize>,
}

pub(super) fn install(app: &mut App) {
    app.init_resource::<Rows>()
        .add_systems(Update, (navigate, project).chain().after(super::project))
        .add_systems(Update, channel_frame);
}

// The chat tree is created at startup, before the sidebar skin may be available.
fn channel_frame(
    frame: Option<Res<super::super::analyser::ReportFrame>>,
    mut panels: Query<&mut ImageNode, With<ChannelFrame>>,
) {
    let Some(frame) = frame else { return };
    for mut panel in &mut panels {
        if panel.image != frame.0 {
            panel.image = frame.0.clone();
        }
    }
}

fn label(en: &'static str, pl: &'static str) -> &'static str {
    use oteryn_client_ui::localization::{Language, current};
    if current() == Language::Pl { pl } else { en }
}

pub(super) fn setup(commands: &mut Commands, _root: Entity, skins: &Skins) {
    // A top-level UI root like other game dialogs. The dock clips its descendants.
    let overlay = commands
        .spawn((
            Channels,
            super::super::GameModal,
            crate::bevy_shell::ui::window_layout::WindowLayer("channels"),
            GlobalZIndex(164),
            TabGroup {
                order: 3,
                modal: true,
            },
            Node {
                display: Display::None,
                position_type: PositionType::Absolute,
                width: percent(100.),
                height: percent(100.),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..default()
            },
            BackgroundColor(Color::srgba(0., 0., 0., 0.35)),
        ))
        .id();
    let [width, height] = super::super::otui::CHANNELS;
    let panel = commands
        .spawn((
            Name::new("channelsWindow"),
            ChannelFrame,
            crate::bevy_shell::window_drag::DraggableDialog,
            source::frame(skins.frame.clone(), [4., 17., 4., 4.]),
            Node {
                width: px(width),
                height: px(height),
                max_width: percent(100.),
                max_height: percent(100.),
                padding: UiRect {
                    top: px(36.),
                    bottom: px(10.),
                    left: px(16.),
                    right: px(16.),
                },
                flex_direction: FlexDirection::Column,
                ..default()
            },
        ))
        .id();
    commands.entity(overlay).add_child(panel);
    let header = commands
        .spawn((
            source::DialogCaption,
            Pickable::IGNORE,
            BackgroundColor(Color::srgba_u8(0, 0, 0, 48)),
            Node {
                position_type: PositionType::Absolute,
                left: px(3.),
                right: px(3.),
                top: px(2.),
                height: px(21.),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
        ))
        .id();
    let title = commands
        .spawn(source::text(
            label("Open Channel", "Otwórz kanał"),
            source::font(skins.font.clone(), false),
        ))
        .try_insert(TextColor(Color::srgb_u8(201, 201, 201)))
        .id();
    commands.entity(header).add_child(title);
    commands.entity(panel).add_child(header);
    let prompt = commands
        .spawn(source::text(
            label("Select a channel:", "Wybierz kanał:"),
            source::font(skins.font.clone(), false),
        ))
        .id();
    // channelswindow.otui's 218 x 146 list includes its inset and scrollbar.
    let list = commands
        .spawn((
            Name::new("channels.list_frame"),
            BackgroundColor(Color::srgb_u8(64, 64, 64)),
            BorderColor::all(Color::srgb_u8(35, 35, 35)),
            Node {
                width: percent(100.),
                height: px(LIST_HEIGHT),
                min_height: px(0.),
                margin: UiRect::top(px(5.)),
                border: px(1.).all(),
                ..default()
            },
        ))
        .id();
    let rows = commands
        .spawn((
            Name::new("channelList"),
            Entries,
            ScrollArea,
            ScrollPosition::default(),
            Node {
                flex_grow: 1.,
                min_width: px(0.),
                margin: UiRect::right(px(super::super::otui::SCROLL_W)),
                flex_direction: FlexDirection::Column,
                overflow: Overflow::scroll_y(),
                ..default()
            },
        ))
        .id();
    commands.entity(list).add_child(rows);
    super::super::hud_panes::scroll::spawn(commands, list, None, rows);
    let private = commands
        .spawn((
            source::text(
                label(
                    "Open a private message channel:",
                    "Otwórz prywatną rozmowę:",
                ),
                source::font(skins.font.clone(), false),
            ),
            Node {
                margin: UiRect::top(px(9.)),
                ..default()
            },
        ))
        .id();
    let input = widgets::text_input(commands, skins, Field::Recipient, 120);
    commands
        .entity(input)
        .remove::<crate::bevy_shell::gameplay_dialogs::scale::Scaled>()
        .try_insert((
            Name::new("openPrivateChannelWith"),
            BackgroundColor(Color::srgb_u8(57, 57, 57)),
            BorderColor {
                top: Color::srgb_u8(31, 31, 31),
                left: Color::srgb_u8(31, 31, 31),
                right: Color::srgb_u8(113, 113, 113),
                bottom: Color::srgb_u8(113, 113, 113),
            },
            Node {
                width: percent(100.),
                height: px(super::super::otui::CHANNEL_SIZES[1]),
                flex_shrink: 0.,
                min_width: px(0.),
                margin: UiRect::top(px(5.)),
                border: px(1.).all(),
                padding: UiRect::horizontal(px(1.)),
                ..default()
            },
        ));
    let rule = commands
        .spawn((
            Node {
                height: px(2.),
                border: UiRect::bottom(px(1.)),
                margin: UiRect::top(px(5.)),
                ..default()
            },
            BorderColor::all(Color::srgb_u8(113, 113, 113)),
            BackgroundColor(Color::srgb_u8(30, 30, 30)),
            crate::bevy_shell::local_art::skin::Dress::Groove,
        ))
        .id();
    let footer = commands
        .spawn(Node {
            width: percent(100.),
            height: px(20.),
            flex_shrink: 0.,
            column_gap: px(6.),
            margin: UiRect::top(Val::Auto),
            justify_content: JustifyContent::End,
            ..default()
        })
        .id();
    let open = commands
        .spawn((
            source::button(skins.buttons.clone(), super::super::otui::CHANNEL_SIZES[2]),
            Control {
                action: Action::Conversation,
                generation: 0,
            },
        ))
        .observe(confirm)
        .id();
    let caption = commands
        .spawn(source::button_caption(
            label("Open", "Otwórz"),
            skins.font.clone(),
        ))
        .id();
    commands.entity(open).add_child(caption);
    let cancel = widgets::button(
        commands,
        skins,
        label("Cancel", "Anuluj"),
        64.,
        Action::ChannelCancel,
        0,
    );
    commands.entity(footer).add_children(&[open, cancel]);
    commands
        .entity(panel)
        .add_children(&[prompt, list, private, input, rule, footer]);
}

// Same queued-edit and IME handling as Enter. A typed private name takes priority.
fn confirm(
    event: On<Activate>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    mut state: ResMut<ChatState>,
    mut fields: Query<(Entity, &Field, &mut EditableText)>,
) {
    if !guard.allows(event.entity)
        || owner.input_locked()
        || state.generation != Some(owner.generation())
    {
        return;
    }
    for (entity, field, mut text) in &mut fields {
        if *field == Field::Recipient && !text.is_composing() {
            request(&owner, &mut state, entity, *field, &mut text, false);
            break;
        }
    }
}

#[allow(clippy::too_many_arguments)] // A click needs the guard, both chat owners and the editor focus.
fn choose(
    event: On<bevy::picking::events::PointerClick>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    controls: Query<&Control, With<EntryIndex>>,
    mut focus: ResMut<InputFocus>,
    fields: Query<(Entity, &Field)>,
    mut state: ResMut<ChatState>,
    mut commands: Commands,
) {
    if event.button != bevy::picking::pointer::PointerButton::Primary
        || !guard.allows(event.entity)
        || owner.input_locked()
    {
        return;
    }
    let Some(play) = &owner.play else { return };
    let Ok(control) = controls.get(event.entity) else {
        return;
    };
    let Action::Entry(entry) = &control.action else {
        return;
    };
    if control.generation != owner.generation() {
        return;
    }
    let Some(index) = play
        .link
        .chat_dialog_entries()
        .iter()
        .position(|row| row == entry)
    else {
        return;
    };
    play.link.chat_channel_dialog_select(index);
    state.chosen = Some(entry.clone());
    if let Some((entity, _)) = fields.iter().find(|(_, field)| **field == Field::Recipient) {
        focus.set(entity, FocusCause::Navigated);
    }
    if event.count == 2 {
        commands.trigger(Activate {
            entity: event.entity,
        });
    }
}

fn navigate(
    mut keys: MessageReader<bevy::input::keyboard::KeyboardInput>,
    owner: NonSend<HostOwner>,
    panels: Query<Entity, With<Channels>>,
    guard: ModalGuard,
    mut state: ResMut<ChatState>,
) {
    let Some(play) = &owner.play else {
        keys.clear();
        return;
    };
    if owner.input_locked() || !panels.single().is_ok_and(|entity| guard.allows(entity)) {
        keys.clear();
        return;
    }
    for key in keys
        .read()
        .filter(|key| key.state == bevy::input::ButtonState::Pressed)
    {
        match key.key_code {
            KeyCode::Escape => play.link.chat_channel_dialog_cancel(),
            KeyCode::ArrowUp | KeyCode::ArrowDown => {
                let mut dialog = play.link.chat_panel().console.dialog;
                if dialog.open {
                    let mut offered = play.link.chat_dialog_entries();
                    let chosen = state.chosen.as_ref();
                    // Without a chosen entry the first press takes the nearest row.
                    if let Some(index) = offered.iter().position(|row| Some(row) == chosen) {
                        dialog.selected = index;
                        dialog.step(key.key_code == KeyCode::ArrowDown, offered.len());
                    }
                    let index = dialog.selected.min(offered.len().saturating_sub(1));
                    play.link.chat_channel_dialog_select(index);
                    state.chosen = (index < offered.len()).then(|| offered.swap_remove(index));
                }
            }
            _ => {}
        }
    }
}

fn row_color(index: usize, selected: Option<usize>) -> Color {
    if Some(index) == selected {
        Color::srgba_u8(255, 255, 255, 34)
    } else if index.is_multiple_of(2) {
        Color::srgb_u8(72, 72, 72)
    } else {
        Color::srgb_u8(65, 65, 65)
    }
}

#[allow(clippy::too_many_arguments)] // Rows, scroll, editor and focus of one channel dialog are separate queries.
fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    mut held: ResMut<Rows>,
    mut state: ResMut<ChatState>,
    mut panels: Query<&mut Node, With<Channels>>,
    mut entries: Query<(Entity, &mut ScrollPosition), With<Entries>>,
    mut fields: Query<(Entity, &Field, &mut EditableText)>,
    mut focus: ResMut<InputFocus>,
    mut colors: Query<(&EntryIndex, &mut BackgroundColor)>,
) {
    let Some(play) = &owner.play else {
        if held.open {
            for mut panel in &mut panels {
                panel.display = Display::None;
            }
        }
        held.open = false;
        held.listed = false;
        held.generation = None;
        return;
    };
    let snapshot = play.link.chat_panel();
    let dialog = &snapshot.console.dialog;
    let visible = dialog.open && !owner.input_locked();
    let opening = visible && (!held.open || held.generation != Some(owner.generation()));
    for mut panel in &mut panels {
        let display = if visible {
            Display::Flex
        } else {
            Display::None
        };
        if panel.display != display {
            panel.display = display;
        }
    }
    if opening {
        for (entity, field, mut text) in &mut fields {
            if *field == Field::Recipient {
                super::set_text(&mut text, &dialog.name);
                focus.set(entity, FocusCause::Navigated);
            }
        }
    }
    held.open = visible;
    if !visible {
        held.listed &= dialog.open;
        return;
    }
    let offered = play.link.chat_dialog_entries();
    let labels = oteryn_client_ui::chat::dialog_rows(&offered, &snapshot.console);
    if !held.listed || held.generation != Some(owner.generation()) {
        state.chosen = offered.get(dialog.selected).cloned();
        held.listed = true;
    }
    // A refreshed list can move or remove the chosen entry; another entry never replaces it.
    let selected = offered
        .iter()
        .position(|row| Some(row) == state.chosen.as_ref());
    if let Some(index) = selected {
        if index != dialog.selected {
            play.link.chat_channel_dialog_select(index);
        }
    } else if state.chosen.is_some() {
        state.chosen = None;
    }
    let rebuild = held.generation != Some(owner.generation())
        || held.entries != offered
        || held.labels != labels;
    if !opening && !rebuild && held.selected == selected {
        return;
    }
    for (entity, mut scroll) in &mut entries {
        if opening {
            scroll.y = 0.;
        }
        if let Some(selected) = selected {
            let top = selected as f32 * ROW;
            scroll.y = scroll
                .y
                .clamp((top + ROW - (LIST_HEIGHT - 2.)).max(0.), top);
        }
        if !rebuild {
            continue;
        }
        commands.entity(entity).despawn_children();
        for (index, (entry, label)) in offered.iter().zip(&labels).enumerate() {
            let item = commands
                .spawn((
                    EntryIndex(index),
                    Control {
                        action: Action::Entry(entry.clone()),
                        generation: owner.generation(),
                    },
                    BackgroundColor(row_color(index, selected)),
                    Node {
                        height: px(ROW),
                        width: percent(100.),
                        flex_shrink: 0.,
                        align_items: AlignItems::Center,
                        padding: UiRect::left(px(2.)),
                        overflow: Overflow::clip(),
                        ..default()
                    },
                ))
                .observe(choose)
                .observe(confirm)
                .id();
            let caption = commands
                .spawn(source::text(
                    label.as_str(),
                    source::font(skins.font.clone(), false),
                ))
                .try_insert(TextColor(Color::srgb_u8(192, 192, 192)))
                .id();
            commands.entity(item).add_child(caption);
            commands.entity(entity).add_child(item);
        }
    }
    if !rebuild {
        for (EntryIndex(index), mut color) in &mut colors {
            color.0 = row_color(*index, selected);
        }
    }
    held.generation = Some(owner.generation());
    held.entries = offered;
    held.labels = labels;
    held.selected = selected;
}

pub(super) fn open_saved_local_tabs(link: &crate::play::PlayLink, enabled: [bool; 3]) {
    // OTClient's console starts with Local Chat, Server Log and NPCs; Local Chat stays selected.
    let panel = link.chat_panel();
    let mut opened = false;
    for tab in [
        oteryn_client_ui::chat::ChannelTab::ServerLog,
        oteryn_client_ui::chat::ChannelTab::Loot,
        oteryn_client_ui::chat::ChannelTab::Npc,
    ] {
        let index = match tab {
            oteryn_client_ui::chat::ChannelTab::Loot => 0,
            oteryn_client_ui::chat::ChannelTab::ServerLog => 1,
            _ => 2,
        };
        if enabled[index] && !panel.console.channels.contains(&tab) {
            link.chat_open_entry(&ChannelEntry::Local(tab));
            opened = true;
        }
    }
    if opened {
        link.chat_console_tab(ConsoleTab::All);
    }
}
