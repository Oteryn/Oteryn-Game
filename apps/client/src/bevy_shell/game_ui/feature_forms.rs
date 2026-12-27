//! The generic window for the session forms without a dedicated presenter: mail, guild,
//! houses services, boss tools and the other windows the native shell drew as text forms.
//! The session owns every value; this window shows the most recently opened form, keeps
//! typed text until the session's own values change, and submits through the form.
use super::{GameModal, modal::ModalGuard};
use crate::bevy_shell::{owner::HostOwner, ui::Skins};
use crate::play::{FeatureForm, FormView};
use bevy::{
    ecs::system::SystemParam,
    input::keyboard::KeyboardInput,
    input_focus::{
        InputFocus,
        tab_navigation::{TabGroup, TabIndex},
    },
    prelude::*,
    text::{EditableText, TextCursorStyle},
    ui::InteractionDisabled,
    ui_widgets::{Activate, ScrollArea, TextInput},
};
use oteryn_client_ui_bevy as source;

#[derive(Component)]
struct Field(usize);
#[derive(Component)]
struct Summary;
#[derive(Component)]
struct Control {
    generation: u64,
    root: Entity,
    /// The form's button index; `None` is the window's own Close.
    action: Option<usize>,
}

/// The Cyclopedia page that hosts the existing Character Titles form.
#[derive(Component)]
pub(super) struct TitlesHost;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Host {
    Window(usize),
    TitlesTab(Entity),
}

impl Host {
    fn window_form(self) -> Option<FeatureForm> {
        match self {
            Self::Window(index) => FeatureForm::all().get(index).copied(),
            Self::TitlesTab(_) => None,
        }
    }
}

/// What the built form was made from; a change rebuilds it.
#[derive(PartialEq, Eq)]
struct Layout {
    host: Host,
    title: &'static str,
    labels: &'static [&'static str],
    buttons: &'static [&'static str],
    localized_captions: bool,
    fields: Vec<String>,
}
struct Shown {
    layout: Layout,
    root: Entity,
    panel: Entity,
    text: String,
    pending: bool,
    cooldown_cursor: Option<String>,
}
#[derive(Resource, Default)]
struct FormWindow {
    generation: Option<u64>,
    /// Open forms by registry index, the most recently opened last.
    order: Vec<usize>,
    shown: Option<Shown>,
    /// A pressed form button, submitted once the text editors settled this frame.
    request: Option<(Entity, usize)>,
}

pub(super) fn install(app: &mut App) {
    app.init_resource::<FormWindow>()
        .init_resource::<podium::PodiumArtwork>()
        .add_message::<KeyboardInput>()
        .add_systems(
            Update,
            (
                keyboard,
                project.after(super::cyclopedia::Projection),
                update_communication,
                communication_buttons,
                podium::project,
                hireling_preview,
            )
                .chain(),
        )
        .add_systems(PostUpdate, finish.after(bevy::text::EditableTextSystems));
}

fn keyboard(
    mut events: MessageReader<KeyboardInput>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    mut state: ResMut<FormWindow>,
) {
    let escape = events.read().any(|event| {
        event.key_code == KeyCode::Escape
            && event.state == bevy::input::ButtonState::Pressed
            && !event.repeat
    });
    if !escape {
        return;
    }
    let Some(shown) = &state.shown else {
        return;
    };
    if !guard.allows(shown.root) {
        return;
    }
    if let (Some(play), Some(form)) = (&owner.play, shown.layout.host.window_form()) {
        state.request = None;
        play.link.feature_form_close(form);
    }
}

