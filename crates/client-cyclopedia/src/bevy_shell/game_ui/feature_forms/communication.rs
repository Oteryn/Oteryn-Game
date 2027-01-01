//! The communication window: ignored and allowed players.
use super::*;
use crate::bevy_shell::ui::sheet;

pub fn communication_caption(label: &'static str) -> &'static str {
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
pub enum CommunicationPart {
    Ignored,
    Allowed,
    Blacklist,
}

#[derive(Component)]
pub(super) struct CommunicationToggle(usize);

#[derive(Component)]
pub(super) struct CommunicationButton;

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

pub(super) fn communication_buttons(mut commands: Commands, buttons: CommunicationButtons) {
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
pub(super) fn update_communication(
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
    let names = |set: &oteryn_client_ui::chat::NameList| set.iter().collect::<Vec<_>>().join("\n");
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
pub(super) fn build_communication(
    commands: &mut Commands,
    skin: &Skins,
    root: Entity,
    content: Entity,
    generation: u64,
    layout: &Layout,
) {
    let row = |commands: &mut Commands, parent, gap| {
        let entity = commands
            .spawn(sheet::styled(
                "communication.row",
                Node {
                    column_gap: px(gap),
                    flex_shrink: 0.,
                    justify_content: JustifyContent::Center,
                    ..default()
                },
            ))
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
                source::frame(skin.inset.clone(), [1.; 4]),
                sheet::styled(
                    "communication.check",
                    Node {
                        width: percent(100.),
                        margin: UiRect::top(px(top)),
                        ..source::checkbox_row(true)
                    },
                ),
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
                sheet::styled(
                    "communication.heading",
                    Node {
                        margin: UiRect::top(px(top)),
                        flex_shrink: 0.,
                        ..default()
                    },
                ),
            ))
            .try_insert(TextColor(Color::srgb_u8(201, 201, 201)))
            .id();
        commands.entity(parent).add_child(text);
    };
    let columns = row(commands, content, 10.);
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
            .spawn(sheet::styled(
                "communication.column",
                Node {
                    min_width: px(0.),
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ))
            .id();
        commands.entity(columns).add_child(column);
        checkbox(commands, column, 6 + index, toggle, 0.);
        heading(commands, column, title, 11.);
        let outer = commands
            .spawn(sheet::styled(
                "communication.list.frame",
                Node {
                    width: percent(100.),
                    flex_shrink: 0.,
                    ..default()
                },
            ))
            .id();
        let list = commands
            .spawn((
                ScrollArea,
                sheet::background("communication.list"),
                sheet::border_color("communication.list"),
                sheet::styled(
                    "communication.list",
                    Node {
                        flex_grow: 1.,
                        min_width: px(0.),
                        margin: UiRect::right(px(super::super::otui::SCROLL_W)),
                        overflow: Overflow::scroll_y(),
                        flex_direction: FlexDirection::Column,
                        ..default()
                    },
                ),
            ))
            .id();
        let names = commands
            .spawn((
                part,
                source::text("", source::font(skin.font.clone(), false)),
                sheet::styled(
                    "communication.names",
                    Node {
                        flex_shrink: 0.,
                        width: percent(100.),
                        ..default()
                    },
                ),
            ))
            .id();
        commands.entity(list).add_child(names);
        commands.entity(outer).add_child(list);
        super::super::hud_panes::scroll::spawn(commands, outer, None, list);
        commands.entity(column).add_child(outer);
        let controls = row(commands, column, 10.);
        commands
            .entity(controls)
            .entry::<Node>()
            .and_modify(|mut node| {
                node.margin.top = px(7.);
                node.align_items = AlignItems::Center;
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
                sheet::background("communication.name"),
                BorderColor {
                    top: Color::srgb_u8(31, 31, 31),
                    left: Color::srgb_u8(31, 31, 31),
                    right: Color::srgb_u8(113, 113, 113),
                    bottom: Color::srgb_u8(113, 113, 113),
                },
                sheet::styled(
                    "communication.name",
                    Node {
                        min_width: px(0.),
                        ..default()
                    },
                ),
            ))
            .id();
        commands.entity(controls).add_child(field);
        button(commands, controls, Some(index), "Add", 43.);
        button(commands, controls, Some(index + 9), "Remove", 43.);
        heading(commands, column, settings, 12.);
        if index == 0 {
            checkbox(commands, column, 5, "Ignore Yelling", 7.);
            checkbox(commands, column, 4, "Ignore Private Messages", 5.);
        } else {
            checkbox(commands, column, 8, "Allow VIPs to message you", 7.);
        }
    }
    let status = commands
        .spawn((
            ScrollArea,
            sheet::styled(
                "communication.status",
                Node {
                    overflow: Overflow::scroll_y(),
                    flex_shrink: 0.,
                    width: percent(100.),
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
        ))
        .id();
    let extra = commands
        .spawn((
            CommunicationPart::Blacklist,
            source::text("", source::font(skin.font.clone(), false)),
            sheet::styled(
                "communication.blacklist",
                Node {
                    flex_shrink: 0.,
                    width: percent(100.),
                    ..default()
                },
            ),
        ))
        .try_insert(TextLayout::default())
        .id();
    commands.entity(status).add_child(extra);
    commands.entity(content).add_child(status);
    let rule = commands
        .spawn((
            sheet::styled(
                "communication.groove",
                Node {
                    flex_shrink: 0.,
                    ..default()
                },
            ),
            sheet::background("communication.groove"),
            crate::bevy_shell::local_art::skin::Dress::Groove,
        ))
        .id();
    commands.entity(content).add_child(rule);
    let actions = row(commands, content, 10.);
    commands
        .entity(actions)
        .entry::<Node>()
        .and_modify(|mut node| {
            node.justify_content = JustifyContent::End;
        });
    button(commands, actions, Some(2), "Blacklist", 110.);
    button(commands, actions, Some(3), "Remove from lists", 130.);
    button(commands, actions, None, "Close", 43.);
}
