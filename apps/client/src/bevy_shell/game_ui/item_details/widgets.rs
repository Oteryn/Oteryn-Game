use super::*;
use crate::bevy_shell::{game_ui::parts::HoverText, local_art::controls::ButtonArt};
use bevy::{
    text::{EditableText, FontHinting, LineHeight, TextReadWriteMode},
    ui_widgets::{ScrollArea, TextInput},
};
use oteryn_client_ui_bevy as source;

const COPY: ButtonArt = ButtonArt::new(
    [
        "images/button-copytoclipboard-up.png",
        "images/button-copytoclipboard-down.png",
    ],
    20,
    20,
);
pub(super) struct Widgets {
    pub overlay: Entity,
    pub panel: Entity,
    pub(super) content: Option<Entity>,
}
/// Tibia's window of one item, and of a player with the slots on the body.
pub(super) const ITEM_WIDTH: f32 = 482.;
pub(super) const PLAYER_WIDTH: f32 = 700.;
/// A slot on the body and the picture in it; 5 between two slots.
const SLOT: f32 = 66.;
const PICTURE: f32 = 64.;
const STEP: f32 = SLOT + 5.;
/// The outer columns of the body stand lower than the middle one.
const LOWER: f32 = 36.;

/// The player whose equipment the window shows.
pub(super) fn player(model: &Panel) -> Option<EntityRef> {
    model
        .reply
        .as_ref()
        .filter(|reply| reply.status == 1)
        .and(match model.last_request {
            Some(Request::Player(entity)) => Some(entity),
            _ => None,
        })
}
pub(super) fn build(commands: &mut Commands, skin: &Skins) -> Widgets {
    let overlay = commands
        .spawn((
            Overlay,
            GameModal,
            crate::bevy_shell::ui::window_layout::WindowLayer("item_details"),
            GlobalZIndex(160),
            bevy::input_focus::tab_navigation::TabGroup {
                order: 2,
                modal: true,
            },
            Node {
                position_type: PositionType::Absolute,
                width: percent(100.),
                height: percent(100.),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
        ))
        .id();
    let panel = commands
        .spawn((
            crate::bevy_shell::window_drag::DraggableDialog,
            Name::new("inspect.window"),
            crate::bevy_shell::game_ui::install::dialog_frame(skin.frame.clone()),
            Node {
                width: px(ITEM_WIDTH),
                max_width: percent(95.),
                max_height: percent(95.),
                padding: UiRect {
                    top: px(29.),
                    ..px(16.).all()
                },
                flex_direction: FlexDirection::Column,
                ..default()
            },
        ))
        .id();
    commands.entity(overlay).add_child(panel);
    source::dialog_caption(
        commands,
        panel,
        caption("Inspect Object", "Oglądanie przedmiotu"),
        skin.font.clone(),
    );
    Widgets {
        overlay,
        panel,
        content: None,
    }
}
fn text(commands: &mut Commands, skin: &Skins, parent: Entity, value: impl Into<String>) {
    let entity = commands
        .spawn(source::text(value, source::font(skin.font.clone(), false)))
        .try_insert(TextLayout::default())
        .id();
    commands.entity(parent).add_child(entity);
}
/// The column and the row of each slot on the body, by the slot's number: the native slots and
/// the backpack as 10.
const BODY: [(u8, u8, u8); 10] = [
    (1, 2, 1),
    (2, 1, 1),
    (3, 2, 2),
    (4, 1, 2),
    (5, 3, 2),
    (6, 2, 3),
    (7, 2, 4),
    (8, 1, 3),
    (9, 3, 3),
    (10, 3, 1),
];

/// The slots of an inspected player with the pictures of what is worn (`renderInventorySlots`
/// of `inspect.lua`); a click shows the item.
fn worn(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    key: Key,
    items: &[InspectedItem],
    selected: usize,
    enabled: bool,
) {
    let body = commands
        .spawn((
            Name::new("inspect.body"),
            Node {
                width: percent(100.),
                height: px(3. * STEP + SLOT),
                flex_shrink: 0.,
                ..default()
            },
            ChildOf(parent),
        ))
        .id();
    // What the server lists beside the ten slots of the body.
    let others = commands
        .spawn((
            Node {
                width: percent(100.),
                column_gap: px(5.),
                row_gap: px(5.),
                flex_wrap: FlexWrap::Wrap,
                flex_shrink: 0.,
                ..default()
            },
            ChildOf(parent),
        ))
        .id();
    let cell = |place: Option<(u8, u8)>| {
        let mut node = Node {
            width: px(SLOT),
            height: px(SLOT),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            ..default()
        };
        if let Some((column, row)) = place {
            node.position_type = PositionType::Absolute;
            node.left = px(f32::from(column - 1) * STEP);
            node.top = px(f32::from(row - 1) * STEP + if column == 2 { 0. } else { LOWER });
        }
        (source::frame(skin.inset.clone(), [1.; 4]), node)
    };
    for (slot, column, row) in BODY {
        if !items.iter().any(|item| item.slot == slot) {
            commands.spawn((cell(Some((column, row))), ChildOf(body)));
        }
    }
    for (index, item) in items.iter().enumerate() {
        let place = BODY
            .iter()
            .find(|(slot, ..)| *slot == item.slot)
            .map(|(_, column, row)| (*column, *row));
        let mut shown = commands.spawn((
            Control {
                key,
                kind: Kind::Select(index),
            },
            bevy::ui_widgets::Button,
            bevy::input_focus::tab_navigation::TabIndex(0),
            cell(place),
            ChildOf(if place.is_some() { body } else { others }),
        ));
        if index == selected {
            shown.try_insert(Outline::new(px(1.), px(0.), Color::WHITE));
        }
        if !enabled {
            shown.try_insert(bevy::ui::InteractionDisabled);
        }
        let shown = shown.observe(activate).id();
        picture(commands, skin, shown, item);
    }
}

/// The picture of an item, or a mark while this build has none for it.
fn picture(commands: &mut Commands, skin: &Skins, parent: Entity, item: &InspectedItem) {
    match crate::play::PlayLink::definition_appearance(item.definition_ref) {
        Some(appearance) => {
            let picture =
                item_facts::picture(commands, parent, appearance, item.count, item.count > 1);
            commands
                .entity(picture)
                .entry::<Node>()
                .and_modify(|mut node| {
                    node.width = px(PICTURE);
                    node.height = px(PICTURE);
                });
        }
        None => text(commands, skin, parent, "?"),
    }
}

pub(super) fn render(
    commands: &mut Commands,
    skin: &Skins,
    widgets: &mut Widgets,
    key: Key,
    (model, view): (&Panel, &crate::play::PlayView),
    selection: bool,
    (selected_index, outfit): (usize, bool),
) {
    if let Some(content) = widgets.content.take() {
        commands.entity(content).despawn();
    }
    let content = commands
        .spawn(Node {
            width: percent(100.),
            min_height: px(0.),
            flex_direction: FlexDirection::Column,
            row_gap: px(10.),
            ..default()
        })
        .id();
    widgets.content = Some(content);
    commands.entity(widgets.panel).add_child(content);
    let scroll = commands
        .spawn((
            ScrollArea,
            crate::bevy_shell::game_ui::install::RememberScroll("item_details", 0),
            Node {
                width: percent(100.),
                max_height: px(460.),
                min_height: px(0.),
                overflow: Overflow::scroll_y(),
                flex_direction: FlexDirection::Column,
                row_gap: px(5.),
                ..default()
            },
        ))
        .id();
    commands.entity(content).add_child(scroll);
    let player = player(model);
    // A player's window has the body at the left and the text at the right.
    let (left, right) = if player.is_some() {
        let columns = commands
            .spawn((
                Node {
                    width: percent(100.),
                    min_height: px(317.),
                    flex_shrink: 0.,
                    column_gap: px(10.),
                    ..default()
                },
                ChildOf(scroll),
            ))
            .id();
        let mut column = |width: Val, grow: f32| {
            commands
                .spawn((
                    Node {
                        width,
                        flex_grow: grow,
                        flex_shrink: if grow > 0. { 1. } else { 0. },
                        min_width: px(0.),
                        flex_direction: FlexDirection::Column,
                        row_gap: px(5.),
                        ..default()
                    },
                    ChildOf(columns),
                ))
                .id()
        };
        (column(px(2. * STEP + SLOT), 0.), column(Val::Auto, 1.))
    } else {
        (scroll, scroll)
    };
    // The line of the clipboard stands beside the picture, else below the window's text.
    let mut told = None;
    if let Some(player) = player.filter(|_| outfit) {
        portrait::spawn(commands, skin, left, player);
    } else if let Some(reply) = model.reply.as_ref().filter(|reply| reply.status == 1) {
        let enabled = model.selected && !model.pending;
        if player.is_some() {
            worn(
                commands,
                skin,
                left,
                key,
                &reply.items,
                selected_index,
                enabled,
            );
        } else if reply.items.len() > 1 {
            for (index, item) in reply.items.iter().enumerate() {
                let row = commands
                    .spawn((
                        Control {
                            key,
                            kind: Kind::Select(index),
                        },
                        source::button(skin.buttons.clone(), 430.),
                    ))
                    .try_insert(Node {
                        width: percent(100.),
                        min_height: px(20.),
                        flex_shrink: 0.,
                        padding: UiRect::all(px(3.)),
                        ..default()
                    })
                    .observe(activate)
                    .id();
                if !enabled {
                    commands
                        .entity(row)
                        .try_insert(bevy::ui::InteractionDisabled);
                }
                let marker = if index == selected_index { "> " } else { "" };
                text(
                    commands,
                    skin,
                    row,
                    format!("{marker}{} ×{}", item.name, item.count),
                );
                commands.entity(scroll).add_child(row);
            }
        }
        if let Some(item) = reply.items.get(selected_index) {
            let header = commands
                .spawn((
                    Node {
                        width: percent(100.),
                        column_gap: px(5.),
                        align_items: AlignItems::End,
                        flex_shrink: 0.,
                        ..default()
                    },
                    ChildOf(right),
                ))
                .id();
            // The slot of a player already shows the picture.
            if player.is_none() {
                let icon = commands
                    .spawn((
                        Name::new("inspect.picture"),
                        Node {
                            width: px(SLOT),
                            height: px(SLOT),
                            flex_shrink: 0.,
                            justify_content: JustifyContent::Center,
                            align_items: AlignItems::Center,
                            ..default()
                        },
                        ChildOf(header),
                    ))
                    .id();
                picture(commands, skin, icon, item);
            }
            let words = commands
                .spawn((
                    Node {
                        flex_grow: 1.,
                        flex_basis: px(0.),
                        min_width: px(0.),
                        min_height: px(16.),
                        flex_direction: FlexDirection::Column,
                        justify_content: JustifyContent::End,
                        ..default()
                    },
                    ChildOf(header),
                ))
                .id();
            told = Some(words);
            text(
                commands,
                skin,
                words,
                format!("{} {}", caption("Inspecting", "Oglądasz:"), item.name),
            );
            let height = if player.is_some() { 296. } else { 150. };
            let chrome = commands
                .spawn((
                    Name::new("inspect.text"),
                    ScrollArea,
                    crate::bevy_shell::game_ui::install::RememberScroll("item_details", 1),
                    source::frame(skin.inset.clone(), [1.; 4]),
                    Node {
                        width: percent(100.),
                        height: px(height),
                        flex_shrink: 0.,
                        overflow: Overflow::scroll_y(),
                        padding: UiRect::all(px(5.)),
                        ..default()
                    },
                ))
                .id();
            commands.entity(right).add_child(chrome);
            let shown = item_text(item);
            // The editor does not grow with its text: about 60 letters fill a line of 13.
            let lines: usize = shown
                .lines()
                .map(|line| line.chars().count() / 60 + 1)
                .sum();
            let mut editor = EditableText::new(shown);
            editor.allow_newlines = true;
            let details = commands
                .spawn((
                    TextInput,
                    editor,
                    TextReadWriteMode::ReadOnly,
                    // A click focuses only a node with an index; without focus nothing is copied.
                    bevy::input_focus::tab_navigation::TabIndex(-1),
                    FontHinting::Enabled,
                    LineHeight::Px(13.),
                    source::font(skin.font.clone(), false),
                    TextColor(source::TEXT_COLOR),
                    TextLayout::default(),
                    Node {
                        width: percent(100.),
                        min_height: px((lines as f32 * 13.).max(height - 12.)),
                        flex_shrink: 0.,
                        ..default()
                    },
                ))
                .id();
            commands.entity(chrome).add_child(details);
        }
    }
    if !model.selected {
        text(
            commands,
            skin,
            scroll,
            caption(
                "Item inspection unavailable for this session",
                "Oglądanie przedmiotów jest niedostępne w tej sesji",
            ),
        );
    } else if model
        .reply
        .as_ref()
        .is_none_or(|reply| reply.items.is_empty())
        && !model.pending
        && model.feedback.is_empty()
    {
        text(
            commands,
            skin,
            scroll,
            caption(
                "Select an item to inspect",
                "Wybierz przedmiot, aby go obejrzeć",
            ),
        );
    }
    if model.selected
        && let Some(requests) = &model.permission_requests
    {
        if requests.is_empty() {
            text(
                commands,
                skin,
                scroll,
                caption(
                    "No pending inspection requests",
                    "Nikt nie prosi o obejrzenie Twoich przedmiotów",
                ),
            );
        }
        for &target in requests {
            let name = peer_name(view, target);
            let row = commands
                .spawn(Node {
                    align_items: AlignItems::Center,
                    column_gap: px(8.),
                    flex_shrink: 0.,
                    ..default()
                })
                .id();
            commands.entity(scroll).add_child(row);
            text(
                commands,
                skin,
                row,
                format!(
                    "{} {name}",
                    caption("Inspection request from", "Prośba o obejrzenie od:")
                ),
            );
            button(
                commands,
                skin,
                row,
                Control {
                    key,
                    kind: Kind::Grant(target),
                },
                caption("Grant", "Zezwól"),
                !model.pending,
                60.,
            );
            button(
                commands,
                skin,
                row,
                Control {
                    key,
                    kind: Kind::Deny(target),
                },
                caption("Deny / Revoke", "Odmów"),
                !model.pending,
                110.,
            );
        }
    }
    if model.selected && model.allow_inspection {
        text(
            commands,
            skin,
            scroll,
            caption(
                "Disable Allow Everyone to Inspect My Character in Options to make individual revocations take effect.",
                "Wyłącz w opcjach „Każdy może oglądać moją postać”, aby odebranie zgody pojedynczym graczom działało.",
            ),
        );
    }
    if model.selected && !model.pending {
        for &target in &model.confirmed_grants {
            let name = peer_name(view, target);
            let row = commands
                .spawn(Node {
                    align_items: AlignItems::Center,
                    column_gap: px(8.),
                    flex_shrink: 0.,
                    ..default()
                })
                .id();
            commands.entity(scroll).add_child(row);
            text(
                commands,
                skin,
                row,
                format!(
                    "{} {name}",
                    caption("Inspection access for", "Może Cię oglądać:")
                ),
            );
            let revoke = button_shell(
                commands,
                skin,
                row,
                caption("Revoke access", "Odbierz zgodę"),
                true,
                110.,
            );
            commands.entity(revoke).observe(
                move |event: On<Activate>,
                      guard: ModalGuard,
                      owner: NonSend<HostOwner>,
                      state: Res<State>| {
                    if guard.allows(event.entity)
                        && current(&owner, &state, key)
                        && let Some(play) = &owner.play
                    {
                        play.link.inspect(Request::Permission {
                            action: 3,
                            target: Some(target),
                        });
                    }
                },
            );
        }
    }
    // The shown item says itself that the answer has come.
    let arrived = model.feedback == tr!("Inspection received")
        && model
            .reply
            .as_ref()
            .is_some_and(|reply| !reply.items.is_empty());
    if !model.feedback.is_empty() && !arrived {
        text(commands, skin, content, &model.feedback);
    }
    let status = commands
        .spawn((
            ClipboardStatus,
            source::text("", source::font(skin.font.clone(), false)),
        ))
        .id();
    commands
        .entity(told.unwrap_or(scroll))
        .insert_children(0, &[status]);
    commands.spawn((
        Node {
            width: percent(100.),
            height: px(2.),
            border: UiRect::bottom(px(1.)),
            flex_shrink: 0.,
            ..default()
        },
        BackgroundColor(Color::srgb_u8(32, 32, 32)),
        BorderColor::all(Color::srgb_u8(105, 105, 105)),
        crate::bevy_shell::local_art::skin::Dress::Groove,
        ChildOf(content),
    ));
    let footer = commands
        .spawn((
            Name::new("inspect.footer"),
            Node {
                width: percent(100.),
                column_gap: px(5.),
                justify_content: JustifyContent::End,
                flex_wrap: FlexWrap::Wrap,
                flex_shrink: 0.,
                row_gap: px(5.),
                ..default()
            },
        ))
        .id();
    commands.entity(content).add_child(footer);
    let copy = Control {
        key,
        kind: Kind::Copy,
    };
    button(
        commands,
        skin,
        footer,
        copy,
        caption("Copy", "Kopiuj"),
        copy_text(model).is_some(),
        43.,
    );
    if player.is_some() {
        let button = commands
            .spawn((
                Control {
                    key,
                    kind: Kind::ToggleOutfit,
                },
                source::button(skin.buttons.clone(), 95.),
            ))
            .observe(activate)
            .id();
        let caption = commands
            .spawn(source::button_caption(
                if outfit {
                    caption("Equipment", "Ekwipunek")
                } else {
                    caption("Outfit", "Strój")
                },
                skin.font.clone(),
            ))
            .id();
        commands.entity(button).add_child(caption);
        commands
            .entity(button)
            .entry::<Node>()
            .and_modify(|mut node| node.align_self = AlignSelf::Center);
        commands.entity(left).add_child(button);
    }
    if ask_target(model).is_some() {
        button(
            commands,
            skin,
            footer,
            Control {
                key,
                kind: Kind::Ask,
            },
            caption("Ask", "Zapytaj"),
            true,
            43.,
        );
    }
    if model.selected {
        button(
            commands,
            skin,
            footer,
            Control {
                key,
                kind: Kind::Requests,
            },
            caption("Requests", "Prośby"),
            !model.pending,
            64.,
        );
    }
    for (kind, label, enabled, width) in [
        (
            Kind::Inspect,
            caption("Inspect selected", "Obejrzyj wybrany"),
            model.selected && !model.pending && selection,
            90.,
        ),
        (
            Kind::Refresh,
            caption("Refresh", "Odśwież"),
            model.selected && !model.pending && refresh_request(model).is_some(),
            50.,
        ),
        (
            Kind::Cyclopedia,
            caption("Cyclopedia", "Cyklopedia"),
            !model.pending
                && model.reply.as_ref().is_some_and(|reply| {
                    reply.status == 1
                        && reply
                            .items
                            .get(selected_index)
                            .is_some_and(|item| item.definition_ref != 0)
                }),
            64.,
        ),
        (
            Kind::Proficiency,
            caption("Proficiency", "Biegłość"),
            !model.pending
                && model.reply.as_ref().is_some_and(|reply| {
                    reply.status == 1
                        && reply.items.get(selected_index).is_some_and(|item| {
                            item.attributes.iter().any(|(label, value)| {
                                label == "Weapon Type"
                                    && matches!(
                                        value.split(',').next().map(str::trim),
                                        Some(
                                            "axe" | "club" | "distance" | "fist" | "sword" | "wand"
                                        )
                                    )
                            })
                        })
                }),
            64.,
        ),
        (Kind::Close, caption("Close", "Zamknij"), true, 43.),
    ] {
        button(
            commands,
            skin,
            footer,
            Control { key, kind },
            label,
            enabled,
            width,
        );
    }
}

fn peer_name(view: &crate::play::PlayView, target: EntityRef) -> String {
    view.inspection_requester_name(target).map_or_else(
        || format!("Player {:032x}", u128::from_be_bytes(target.identity)),
        str::to_owned,
    )
}

fn button(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    control: Control,
    label: &str,
    enabled: bool,
    width: f32,
) {
    let button = button_shell(commands, skin, parent, label, enabled, width);
    commands
        .entity(button)
        .try_insert(control)
        .observe(activate);
    if control.kind == Kind::Copy {
        commands
            .entity(button)
            .try_insert((COPY, HoverText(label.to_owned())))
            // The original's picture button stands alone at the left end.
            .entry::<Node>()
            .and_modify(|mut node| node.margin.right = Val::Auto);
    }
}

fn button_shell(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    label: &str,
    enabled: bool,
    width: f32,
) -> Entity {
    let button = commands
        .spawn(source::button(skin.buttons.clone(), width))
        .id();
    if !enabled {
        commands
            .entity(button)
            .try_insert(bevy::ui::InteractionDisabled);
    }
    let label = commands
        .spawn(source::button_caption(label, skin.font.clone()))
        .id();
    commands.entity(button).add_child(label);
    commands.entity(parent).add_child(button);
    button
}

#[cfg(test)]
mod picture_tests {
    use super::*;
    use crate::bevy_shell::local_art::tests::{TestResult, window_app, write};

    #[test]
    fn the_copy_button_is_the_players_picture_or_keeps_its_name() -> TestResult {
        for present in [true, false] {
            let folder = tempfile::tempdir()?;
            if present {
                for art in COPY.0 {
                    write(folder.path(), art)?;
                }
            }
            let (mut app, skins) = window_app(folder.path());
            let row = app.world_mut().spawn(Node::default()).id();
            let control = Control {
                key: Key {
                    generation: 1,
                    revision: 1,
                },
                kind: Kind::Copy,
            };
            button(
                &mut app.world_mut().commands(),
                &skins,
                row,
                control,
                "Copy",
                true,
                60.,
            );
            app.world_mut().flush();
            app.update();
            let world = app.world();
            let copy = world.get::<Children>(row).and_then(|row| row.first());
            let copy = *copy.ok_or("no button")?;
            let caption = world.get::<Children>(copy).and_then(|row| row.first());
            let caption = *caption.ok_or("no caption")?;
            let node = |entity| world.get::<Node>(entity).ok_or("no node");
            let side = if present { 20. } else { 60. };
            assert_eq!(node(copy)?.width, px(side));
            assert_eq!(node(caption)?.display == Display::None, present);
        }
        Ok(())
    }
}