/// The shown window's summary text and buttons, updated in place while its layout holds.
#[derive(SystemParam)]
struct ShownWidgets<'w, 's> {
    titles_host: Query<'w, 's, Entity, With<TitlesHost>>,
    summaries: Query<'w, 's, &'static mut Text, With<Summary>>,
    controls: Query<'w, 's, (Entity, &'static Control)>,
}

#[allow(clippy::too_many_arguments)] // Projection owns the retained form, its fields and input focus together.
fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    skin: Res<Skins>,
    mut state: ResMut<FormWindow>,
    mut focus: ResMut<InputFocus>,
    fields: Query<(), With<Field>>,
    mut shown_widgets: ShownWidgets,
    sidebar_frame: Option<Res<super::analyser::ReportFrame>>,
) {
    let generation = owner.generation();
    if state.generation != Some(generation) || owner.play.is_none() {
        despawn(&mut commands, &mut state, &mut focus, &fields);
        state.generation = Some(generation);
        state.order.clear();
        state.request = None;
    }
    let mut top: Option<(Host, FormView)> = None;
    if let Some(play) = &owner.play {
        let mut open = Vec::new();
        for (index, form) in FeatureForm::all().iter().enumerate() {
            play.link.feature_form_tick(*form);
            let view = play.link.feature_form_view(*form);
            if view.open || view.suspended {
                open.push((index, view));
            }
        }
        state
            .order
            .retain(|index| open.iter().any(|(at, _)| at == index));
        for (index, _) in &open {
            if !state.order.contains(index) {
                state.order.push(*index);
            }
        }
        if let Ok(page) = shown_widgets.titles_host.single() {
            top = Some((
                Host::TitlesTab(page),
                play.link.feature_form_view(FeatureForm::CHARACTER_TITLES),
            ));
        } else {
            top = open
                .into_iter()
                .filter(|(_, view)| view.open)
                .max_by_key(|(index, _)| state.order.iter().position(|at| at == index))
                .map(|(index, view)| (Host::Window(index), view));
        }
    }
    let Some((host, view)) = top else {
        despawn(&mut commands, &mut state, &mut focus, &fields);
        return;
    };
    let layout = Layout {
        host,
        title: view.title,
        labels: view.labels,
        buttons: view.buttons,
        localized_captions: view.localized_captions,
        fields: view.fields,
    };
    if let Some(shown) = &mut state.shown
        && shown.layout == layout
    {
        shown.cooldown_cursor = view.cooldown_cursor;
        if shown.text != view.text {
            for mut text in &mut shown_widgets.summaries {
                text.0.clone_from(&view.text);
            }
            shown.text = view.text;
        }
        if shown.pending != view.pending {
            for (entity, control) in &shown_widgets.controls {
                if control.root == shown.root && control.action.is_some() {
                    if view.pending {
                        commands.entity(entity).try_insert(InteractionDisabled);
                    } else {
                        commands.entity(entity).remove::<InteractionDisabled>();
                    }
                }
            }
            shown.pending = view.pending;
        }
        return;
    }
    despawn(&mut commands, &mut state, &mut focus, &fields);
    let (root, panel) = build(
        &mut commands,
        &skin,
        generation,
        &layout,
        &view.text,
        view.pending,
    );
    if layout.title == "Communication lists"
        && let Some(frame) = sidebar_frame
    {
        commands
            .entity(panel)
            .try_insert(source::frame(frame.0.clone(), [4., 17., 4., 4.]));
    }
    state.shown = Some(Shown {
        layout,
        root,
        panel,
        text: view.text,
        pending: view.pending,
        cooldown_cursor: view.cooldown_cursor,
    });
}

fn despawn(
    commands: &mut Commands,
    state: &mut FormWindow,
    focus: &mut InputFocus,
    fields: &Query<(), With<Field>>,
) {
    if let Some(shown) = state.shown.take() {
        if focus.get().is_some_and(|entity| fields.contains(entity)) {
            focus.clear();
        }
        commands.entity(shown.root).try_despawn();
        state.request = None;
    }
}

fn activate(
    event: On<Activate>,
    controls: Query<&Control>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    mut state: ResMut<FormWindow>,
) {
    let Ok(control) = controls.get(event.entity) else {
        return;
    };
    let Some(shown) = &state.shown else {
        return;
    };
    if !guard.allows(event.entity)
        || control.generation != owner.generation()
        || shown.root != control.root
        || owner.modal_active()
    {
        return;
    }
    let host = shown.layout.host;
    match control.action {
        Some(action) => state.request = Some((control.root, action)),
        None => {
            state.request = None;
            if let (Some(play), Some(form)) = (&owner.play, host.window_form()) {
                play.link.feature_form_close(form);
            }
        }
    }
}

