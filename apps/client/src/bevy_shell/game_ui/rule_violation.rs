//! Native rule-violation and report conversation controls.
use super::{
    super::{
        owner::{HostOwner, Phase},
        ui::Skins,
    },
    GameModal,
    modal::ModalGuard,
};
use crate::play::feature_0076_player_report::input::CONVERSATION_FIELD;
use bevy::{
    input_focus::{InputFocus, tab_navigation::TabGroup},
    prelude::*,
    text::{EditableText, TextCursorStyle},
    ui::InteractionDisabled,
    ui_widgets::{Activate, ScrollArea, TextInput},
};
use oteryn_client_runtime::player_report as wire;
use oteryn_client_ui::player_report::{Intent, Panel};
use oteryn_client_ui_bevy as source;
use oteryn_renderer::TileCoord;
use oteryn_session::EntityRef;

pub(in crate::bevy_shell) struct Target {
    generation: u64,
    tile: TileCoord,
    entity: EntityRef,
    name: String,
}
pub(in crate::bevy_shell) fn context(owner: &HostOwner, tile: TileCoord) -> Option<Target> {
    let play = owner.play.as_ref()?;
    if owner.phase != Phase::Playing
        || owner.modal_active()
        || play.view.gameplay_input_blocked(&play.link)
        || !play.link.player_report_panel().selected
    {
        return None;
    }
    let (entity, name) = play.view.party_context_target(tile)?;
    Some(Target {
        generation: owner.generation(),
        tile,
        entity,
        name: name?,
    })
}
pub(in crate::bevy_shell) fn open(owner: &HostOwner, target: &Target) -> bool {
    let Some(play) = &owner.play else {
        return false;
    };
    if owner.phase != Phase::Playing
        || owner.modal_active()
        || owner.generation() != target.generation
        || play.view.gameplay_input_blocked(&play.link)
        || play.view.party_context_target(target.tile)
            != Some((target.entity, Some(target.name.clone())))
    {
        return false;
    }
    play.link.rule_violation_open(&target.name);
    play.link.player_report_panel().open
}
fn reasons(named: bool) -> impl ExactSizeIterator<Item = (u8, String)> {
    let last = if named {
        wire::MAX_NAMED_REPORT_REASON
    } else {
        wire::MAX_REPORT_REASON
    };
    (0..=last).map(move |id| {
        let mut panel = Panel {
            named_selected: named,
            ..Panel::default()
        };
        panel.fields[0] = id.to_string();
        (id, panel.reason_help())
    })
}
fn tr(en: &'static str, pl: &'static str) -> &'static str {
    use oteryn_client_ui::localization::{Language, current};
    if current() == Language::Pl { pl } else { en }
}
fn actions() -> [(u8, &'static str); 3] {
    [
        (0, tr("Name", "Nazwa")),
        (1, tr("Statement", "Wypowiedź")),
        (2, "Bot"),
    ]
}
fn suggestions() -> [(wire::SanctionSuggestion, &'static str); 6] {
    use wire::SanctionSuggestion::{AccountBan, FinalWarning, IpBan, Namelock, None, Notation};
    [
        (None, tr("No suggestion", "Bez sugestii")),
        (AccountBan, tr("Suggest account ban", "Blokada konta")),
        (Namelock, tr("Suggest namelock", "Blokada nazwy")),
        (FinalWarning, oteryn_client_ui::tr!("Final warning")),
        (Notation, oteryn_client_ui::tr!("Notation")),
        (IpBan, oteryn_client_ui::tr!("IP ban")),
    ]
}
#[derive(Component)]
struct Field(usize);
#[derive(Component)]
struct Status;
#[derive(Clone, Copy)]
enum Kind {
    Reason(u8),
    Action(u8),
    Suggestion(wire::SanctionSuggestion),
    Conversation(Intent),
    Send,
    Close,
}
#[derive(Component)]
struct Control {
    generation: u64,
    kind: Kind,
}
#[derive(Resource, Default)]
struct State {
    root: Option<Entity>,
    generation: u64,
    send: Option<PendingSend>,
}

struct PendingSend {
    control: Entity,
    root: Entity,
    fields: Vec<(Entity, usize)>,
    intent: Intent,
}

pub(super) fn install(app: &mut App) {
    app.init_resource::<State>()
        .add_systems(
            Update,
            (escape.after(crate::bevy_shell::input::route), project).chain(),
        )
        .add_systems(PostUpdate, sync.after(bevy::text::EditableTextSystems));
}
fn escape(
    owner: NonSend<HostOwner>,
    guard: ModalGuard,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    mut state: ResMut<State>,
    focus: Option<ResMut<InputFocus>>,
    fields: Query<Entity, With<Field>>,
) {
    if !keys
        .as_ref()
        .is_some_and(|keys| keys.just_pressed(KeyCode::Escape))
        || owner.modal_active()
        || state.generation != owner.generation()
        || !state.root.is_some_and(|root| guard.allows(root))
    {
        return;
    }
    if let Some(play) = &owner.play {
        state.send = None;
        if let Some(mut focus) = focus
            && focus.get().is_some_and(|entity| fields.contains(entity))
        {
            focus.clear();
        }
        play.link.rule_violation_close();
    }
}
fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    mut state: ResMut<State>,
    mut focus: ResMut<InputFocus>,
    fields: Query<Entity, With<Field>>,
) {
    let panel = owner
        .play
        .as_ref()
        .map(|play| play.link.player_report_panel());
    let visible = owner.phase == Phase::Playing && panel.as_ref().is_some_and(|panel| panel.open);
    if (!visible || state.generation != owner.generation())
        && let Some(root) = state.root.take()
    {
        if focus.get().is_some_and(|entity| fields.contains(entity)) {
            focus.clear();
        }
        commands.entity(root).despawn();
        state.send = None;
    }
    if !visible || state.root.is_some() {
        return;
    }
    let Some(panel) = panel else {
        return;
    };
    state.generation = owner.generation();
    let root = commands
        .spawn((
            GameModal,
            GlobalZIndex(170),
            TabGroup {
                order: 5,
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
    let window = commands
        .spawn((
            crate::bevy_shell::game_ui::install::dialog_frame(skins.frame.clone()),
            Node {
                width: px(super::otui::RULEVIOLATION[0]),
                height: px(super::otui::RULEVIOLATION[1]),
                max_width: percent(96.),
                max_height: percent(94.),
                padding: UiRect {
                    top: px(36.),
                    bottom: px(16.),
                    left: px(16.),
                    right: px(16.),
                },
                flex_direction: FlexDirection::Column,
                ..default()
            },
        ))
        .id();
    commands.entity(root).add_child(window);
    commands.entity(window).try_insert((
        Name::new("ruleViolationWindow"),
        crate::bevy_shell::window_drag::DraggableDialog,
    ));
    let caption = commands
        .spawn((
            source::DialogCaption,
            Pickable::IGNORE,
            BackgroundColor(Color::srgba_u8(0, 0, 0, 48)),
            Node {
                position_type: PositionType::Absolute,
                top: px(2.),
                left: px(3.),
                right: px(3.),
                height: px(21.),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..default()
            },
        ))
        .with_child(source::text(
            tr("Rule Violation", "Naruszenie zasad"),
            source::font(skins.font.clone(), false),
        ))
        .id();
    let body = commands
        .spawn((
            ScrollArea,
            Node {
                min_height: px(0.),
                flex_grow: 1.,
                flex_direction: FlexDirection::Column,
                overflow: Overflow::scroll_y(),
                ..default()
            },
        ))
        .id();
    commands.entity(window).add_children(&[caption, body]);
    let generation = state.generation;
    label(
        &mut commands,
        &skins,
        body,
        tr("Name:", "Nazwa postaci:"),
        0.,
    );
    editor(&mut commands, &skins, body, 2, &panel.fields[2]);
    // The named-report protocol supports a follow-up, not a quoted chat statement.
    if panel.named_selected {
        label(
            &mut commands,
            &skins,
            body,
            tr("Report conversation:", "Rozmowa o zgłoszeniu:"),
            9.,
        );
        let line = row(&mut commands, body, 16., 0.);
        editor(
            &mut commands,
            &skins,
            line,
            CONVERSATION_FIELD,
            &panel.conversation_message,
        );
        for (intent, caption) in [
            (Intent::ContinueConversation, tr("Reply", "Odpowiedz")),
            (Intent::CloseConversation, tr("End chat", "Zakończ")),
        ] {
            button(
                &mut commands,
                &skins,
                line,
                generation,
                Kind::Conversation(intent),
                caption,
                72.,
            );
        }
    } else {
        label(
            &mut commands,
            &skins,
            body,
            tr("Statement:", "Wypowiedź:"),
            9.,
        );
        let field = commands
            .spawn((
                input_node(),
                BackgroundColor(Color::srgba_u8(50, 50, 50, 150)),
                BorderColor::all(Color::srgb_u8(80, 80, 80)),
            ))
            .id();
        commands.entity(body).add_child(field);
    }
    label(&mut commands, &skins, body, tr("Reason:", "Powód:"), 9.);
    let list = choices(&mut commands, body, "reasonList", 100.);
    for (id, help) in reasons(panel.named_selected) {
        let name = help.lines().next().unwrap_or(&help);
        option(
            &mut commands,
            &skins,
            list,
            generation,
            Kind::Reason(id),
            name,
        );
    }
    label(
        &mut commands,
        &skins,
        body,
        tr("Action:", "Rodzaj naruszenia:"),
        9.,
    );
    let list = choices(&mut commands, body, "actionList", 60.);
    for (id, name) in actions() {
        option(
            &mut commands,
            &skins,
            list,
            generation,
            Kind::Action(id),
            name,
        );
    }
    if panel.named_selected {
        label(
            &mut commands,
            &skins,
            body,
            oteryn_client_ui::tr!("Suggestion only. Staff decide."),
            5.,
        );
        for group in suggestions().chunks(3) {
            let line = row(&mut commands, body, 20., 5.);
            for &(suggestion, name) in group {
                option(
                    &mut commands,
                    &skins,
                    line,
                    generation,
                    Kind::Suggestion(suggestion),
                    name,
                );
            }
        }
    }
    label(
        &mut commands,
        &skins,
        body,
        tr("Comment:", "Komentarz:"),
        if panel.named_selected { 5. } else { 9. },
    );
    editor(&mut commands, &skins, body, 4, &panel.fields[4]);
    let feedback = commands
        .spawn((
            ScrollArea,
            Node {
                height: px(31.),
                flex_shrink: 0.,
                overflow: Overflow::scroll_y(),
                ..default()
            },
        ))
        .id();
    commands.entity(body).add_child(feedback);
    let status = commands
        .spawn((
            Status,
            source::text("", source::font(skins.font.clone(), false)),
            Node {
                width: percent(100.),
                flex_shrink: 0.,
                ..default()
            },
        ))
        .try_insert(TextLayout::default())
        .id();
    commands.entity(feedback).add_child(status);
    let footer = row(&mut commands, window, 20., 0.);
    button(
        &mut commands,
        &skins,
        footer,
        generation,
        Kind::Send,
        tr("Send", "Wyślij"),
        64.,
    );
    button(
        &mut commands,
        &skins,
        footer,
        generation,
        Kind::Close,
        tr("Cancel", "Anuluj"),
        64.,
    );
    state.root = Some(root);
}
fn row(commands: &mut Commands, parent: Entity, height: f32, gap: f32) -> Entity {
    let line = commands
        .spawn(Node {
            height: px(height),
            column_gap: px(5.),
            margin: UiRect::top(px(gap)),
            flex_shrink: 0.,
            align_items: AlignItems::Center,
            justify_content: JustifyContent::End,
            ..default()
        })
        .id();
    commands.entity(parent).add_child(line);
    line
}
fn choices(commands: &mut Commands, parent: Entity, id: &'static str, height: f32) -> Entity {
    let outer = commands
        .spawn((
            Name::new(id),
            BackgroundColor(Color::srgb_u8(99, 99, 99)),
            BorderColor::all(Color::srgb_u8(31, 31, 31)),
            Node {
                height: px(height),
                flex_shrink: 0.,
                border: px(1.).all(),
                ..default()
            },
        ))
        .id();
    let list = commands
        .spawn((
            ScrollArea,
            ScrollPosition::default(),
            Node {
                flex_grow: 1.,
                min_width: px(0.),
                margin: UiRect::right(px(super::otui::SCROLL_W)),
                flex_direction: FlexDirection::Column,
                overflow: Overflow::scroll_y(),
                ..default()
            },
        ))
        .id();
    commands.entity(outer).add_child(list);
    super::hud_panes::scroll::spawn(commands, outer, None, list);
    commands.entity(parent).add_child(outer);
    list
}
fn label(commands: &mut Commands, skins: &Skins, parent: Entity, value: &str, gap: f32) {
    let label = commands
        .spawn((
            source::text(value, source::font(skins.font.clone(), false)),
            Node {
                height: px(15.),
                margin: UiRect::top(px(gap)),
                flex_shrink: 0.,
                ..default()
            },
        ))
        .id();
    commands.entity(parent).add_child(label);
}
fn input_node() -> Node {
    Node {
        height: px(16.),
        min_width: px(0.),
        flex_shrink: 0.,
        border: px(1.).all(),
        padding: UiRect::horizontal(px(1.)),
        ..default()
    }
}
fn editor(commands: &mut Commands, skins: &Skins, parent: Entity, index: usize, value: &str) {
    let mut text = EditableText::new(value);
    text.allow_newlines = index == 4;
    text.visible_lines = Some(1.);
    text.max_characters = Some(if index == 4 || index == CONVERSATION_FIELD {
        wire::MAX_COMMENT_BYTES
    } else {
        wire::MAX_TARGET_BYTES
    });
    let mut node = input_node();
    if index == CONVERSATION_FIELD {
        node.flex_grow = 1.;
        node.flex_shrink = 1.;
        node.flex_basis = px(0.);
    }
    let entity = commands
        .spawn((
            Field(index),
            TextInput,
            // A click focuses only a node with a tab index.
            bevy::input_focus::tab_navigation::TabIndex(0),
            text,
            TextCursorStyle::default(),
            source::font(skins.font.clone(), false),
            TextColor(source::TEXT_COLOR),
            TextLayout::default(),
            BackgroundColor(Color::srgb_u8(57, 57, 57)),
            BorderColor {
                top: Color::srgb_u8(31, 31, 31),
                left: Color::srgb_u8(31, 31, 31),
                right: Color::srgb_u8(113, 113, 113),
                bottom: Color::srgb_u8(113, 113, 113),
            },
            node,
        ))
        .id();
    commands.entity(parent).add_child(entity);
}
fn option(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    generation: u64,
    kind: Kind,
    name: &str,
) {
    let suggestion = matches!(kind, Kind::Suggestion(_));
    let entity = commands
        .spawn((
            bevy::ui_widgets::Button,
            bevy::input_focus::tab_navigation::TabIndex(0),
            Control { generation, kind },
            BackgroundColor(Color::NONE),
            Node {
                height: px(if suggestion { 20. } else { 16. }),
                flex_shrink: 0.,
                flex_grow: if suggestion { 1. } else { 0. },
                align_items: AlignItems::Center,
                padding: UiRect::horizontal(px(2.)),
                ..default()
            },
        ))
        .observe(activate)
        .id();
    let caption = commands
        .spawn((source::text(name, source::font(skins.font.clone(), false)),))
        .id();
    commands.entity(entity).add_child(caption);
    commands.entity(parent).add_child(entity);
}
fn button(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    generation: u64,
    kind: Kind,
    name: &str,
    width: f32,
) {
    let entity = commands
        .spawn((
            source::button(skins.buttons.clone(), width),
            Control { generation, kind },
        ))
        .observe(activate)
        .id();
    let caption = commands
        .spawn(source::button_caption(name, skins.font.clone()))
        .id();
    commands.entity(entity).add_child(caption);
    commands.entity(parent).add_child(entity);
}
fn activate(
    event: On<Activate>,
    guard: ModalGuard,
    controls: Query<&Control>,
    fields: Query<(Entity, &Field)>,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
) {
    if !guard.allows(event.entity) || owner.modal_active() || owner.phase != Phase::Playing {
        return;
    }
    let Ok(control) = controls.get(event.entity) else {
        return;
    };
    if control.generation != owner.generation() || state.generation != owner.generation() {
        return;
    }
    let Some(play) = &owner.play else {
        return;
    };
    state.send = None;
    match control.kind {
        Kind::Reason(id) => play.link.player_report_edit(0, id.to_string()),
        Kind::Action(id) => play.link.player_report_edit(1, id.to_string()),
        Kind::Close => play.link.rule_violation_close(),
        Kind::Suggestion(suggestion) => play.link.rule_violation_suggest(suggestion),
        Kind::Send | Kind::Conversation(_) => {
            if let Some(root) = state.root {
                state.send = Some(PendingSend {
                    control: event.entity,
                    root,
                    intent: match control.kind {
                        Kind::Conversation(intent) => intent,
                        _ => Intent::Violation,
                    },
                    fields: fields
                        .iter()
                        .map(|(entity, field)| (entity, field.0))
                        .collect(),
                });
            }
        }
    }
}
#[allow(clippy::too_many_arguments)] // Fields, controls, colours and status of one form are separate queries.
fn sync(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
    guard: ModalGuard,
    fields: Query<(Entity, &Field, &EditableText)>,
    controls: Query<(Entity, &Control)>,
    mut colors: Query<&mut BackgroundColor, With<Control>>,
    mut status: Query<&mut Text, With<Status>>,
) {
    if state.root.is_none() || state.generation != owner.generation() {
        return;
    }
    let Some(play) = &owner.play else {
        return;
    };
    let panel = play.link.player_report_panel();
    if !panel.open {
        state.send = None;
        return;
    }
    if state.send.as_ref().is_some_and(|pending| {
        owner.modal_active()
            || owner.phase != Phase::Playing
            || !guard.allows(pending.control)
            || state.root != Some(pending.root)
            || controls.get(pending.control).is_err()
            || controls.get(pending.control).is_ok_and(|(_, control)| {
                control.generation != owner.generation()
                    || !match control.kind {
                        Kind::Send => pending.intent == Intent::Violation,
                        Kind::Conversation(intent) => pending.intent == intent,
                        _ => false,
                    }
            })
            || fields.iter().count() != pending.fields.len()
            || pending.fields.iter().any(|(entity, index)| {
                fields.get(*entity).is_err()
                    || fields
                        .get(*entity)
                        .is_ok_and(|(_, field, _)| field.0 != *index)
            })
    }) {
        state.send = None;
    }
    let mut editing = false;
    for (entity, field, text) in &fields {
        editing |= crate::bevy_shell::pending_text::editing(text);
        play.link
            .player_report_edit(field.0, text.value().to_string());
        if panel.pending {
            commands.entity(entity).try_insert(InteractionDisabled);
        } else {
            commands.entity(entity).remove::<InteractionDisabled>();
        }
    }
    if !editing && let Some(pending) = state.send.take() {
        if pending.intent == Intent::Violation {
            play.link.rule_violation_send();
        } else {
            play.link.rule_violation_request(pending.intent);
        }
    }
    let panel = play.link.player_report_panel();
    for (entity, control) in &controls {
        let selected = match control.kind {
            Kind::Reason(id) => panel.fields[0].parse::<u8>() == Ok(id),
            Kind::Action(id) => panel.fields[1].parse::<u8>() == Ok(id),
            Kind::Suggestion(choice) => {
                panel.suggestion.unwrap_or(wire::SanctionSuggestion::None) == choice
            }
            _ => false,
        };
        if let Ok(mut color) = colors.get_mut(entity) {
            let next = if selected {
                Color::srgba_u8(255, 255, 255, 34)
            } else {
                Color::NONE
            };
            if color.0 != next {
                color.0 = next;
            }
        }
        let disabled = match control.kind {
            Kind::Send => editing || !play.link.rule_violation_can_send(),
            Kind::Conversation(intent) => editing || !play.link.rule_violation_can_request(intent),
            Kind::Close => false,
            Kind::Reason(_) | Kind::Action(_) | Kind::Suggestion(_) => panel.pending,
        };
        if disabled {
            commands.entity(entity).try_insert(InteractionDisabled);
        } else {
            commands.entity(entity).remove::<InteractionDisabled>();
        }
    }
    for mut text in &mut status {
        let help = panel.reason_help();
        let evidence = help.lines().nth(1).unwrap_or_default();
        let next = [panel.feedback.as_str(), panel.summary.as_str(), evidence]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        if text.0 != next {
            text.0 = next;
        }
    }
}

#[cfg(test)]
mod tests;