fn finish(
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    mut state: ResMut<FormWindow>,
    fields: Query<(&Field, &EditableText)>,
) {
    let Some((root, action)) = state.request else {
        return;
    };
    if fields.iter().any(|(_, text)| {
        text.pending_paste.is_some()
            || text
                .pending_edits
                .iter()
                .any(bevy::text::TextEdit::is_destructive)
    }) {
        return;
    }
    state.request = None;
    let Some(shown) = &state.shown else {
        return;
    };
    if shown.root != root
        || state.generation != Some(owner.generation())
        || owner.modal_active()
        || !guard.allows(shown.root)
    {
        return;
    }
    let Some(play) = &owner.play else {
        return;
    };
    if play.view.gameplay_input_blocked(&play.link) {
        return;
    }
    if shown.layout.title == FeatureForm::COOLDOWN_TRACKER_TITLE && action == 1 {
        if let Some(cursor) = &shown.cooldown_cursor {
            play.link.boss_cooldown_tracker_page(cursor);
        }
        return;
    }
    let mut values = shown.layout.fields.clone();
    let communication = shown.layout.title == "Communication lists";
    if communication {
        values.resize(2, String::new());
    }
    if values.len() < shown.layout.labels.len() {
        values.resize(shown.layout.labels.len(), String::new());
    }
    for (field, text) in &fields {
        if let Some(value) = values.get_mut(field.0) {
            *value = text.value().to_string();
        }
    }
    if communication && matches!(action, 1 | 10) {
        values.swap(0, 1);
    }
    let limit = match shown.layout.title {
        "Timed items" => 64,
        "House move-out" => 512,
        "Training" | "Character information" | "Guild bank" | "Guild wars" | "House podium" => 7996,
        "Staff authorized actions" => 8192,
        _ => usize::MAX,
    };
    if values
        .iter()
        .any(|value| !oteryn_client_ui::modal_dialogs::TextEditor::accepts(value, limit))
    {
        return;
    }
    if let Some(form) = shown.layout.host.window_form() {
        play.link.feature_form_submit(form, action, values);
    } else {
        play.link.embedded_titles_submit(action, values);
    }
}

fn communication_caption(label: &'static str) -> &'static str {
    use oteryn_client_ui::localization::{Language, current};
    if current() != Language::Pl {
        return if label == "Communication lists" {
            "Ignore List"
        } else {
            label
        };
    }
    match label {
        "Communication lists" => "Lista ignorowanych",
        "Ignored Players:" => "Ignorowani gracze:",
        "Allowed Players:" => "Dozwoleni gracze:",
        "Activate ignorelist" => "Włącz ignorowanie",
        "Activate whitelist" => "Włącz białą listę",
        "Global ignore settings" => "Ustawienia ignorowania",
        "Global whitelist settings" => "Ustawienia białej listy",
        "Ignore Private Messages" => "Ignoruj prywatne wiadomości",
        "Ignore Yelling" => "Ignoruj krzyki",
        "Allow VIPs to message you" => "Zezwalaj na wiadomości VIP",
        "Add" => "Dodaj",
        "Remove" => "Usuń",
        "Blacklist" => "Czarna lista",
        "Remove from lists" => "Usuń z list",
        "Close" => "Zamknij",
        _ => label,
    }
}

#[derive(Component)]
enum CommunicationPart {
    Ignored,
    Allowed,
    Blacklist,
}

#[derive(Component)]
struct CommunicationToggle(usize);
#[derive(Component)]
struct CommunicationButton;

/// Communication buttons with the state that picks their palette.
type CommunicationButtons<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        Has<bevy::ui::Pressed>,
        &'static bevy::picking::hover::Hovered,
        Option<&'static source::FramePalette>,
    ),
    With<CommunicationButton>,
>;

fn communication_buttons(mut commands: Commands, buttons: CommunicationButtons) {
    for (id, pressed, hovered, palette) in &buttons {
        let gray = |n| Color::srgb_u8(n, n, n);
        let style = source::FramePalette {
            fill: if pressed {
                Color::srgba_u8(0, 0, 0, 52)
            } else if hovered.0 {
                Color::srgba_u8(255, 255, 255, 18)
            } else {
                Color::NONE
            },
            highlight: gray(if pressed { 37 } else { 119 }),
            shadow: gray(if pressed { 119 } else { 37 }),
            ink: if hovered.0 { Color::WHITE } else { gray(195) },
            muted_ink: gray(128),
        };
        if palette != Some(&style) {
            commands.entity(id).try_insert(style);
        }
    }
}

// Redraw only the names and flags. Keep the two editors and scroll positions intact.
fn update_communication(
    owner: NonSend<HostOwner>,
    window: Res<FormWindow>,
    mut prior: Local<Option<(Entity, String)>>,
    mut parts: Query<(&CommunicationPart, &mut Text)>,
    mut indicators: Query<(&CommunicationToggle, &mut ImageNode)>,
    skin: Res<Skins>,
) {
    let Some(shown) = &window.shown else { return };
    if shown.layout.title != "Communication lists"
        || prior
            .as_ref()
            .is_some_and(|(root, text)| *root == shown.root && text == &shown.text)
    {
        return;
    }
    let Some(play) = &owner.play else { return };
    let panel = play.link.chat_panel();
    let prefs = &panel.console.communication;
    let names = |set: &std::collections::BTreeSet<String>| {
        set.iter().cloned().collect::<Vec<_>>().join("\n")
    };
    for (part, mut text) in &mut parts {
        text.0 = match part {
            CommunicationPart::Ignored => names(&prefs.ignored),
            CommunicationPart::Allowed => names(&prefs.whitelist),
            CommunicationPart::Blacklist => {
                if let Some(error) = panel
                    .feedback
                    .as_deref()
                    .filter(|v| v.starts_with("Choose a valid player name"))
                {
                    error.to_owned()
                } else {
                    format!(
                        "{}: {}",
                        communication_caption("Blacklist"),
                        names(&prefs.blacklist).replace('\n', ", ")
                    )
                }
            }
        };
    }
    for (toggle, mut image) in &mut indicators {
        let enabled = match toggle.0 {
            4 => prefs.block_private,
            5 => prefs.block_yells,
            6 => !prefs.ignore_suspended,
            7 => !prefs.whitelist_suspended,
            _ => prefs.allow_vips,
        };
        let handle = if enabled {
            &skin.checked
        } else {
            &skin.unchecked
        };
        if image.image != *handle {
            image.image = handle.clone();
        }
    }
    *prior = Some((shown.root, shown.text.clone()));
}

/// OTClient 4.2 communicationwindow.otui. Oteryn also keeps its local blacklist
/// and applies edits immediately, so the footer closes without a second commit.
fn build_communication(
    commands: &mut Commands,
    skin: &Skins,
    root: Entity,
    content: Entity,
    generation: u64,
    layout: &Layout,
) {
    let row = |commands: &mut Commands, parent, gap| {
        let entity = commands
            .spawn(Node {
                column_gap: px(gap),
                flex_shrink: 0.,
                justify_content: JustifyContent::Center,
                ..default()
            })
            .id();
        commands.entity(parent).add_child(entity);
        entity
    };
    let button = |commands: &mut Commands, parent, action, label: &'static str, width| {
        let entity = commands
            .spawn((
                source::button(skin.buttons.clone(), width),
                CommunicationButton,
                Control {
                    generation,
                    root,
                    action,
                },
            ))
            .observe(activate)
            .id();
        let text = commands
            .spawn(source::button_caption(
                communication_caption(label),
                skin.font.clone(),
            ))
            .id();
        commands.entity(entity).add_child(text);
        commands.entity(parent).add_child(entity);
    };
    // Use the form's Activate observer for both the indicator and the entire label.
    // The session owns the checked state, including suspended lists.
    let checkbox = |commands: &mut Commands, parent, index, label, top| {
        let entity = commands
            .spawn((
                bevy::ui_widgets::Button,
                TabIndex(0),
                Control {
                    generation,
                    root,
                    action: Some(index),
                },
                Node {
                    width: percent(100.),
                    height: px(12.),
                    margin: UiRect::top(px(top)),
                    column_gap: px(6.),
                    align_items: AlignItems::Center,
                    flex_shrink: 0.,
                    ..default()
                },
            ))
            .observe(activate)
            .id();
        let mark = commands
            .spawn((
                CommunicationToggle(index),
                source::checkbox_indicator(skin.unchecked.clone()),
            ))
            .id();
        let caption = commands
            .spawn(source::text(
                communication_caption(label),
                source::font(skin.font.clone(), false),
            ))
            .try_insert(TextColor(Color::srgb_u8(237, 237, 237)))
            .id();
        commands.entity(entity).add_children(&[mark, caption]);
        commands.entity(parent).add_child(entity);
    };
    let heading = |commands: &mut Commands, parent, label, top| {
        let text = commands
            .spawn((
                source::text(
                    communication_caption(label),
                    source::font(skin.font.clone(), false),
                ),
                Node {
                    height: px(12.),
                    margin: UiRect::top(px(top)),
                    flex_shrink: 0.,
                    ..default()
                },
            ))
            .try_insert(TextColor(Color::srgb_u8(201, 201, 201)))
            .id();
        commands.entity(parent).add_child(text);
    };
    let columns = row(commands, content, 20.);
    for (index, toggle, title, settings, part) in [
        (
            0,
            "Activate ignorelist",
            "Ignored Players:",
            "Global ignore settings",
            CommunicationPart::Ignored,
        ),
        (
            1,
            "Activate whitelist",
            "Allowed Players:",
            "Global whitelist settings",
            CommunicationPart::Allowed,
        ),
    ] {
        let column = commands
            .spawn(Node {
                width: px(230.),
                min_width: px(0.),
                flex_direction: FlexDirection::Column,
                ..default()
            })
            .id();
        commands.entity(columns).add_child(column);
        checkbox(commands, column, 6 + index, toggle, 0.);
        heading(commands, column, title, 10.);
        let outer = commands
            .spawn(Node {
                width: percent(100.),
                height: px(150.),
                margin: UiRect::top(px(3.)),
                flex_shrink: 0.,
                ..default()
            })
            .id();
        let list = commands
            .spawn((
                ScrollArea,
                BackgroundColor(Color::srgb_u8(99, 99, 99)),
                BorderColor::all(Color::srgb_u8(35, 35, 35)),
                Node {
                    flex_grow: 1.,
                    min_width: px(0.),
                    margin: UiRect::right(px(super::otui::SCROLL_W)),
                    border: px(1.).all(),
                    padding: px(1.).all(),
                    overflow: Overflow::scroll_y(),
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ))
            .id();
        let names = commands
            .spawn((
                part,
                source::text("", source::font(skin.font.clone(), false)),
                Node {
                    flex_shrink: 0.,
                    width: percent(100.),
                    ..default()
                },
            ))
            .id();
        commands.entity(list).add_child(names);
        commands.entity(outer).add_child(list);
        super::hud_panes::scroll::spawn(commands, outer, None, list);
        commands.entity(column).add_child(outer);
        let controls = row(commands, column, 4.);
        commands
            .entity(controls)
            .entry::<Node>()
            .and_modify(|mut node| {
                node.margin.top = px(5.);
            });
        let mut editable = EditableText::new(layout.fields.first().map_or("", String::as_str));
        editable.max_characters = Some(120);
        editable.visible_lines = Some(1.);
        let field = commands
            .spawn((
                Field(index),
                TextInput,
                editable,
                TabIndex(if index == 0 { 0 } else { 1 }),
                source::font(skin.font.clone(), false),
                TextColor(source::TEXT_COLOR),
                TextLayout::default(),
                TextCursorStyle::default(),
                BackgroundColor(Color::srgb_u8(57, 57, 57)),
                BorderColor {
                    top: Color::srgb_u8(31, 31, 31),
                    left: Color::srgb_u8(31, 31, 31),
                    right: Color::srgb_u8(113, 113, 113),
                    bottom: Color::srgb_u8(113, 113, 113),
                },
                Node {
                    width: px(110.),
                    min_width: px(0.),
                    height: px(16.),
                    border: px(1.).all(),
                    padding: px(1.).horizontal(),
                    ..default()
                },
            ))
            .id();
        commands.entity(controls).add_child(field);
        button(commands, controls, Some(index), "Add", 48.);
        button(commands, controls, Some(index + 9), "Remove", 64.);
        heading(commands, column, settings, 20.);
        if index == 0 {
            checkbox(commands, column, 4, "Ignore Private Messages", 5.);
            checkbox(commands, column, 5, "Ignore Yelling", 4.);
        } else {
            checkbox(commands, column, 8, "Allow VIPs to message you", 5.);
        }
    }
    let status = commands
        .spawn((
            ScrollArea,
            Node {
                height: px(42.),
                overflow: Overflow::scroll_y(),
                flex_shrink: 0.,
                width: percent(100.),
                flex_direction: FlexDirection::Column,
                ..default()
            },
        ))
        .id();
    let extra = commands
        .spawn((
            CommunicationPart::Blacklist,
            source::text("", source::font(skin.font.clone(), false)),
            Node {
                flex_shrink: 0.,
                width: percent(100.),
                ..default()
            },
        ))
        .try_insert(TextLayout::default())
        .id();
    commands.entity(status).add_child(extra);
    commands.entity(content).add_child(status);
    let actions = row(commands, content, 10.);
    button(commands, actions, Some(2), "Blacklist", 110.);
    button(commands, actions, Some(3), "Remove from lists", 130.);
    button(commands, actions, None, "Close", 75.);
}

fn build_window(commands: &mut Commands, skin: &Skins, title: &str) -> (Entity, Entity) {
    let communication = title == "Communication lists";
    let root = commands
        .spawn((
            GameModal,
            GlobalZIndex(165),
            TabGroup {
                order: 3,
                modal: true,
            },
            Node {
                position_type: PositionType::Absolute,
                width: percent(100.),
                height: percent(100.),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..default()
            },
            BackgroundColor(Color::srgba(0., 0., 0., 0.55)),
        ))
        .id();
    let panel = commands
        .spawn((
            crate::bevy_shell::window_drag::DraggableDialog,
            source::frame(skin.frame.clone(), [4., 17., 4., 4.]),
            Node {
                width: px(if title == "Communication lists" {
                    super::otui::COMMUNICATION[0]
                } else {
                    560.
                }),
                height: if title == "Communication lists" {
                    px(super::otui::COMMUNICATION[1])
                } else {
                    Val::Auto
                },
                max_width: percent(96.),
                max_height: percent(94.),
                padding: if communication {
                    UiRect {
                        top: px(36.),
                        bottom: px(16.),
                        left: px(16.),
                        right: px(19.),
                    }
                } else {
                    UiRect {
                        top: px(24.),
                        bottom: px(10.),
                        left: px(12.),
                        right: px(12.),
                    }
                },
                flex_direction: FlexDirection::Column,
                row_gap: px(5.),
                ..default()
            },
        ))
        .id();
    commands.entity(root).add_child(panel);
    let title = if title == "Communication lists" {
        communication_caption("Communication lists")
    } else {
        title
    };
    if communication {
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
        let caption = commands
            .spawn(source::text(title, source::font(skin.font.clone(), false)))
            .try_insert(TextColor(Color::srgb_u8(201, 201, 201)))
            .id();
        commands.entity(header).add_child(caption);
        commands.entity(panel).add_child(header);
    } else {
        source::dialog_caption(commands, panel, title, skin.font.clone());
    }
    (root, panel)
}

fn build(
    commands: &mut Commands,
    skin: &Skins,
    generation: u64,
    layout: &Layout,
    text: &str,
    pending: bool,
) -> (Entity, Entity) {
    let (root, panel) = match layout.host {
        Host::TitlesTab(parent) => {
            let panel = commands
                .spawn(Node {
                    width: percent(100.),
                    flex_grow: 1.,
                    min_height: px(0.),
                    flex_direction: FlexDirection::Column,
                    row_gap: px(5.),
                    ..default()
                })
                .id();
            commands.entity(parent).add_child(panel);
            (panel, panel)
        }
        Host::Window(_) => build_window(commands, skin, layout.title),
    };
    let content = commands
        .spawn((
            ScrollArea,
            Node {
                width: percent(100.),
                min_height: px(0.),
                flex_shrink: 1.,
                overflow: Overflow::scroll_y(),
                flex_direction: FlexDirection::Column,
                row_gap: px(5.),
                ..default()
            },
        ))
        .id();
    commands.entity(panel).add_child(content);
    if layout.title == "Communication lists" {
        build_communication(commands, skin, root, content, generation, layout);
        return (root, panel);
    }
    let summary = commands
        .spawn((
            Summary,
            source::text(text, source::font(skin.font.clone(), false)),
        ))
        .id();
    commands.entity(summary).try_insert((
        TextLayout::default(),
        Node {
            width: percent(100.),
            flex_shrink: 0.,
            ..default()
        },
    ));
    commands.entity(content).add_child(summary);
    let caption = |source: &'static str| {
        if layout.title == "Communication lists" {
            communication_caption(source)
        } else if layout.localized_captions || matches!(layout.host, Host::TitlesTab(_)) {
            oteryn_client_ui::localization::tr(source)
        } else {
            source
        }
    };
    for (index, prompt) in layout.labels.iter().enumerate() {
        let label = commands
            .spawn(source::text(
                caption(prompt),
                source::font(skin.font.clone(), false),
            ))
            .id();
        commands.entity(content).add_child(label);
        let mut editable = EditableText::new(layout.fields.get(index).map_or("", String::as_str));
        editable.max_characters = Some(8192);
        editable.visible_lines = Some(1.);
        let field = commands
            .spawn((
                Field(index),
                TextInput,
                editable,
                TabIndex(i32::try_from(index).unwrap_or(i32::MAX)),
                source::font(skin.font.clone(), false),
                TextColor(source::TEXT_COLOR),
                TextLayout::default(),
                TextCursorStyle::default(),
                Node {
                    width: percent(100.),
                    min_height: px(26.),
                    padding: px(4.).all(),
                    ..default()
                },
                BackgroundColor(Color::srgb(0.1, 0.1, 0.1)),
            ))
            .id();
        commands.entity(content).add_child(field);
    }
    let footer = commands
        .spawn(Node {
            flex_wrap: FlexWrap::Wrap,
            column_gap: px(5.),
            row_gap: px(5.),
            ..default()
        })
        .id();
    commands.entity(panel).add_child(footer);
    let actions = layout
        .buttons
        .iter()
        .enumerate()
        .map(|(index, caption)| (Some(index), *caption))
        .chain(matches!(layout.host, Host::Window(_)).then_some((None, "Close")));
    for (action, label) in actions {
        let button = commands
            .spawn((
                source::button(skin.buttons.clone(), 120.),
                Control {
                    generation,
                    root,
                    action,
                },
            ))
            .observe(activate)
            .id();
        if pending && action.is_some() {
            commands.entity(button).try_insert(InteractionDisabled);
        }
        let text = commands
            .spawn(source::button_caption(caption(label), skin.font.clone()))
            .id();
        commands.entity(button).add_child(text);
        commands.entity(footer).add_child(button);
    }
    (root, panel)
}

type OutfitArtwork = super::outfit::preview::Assets;

#[derive(Component, Clone, Copy, PartialEq, Eq)]
struct HirelingPreview {
    panel: Entity,
    look_type: u16,
    colours: Option<[[u8; 3]; 4]>,
}

#[derive(SystemParam)]
struct HirelingPreviewWidgets<'w, 's> {
    fields: Query<'w, 's, (&'static Field, &'static EditableText)>,
    previews: Query<'w, 's, (Entity, &'static HirelingPreview)>,
    images: ResMut<'w, Assets<Image>>,
}

fn hireling_preview(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    window: Res<FormWindow>,
    skins: Res<Skins>,
    mut widgets: HirelingPreviewWidgets,
    mut artwork: Local<Option<Result<OutfitArtwork, String>>>,
) {
    use oteryn_client_ui::hireling_management::{outfits, wire};
    let wanted = (|| {
        let shown = window.shown.as_ref()?;
        if shown.layout.title != tr!("Hireling management") {
            return None;
        }
        let play = owner.play.as_ref()?;
        let panel = play.link.hireling_management_panel();
        let entry = panel
            .entries
            .iter()
            .find(|entry| Some(entry.hireling) == panel.identity)?;
        let mut draft = [None; 5];
        for (field, text) in &widgets.fields {
            if let Some(slot) = field.0.checked_sub(1).and_then(|i| draft.get_mut(i)) {
                *slot = text.value().to_string().trim().parse::<u16>().ok();
            }
        }
        let (look_type, colors) = match panel.pending {
            Some(wire::Request::Outfit {
                hireling,
                look_type,
                colors,
            }) if hireling == entry.hireling => (look_type, colors),
            _ => {
                let look = draft[0]
                    .and_then(|index| index.checked_sub(1))
                    .and_then(|index| {
                        outfits(entry)
                            .get(usize::from(index))
                            .map(|&(_, look)| look)
                    })
                    .unwrap_or(entry.look_type);
                let colors = std::array::from_fn(|i| {
                    draft[i + 1]
                        .and_then(|color| u8::try_from(color).ok())
                        .unwrap_or(entry.colors[i])
                });
                (look, colors)
            }
        };
        let colours = play
            .link
            .appearance_panel()
            .catalogue
            .and_then(|catalogue| {
                let [head, body, legs, feet] = colors.map(usize::from);
                Some([
                    *catalogue.palette.get(head)?,
                    *catalogue.palette.get(body)?,
                    *catalogue.palette.get(legs)?,
                    *catalogue.palette.get(feet)?,
                ])
            });
        Some(HirelingPreview {
            panel: shown.panel,
            look_type,
            colours,
        })
    })();
    for (entity, preview) in &widgets.previews {
        if Some(*preview) == wanted {
            return;
        }
        commands.entity(entity).try_despawn();
    }
    let Some(preview) = wanted else {
        return;
    };
    let rendered = artwork
        .get_or_insert_with(|| {
            let root = std::env::var_os(crate::map::ASSET_DIR_ENV).map(std::path::PathBuf::from);
            #[cfg(test)]
            let root = root
                .or_else(|| Some(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")));
            OutfitArtwork::load(&root.ok_or_else(|| tr!("Outfit preview unavailable").to_owned())?)
        })
        .as_mut()
        .ok()
        .and_then(|art| {
            art.draw_portrait(u32::from(preview.look_type), 0, preview.colours)
                .ok()
        });
    if let Some(mut pixels) = rendered {
        for pixel in pixels.as_chunks_mut::<4>().0 {
            pixel[3] = 255;
        }
        use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
        let image = widgets.images.add(Image::new(
            Extent3d {
                width: 96,
                height: 96,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            pixels,
            TextureFormat::Bgra8UnormSrgb,
            bevy::asset::RenderAssetUsages::default(),
        ));
        let entity = commands
            .spawn((
                preview,
                Name::new("hireling.outfit-preview"),
                ImageNode::new(image),
                Node {
                    width: px(96.),
                    height: px(96.),
                    flex_shrink: 0.,
                    ..default()
                },
            ))
            .id();
        commands.entity(preview.panel).add_child(entity);
    } else {
        let entity = commands
            .spawn((
                preview,
                source::text(
                    tr!("Outfit preview unavailable"),
                    source::font(skins.font.clone(), false),
                ),
            ))
            .id();
        commands.entity(preview.panel).add_child(entity);
    }
}

#[path = "feature_forms/podium.rs"]
mod podium;

#[cfg(test)]
#[path = "feature_forms/tests.rs"]
mod tests;
