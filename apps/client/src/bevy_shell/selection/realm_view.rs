//! Two-pane directory based on the Oteryn entry screen. Only directory measurements and owned characters enter the table.
use super::route::{Entry, PingCell};
use super::*;
use crate::bevy_shell::login::EntryArt;
use crate::bevy_shell::preview_selection::{Availability, capacity};
use crate::bevy_shell::ui::sheet;

const COLS: [f32; 5] = [22., 24., 14., 20., 20.];

/// The shared text role that covers this one in the other themes.
pub(super) fn ink(role: Role) -> Ink {
    match role {
        Role::SelectionMuted | Role::SelectionButtonDisabled => Ink::Muted,
        Role::RealmAccent | Role::CharacterAccent => Ink::Accent,
        Role::SelectionButtonPrimary => Ink::OnPrimary,
        _ => Ink::Text,
    }
}
pub(super) fn label(
    commands: &mut Commands,
    parent: Entity,
    face: &Handle<Font>,
    text: &str,
    size: f32,
    role: Role,
) -> Entity {
    let id = commands
        .spawn((
            Text::new(text),
            TextFont {
                font: face.clone().into(),
                font_size: FontSize::Px(size.clamp(11., 13.)),
                weight: bevy::text::FontWeight(if size >= 13. { 670 } else { 510 }),
                font_variations: bevy::text::FontVariations::builder()
                    .set(
                        bevy::text::FontVariationTag::WEIGHT,
                        (if size >= 13. { 670 } else { 510 }) as f32,
                    )
                    .build(),
                ..default()
            },
            Drawn::new(role),
            ink(role),
            TextLayout::no_wrap(),
            Pickable::IGNORE,
        ))
        .id();
    commands.entity(parent).add_child(id);
    id
}

fn child(commands: &mut Commands, parent: Entity, node: impl Bundle) -> Entity {
    let id = commands.spawn(node).id();
    commands.entity(parent).add_child(id);
    id
}

// Keep feedback independent of the selected interface theme and its restored gradient.
pub(super) fn feedback(commands: &mut Commands, parent: Entity) {
    use bevy::picking::events::{PointerEnter, PointerLeave};
    let tint = commands
        .spawn((
            Pickable::IGNORE,
            ChildOf(parent),
            sheet::styled(
                "selection.feedback",
                Node {
                    position_type: PositionType::Absolute,
                    width: percent(100.),
                    height: percent(100.),
                    ..default()
                },
            ),
        ))
        .id();
    fn clear(commands: &mut Commands, tint: Entity) {
        commands
            .entity(tint)
            .try_remove::<Paint>()
            .try_insert(BackgroundColor::default());
    }
    commands
        .entity(parent)
        .observe(move |_: On<PointerEnter>, mut c: Commands| {
            c.entity(tint).try_insert(Paint(Role::SelectionHover));
        })
        .observe(move |_: On<PointerLeave>, mut c: Commands| {
            clear(&mut c, tint);
        })
        .observe(move |_: On<PointerPress>, mut c: Commands| {
            c.entity(tint).try_insert(Paint(Role::SelectionPressed));
        })
        .observe(move |_: On<PointerRelease>, mut c: Commands| {
            clear(&mut c, tint);
        });
}

pub(super) fn style_row(commands: &mut Commands, row: Entity, selected: bool, disabled: bool) {
    if disabled {
        commands.entity(row).insert((
            InteractionDisabled,
            Paint(Role::SelectionRowDisabled),
            Surface::Inset,
        ));
    } else {
        if selected {
            commands.entity(row).insert((
                Checked,
                Paint(Role::SelectionRowSelected),
                Surface::Selected,
            ));
        } else {
            commands
                .entity(row)
                .insert((Paint(Role::SelectionRow), Surface::Inset));
        }
        feedback(commands, row);
    }
}

#[allow(clippy::too_many_arguments)] // One button takes its choice, size and state from the caller.
pub(super) fn button(
    commands: &mut Commands,
    _skin: &Skin,
    request: u64,
    choice: Choice,
    caption: &str,
    width: f32,
    disabled: bool,
    primary: bool,
    face: &Handle<Font>,
) -> Entity {
    let id = commands
        .spawn((
            bevy::ui_widgets::Button,
            bevy::input_focus::tab_navigation::TabIndex(0),
            sheet::styled(
                "selection.button",
                Node {
                    width: px(width),
                    flex_shrink: 0.,
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Center,
                    ..default()
                },
            ),
        ))
        .id();
    if disabled {
        commands
            .entity(id)
            .insert((Paint(Role::SelectionButtonDisabled), Surface::Inset));
    } else {
        if primary {
            commands
                .entity(id)
                .insert((Paint(Role::SelectionButtonPrimary), Surface::Primary));
        } else if matches!(choice, Choice::Channel) {
            commands.entity(id).insert(Paint(Role::SelectionLink));
        } else {
            commands
                .entity(id)
                .insert((Paint(Role::SelectionButton), Surface::Button));
        }
        feedback(commands, id);
    }
    label(
        commands,
        id,
        face,
        caption,
        13.,
        if disabled {
            Role::SelectionButtonDisabled
        } else if primary {
            Role::SelectionButtonPrimary
        } else {
            Role::SelectionButton
        },
    );
    tag_button(commands, id, request, choice);
    if disabled {
        commands.entity(id).insert(InteractionDisabled);
    }
    id
}

fn list(
    commands: &mut Commands,
    parent: Entity,
    name: &str,
    horizontal: bool,
    scroll: ScrollPosition,
) -> Entity {
    let e = child(
        commands,
        parent,
        sheet::styled_as(
            "selection.realm.list",
            Node {
                width: percent(100.),
                flex_direction: if horizontal {
                    FlexDirection::Row
                } else {
                    FlexDirection::Column
                },
                overflow: if horizontal {
                    Overflow::scroll_x()
                } else {
                    Overflow::scroll_y()
                },
                max_height: px(if horizontal { 65. } else { 320. }),
                ..default()
            },
        ),
    );
    commands.entity(e).insert((
        Name::new(name.to_owned()),
        bevy::ui_widgets::ScrollArea,
        scroll,
    ));
    commands
        .entity(e)
        .insert((Paint(Role::SelectionList), Surface::Inset));
    e
}

fn row_target(
    commands: &mut Commands,
    row: Entity,
    state: &PickerState,
    id: String,
    entry: Entry,
    selected: bool,
    disabled: bool,
) {
    let request = state.request.unwrap_or_default();
    commands
        .entity(row)
        .insert((
            state.route.stage,
            Target {
                request,
                choice: Choice::Route(entry),
            },
            PickerControl {
                request_id: request,
                id,
            },
            bevy::ui_widgets::Button,
            bevy::input_focus::tab_navigation::TabIndex(0),
        ))
        .observe(activate)
        .observe(channel_click);
    style_row(commands, row, selected, disabled);
}

fn matrix_cell(
    commands: &mut Commands,
    parent: Entity,
    face: &Handle<Font>,
    value: &str,
    col: usize,
    size: f32,
    compact: bool,
) -> Entity {
    let c = child(
        commands,
        parent,
        sheet::styled(
            "selection.cell",
            Node {
                width: percent(if compact {
                    [36., 39., 25.][col]
                } else {
                    COLS[col]
                }),
                justify_content: if col == 4 {
                    JustifyContent::FlexEnd
                } else {
                    JustifyContent::FlexStart
                },
                flex_shrink: 1.,
                align_items: AlignItems::Center,
                overflow: Overflow::clip(),
                ..default()
            },
        ),
    );
    label(
        commands,
        c,
        face,
        value,
        size,
        if size == 10. || col > 2 {
            Role::SelectionMuted
        } else {
            Role::SelectionText
        },
    )
}

pub(super) fn heading(
    commands: &mut Commands,
    panel: Entity,
    serif: &Handle<Font>,
    sans: &Handle<Font>,
    title: &str,
    subtitle: &str,
    short: bool,
) {
    let _ = (serif, short);
    let bar = child(
        commands,
        panel,
        sheet::styled(
            "selection.heading",
            Node {
                flex_shrink: 0.,
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..default()
            },
        ),
    );
    commands
        .entity(bar)
        .insert((Paint(Role::SelectionHeading), Surface::Header));
    label(commands, bar, sans, title, 13., Role::SelectionText);
    if !subtitle.is_empty() {
        let note = label(commands, panel, sans, subtitle, 11., Role::SelectionMuted);
        commands
            .entity(note)
            .insert(sheet::styled("selection.subtitle", Node::default()));
    }
}
pub(super) fn blocked(request: u64, channel: Option<&str>) -> bool {
    channel
        .and_then(|id| capacity(request, id))
        .is_some_and(|(state, _)| state != Availability::Open)
}

pub(super) struct DirectoryRow<'a> {
    pub world_name: &'a str,
    pub channels: &'a [crate::character_selection::ChannelChoice],
}
pub(super) struct Directory<'a> {
    pub id: u64,
    pub invalid: bool,
    pub rows: Vec<DirectoryRow<'a>>,
}
#[allow(clippy::too_many_arguments)] // The active request, its interaction state and shared art are separate resources.
pub(super) fn render(
    commands: &mut Commands,
    skin: &Skin,
    request: Directory<'_>,
    state: &PickerState,
    panel: Entity,
    focus: &mut InputFocus,
    art: Option<&EntryArt>,
    width: f32,
    scroll: ScrollPosition,
) -> Entity {
    let compact = width <= 650.;
    let phone = width <= 470.;
    let serif = art.map_or(&skin.font, |a| &a.sans);
    let sans = art.map_or(&skin.font, |a| &a.sans);
    let short = state.viewport.y <= 675;
    heading(
        commands,
        panel,
        serif,
        sans,
        "Wybierz świat i kanał",
        if request.invalid {
            "Wybrany kanał jest niedostępny"
        } else if request.id == u64::MAX {
            "Dane przykładowe"
        } else {
            ""
        },
        short || compact,
    );
    let columns = child(
        commands,
        panel,
        sheet::styled(
            "selection.realm.columns",
            Node {
                width: percent(100.),
                flex_direction: FlexDirection::Column,
                ..default()
            },
        ),
    );
    let world_list = list(
        commands,
        columns,
        "selection.worlds",
        true,
        if state.route.stage == Stage::Worlds {
            scroll.clone()
        } else {
            default()
        },
    );
    commands
        .entity(world_list)
        .entry::<Node>()
        .and_modify(|mut n| {
            n.height = px(42.);
            n.flex_shrink = 0.;
            n.column_gap = px(4.);
        });
    for (index, &entry) in state.route.worlds.iter().enumerate() {
        let Entry::World(i) = entry else { continue };
        let row = &request.rows[i];
        let b = child(
            commands,
            world_list,
            sheet::styled(
                "selection.world",
                Node {
                    width: px(0.),
                    flex_grow: 1.,
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    padding: UiRect::horizontal(px(if compact { 7. } else { 11. })),
                    flex_shrink: 0.,
                    ..default()
                },
            ),
        );
        row_target(
            commands,
            b,
            state,
            format!("selection.world.{index}"),
            entry,
            state.route.world_row == Some(i),
            false,
        );
        {
            let mark = child(
                commands,
                b,
                sheet::styled("selection.world.mark", Node::default()),
            );
            commands.entity(mark).insert((
                ImageNode::new(skin.world_shield.clone()),
                Drawn::new(if index == 1 {
                    Role::RealmShieldSecond
                } else {
                    Role::RealmShield
                }),
                Pickable::IGNORE,
            ));
        }
        let labels = child(
            commands,
            b,
            sheet::styled(
                "selection.world.labels",
                Node {
                    flex_direction: FlexDirection::Column,
                    overflow: Overflow::clip(),
                    ..default()
                },
            ),
        );
        label(
            commands,
            labels,
            serif,
            row.world_name,
            if compact { 13. } else { 14. },
            Role::SelectionText,
        );
    }
    let world = state.route.world_row.map(|i| &request.rows[i]);
    let right = child(
        commands,
        columns,
        sheet::styled(
            "selection.realm.channels",
            Node {
                width: percent(100.),
                flex_direction: FlexDirection::Column,
                ..default()
            },
        ),
    );
    let titles = child(
        commands,
        right,
        sheet::styled(
            "selection.realm.titles",
            Node {
                width: percent(100.),
                ..default()
            },
        ),
    );
    commands
        .entity(titles)
        .insert((Paint(Role::RealmColumns), Surface::Header));
    if phone {
        commands
            .entity(titles)
            .entry::<Node>()
            .and_modify(|mut n| n.display = Display::None);
    } else {
        for (col, name) in ["Kanał", "Tryb", "Ping", "Obłożenie", "Stan"]
            .into_iter()
            .enumerate()
        {
            matrix_cell(commands, titles, sans, name, col, 10., false);
        }
    }
    let channel_list = list(
        commands,
        right,
        "selection.channels",
        false,
        if state.route.stage == Stage::Channels {
            scroll
        } else {
            ScrollPosition::default()
        },
    );
    for (index, &entry) in state.route.channels.iter().enumerate() {
        let b = child(
            commands,
            channel_list,
            sheet::styled(
                "selection.channel.row",
                Node {
                    width: percent(100.),
                    height: px(if short && state.viewport.y < 560 {
                        30.
                    } else {
                        37.
                    }),
                    flex_shrink: 0.,
                    align_items: AlignItems::Center,
                    ..default()
                },
            ),
        );
        row_target(
            commands,
            b,
            state,
            format!("selection.channel.{index}"),
            entry,
            state.route.channel_cursor == index,
            matches!(entry,Entry::Channel(i,j) if blocked(request.id,Some(&request.rows[i].channels[j].id))),
        );
        match entry {
            Entry::DefaultChannel => {
                matrix_cell(commands, b, serif, "Automatyczny", 0, 16., phone);
                label(
                    commands,
                    b,
                    sans,
                    "Dobór przez serwer",
                    12.,
                    Role::RealmAccent,
                );
            }
            Entry::Channel(i, j) => {
                let ch = &request.rows[i].channels[j];
                let ms = ch.ping_ms();
                let sample = capacity(request.id, &ch.id);
                let unavailable = blocked(request.id, Some(&ch.id));
                let top = if phone {
                    commands.entity(b).entry::<Node>().and_modify(|mut n| {
                        n.flex_direction = FlexDirection::Column;
                        n.justify_content = JustifyContent::Center;
                    });
                    child(
                        commands,
                        b,
                        sheet::styled(
                            "selection.channel.top",
                            Node {
                                width: percent(100.),
                                align_items: AlignItems::Center,
                                ..default()
                            },
                        ),
                    )
                } else {
                    b
                };
                let name = child(
                    commands,
                    top,
                    sheet::styled(
                        "selection.channel.name",
                        Node {
                            width: percent(if phone { 36. } else { COLS[0] }),
                            overflow: Overflow::clip(),
                            align_items: AlignItems::Baseline,
                            ..default()
                        },
                    ),
                );
                let _ = index;
                label(
                    commands,
                    name,
                    serif,
                    &ch.name,
                    17.,
                    if unavailable {
                        Role::SelectionRowDisabled
                    } else {
                        Role::SelectionText
                    },
                );
                let mode = match ch.pvp_type {
                    oteryn_platform_contracts::DirectoryPvpType::OptionalPvp => "Opcjonalne PvP",
                    oteryn_platform_contracts::DirectoryPvpType::OpenPvp => "Otwarte PvP",
                };
                matrix_cell(commands, top, sans, mode, 1, 12., phone);
                let value = route::ping_text(ms);
                let ping = if phone {
                    let status = match sample {
                        Some((Availability::Open, _)) => "Wolny",
                        Some((Availability::Full, _)) => "Pełny",
                        Some((Availability::Offline, _)) => "Niedostępny",
                        None => "—",
                    };
                    matrix_cell(commands, top, sans, status, 2, 10., true);
                    let lower = child(
                        commands,
                        b,
                        sheet::styled(
                            "selection.channel.lower",
                            Node {
                                width: percent(100.),
                                align_items: AlignItems::Center,
                                ..default()
                            },
                        ),
                    );
                    label(commands, lower, sans, "Ping", 10., Role::SelectionMuted);
                    let ping = label(commands, lower, sans, &value, 10., Role::SelectionMuted);
                    let load = sample.and_then(|(_, v)| v).map_or_else(
                        || "Obłożenie: brak danych".to_owned(),
                        |(players, limit)| format!("Obłożenie: {players} / {limit}"),
                    );
                    label(commands, lower, sans, &load, 10., Role::SelectionMuted);
                    ping
                } else {
                    let ping = matrix_cell(commands, b, sans, &value, 2, 12., false);
                    if let Some((status, count)) = sample {
                        load_cell(commands, b, sans, status, count);
                    } else {
                        matrix_cell(commands, b, sans, "—", 3, 11., false);
                        matrix_cell(commands, b, sans, "—", 4, 11., false);
                    }
                    ping
                };
                commands.entity(ping).insert(PingCell {
                    request: request.id,
                    row: i,
                    channel: j,
                    displayed: ms,
                });
            }
            Entry::World(_) => {}
        }
        if let Entry::Channel(i, j) = entry
            && blocked(request.id, Some(&request.rows[i].channels[j].id))
        {
            commands.entity(b).with_child((
                sheet::styled(
                    "selection.channel.veil",
                    Node {
                        position_type: PositionType::Absolute,
                        width: percent(100.),
                        height: percent(100.),
                        ..default()
                    },
                ),
                Paint(Role::SelectionRowVeil),
                Pickable::IGNORE,
            ));
        }
    }
    let footer = child(
        commands,
        panel,
        sheet::styled(
            "selection.realm.footer",
            Node {
                width: percent(100.),
                justify_content: JustifyContent::SpaceBetween,
                align_items: AlignItems::Center,
                flex_wrap: FlexWrap::Wrap,
                padding: UiRect::axes(px(15.), px(if compact || short { 8. } else { 10. })),
                flex_shrink: 0.,
                ..default()
            },
        ),
    );
    commands
        .entity(footer)
        .insert((Paint(Role::SelectionFooter), Surface::Panel));
    let back = button(
        commands,
        skin,
        request.id,
        Choice::Cancel,
        "Wstecz",
        60.,
        false,
        false,
        sans,
    );
    commands.entity(back).insert(state.route.stage);
    commands.entity(footer).add_child(back);
    if world.is_none() {
        label(
            commands,
            right,
            sans,
            "Brak dostępnych światów dla postaci na tym koncie.",
            12.,
            Role::SelectionMuted,
        );
        for (c, t, w) in [
            (Choice::Create, "Utwórz postać", 105.),
            (Choice::Account, "Zarządzaj kontem", 115.),
            (Choice::Refresh, "Odśwież", 70.),
        ] {
            let b = button(commands, skin, request.id, c, t, w, false, false, sans);
            commands.entity(b).insert(state.route.stage);
            commands.entity(footer).add_child(b);
        }
    }
    let disabled = state.route.channels.is_empty()
        || world.is_none()
        || blocked(request.id, state.route.channel.as_deref());
    let next = button(
        commands,
        skin,
        request.id,
        Choice::Next,
        "Wybierz postać",
        if phone { 126. } else { 111. },
        disabled,
        true,
        sans,
    );
    commands.entity(next).insert(state.route.stage);
    commands.entity(footer).add_child(next);
    focus.set(if disabled { back } else { next }, FocusCause::Navigated);
    if state.route.stage == Stage::Worlds {
        world_list
    } else {
        channel_list
    }
}

pub(super) fn embedded_bitmap(images: &mut Assets<Image>, bytes: &[u8]) -> Handle<Image> {
    use bevy::image::{CompressedImageFormats, ImageFormat, ImageSampler, ImageType};
    Image::from_buffer(
        bytes,
        ImageType::Format(ImageFormat::Png),
        CompressedImageFormats::NONE,
        true,
        ImageSampler::linear(),
        default(),
    )
    .map(|im| images.add(im))
    .unwrap_or_default()
}

pub(super) fn backdrop(
    commands: &mut Commands,
    root: Entity,
    art: &EntryArt,
    _scene_frame: &Handle<Image>,
    width: f32,
    height: f32,
) -> Entity {
    let full = || Node {
        position_type: PositionType::Absolute,
        left: px(0.),
        top: px(0.),
        width: percent(100.),
        height: percent(100.),
        ..default()
    };
    let wall = child(commands, root, sheet::styled("selection.wall", full()));
    commands
        .entity(wall)
        .insert((Paint(Role::SelectionWall), Pickable::IGNORE));
    let narrow = width <= 600.;
    let (side, top, bottom) = if height <= 260. {
        (2., 1., 1.)
    } else {
        (0., 40., 40.)
    };
    let board = child(
        commands,
        root,
        sheet::styled(
            "selection.board",
            Node {
                position_type: PositionType::Absolute,
                left: px(side),
                right: px(side),
                top: px(top),
                bottom: px(bottom),
                overflow: Overflow::clip(),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..default()
            },
        ),
    );
    commands.entity(board).insert(Paint(Role::SelectionBoard));
    let inside = Vec2::new(
        (width - 2. * side - 2.).max(1.),
        (height - top - bottom - 2.).max(1.),
    );
    let image = Vec2::new(1672., 941.);
    let crop = inside * (image.x / inside.x).min(image.y / inside.y);
    let origin = (image - crop)
        * if narrow {
            Vec2::new(0.63, 0.45)
        } else {
            Vec2::new(0.5, 0.49)
        };
    let scene = child(commands, board, sheet::styled("selection.scene", full()));
    commands.entity(scene).insert((
        ImageNode {
            rect: Some(Rect::from_corners(origin, origin + crop)),
            image_mode: bevy::ui::widget::NodeImageMode::Stretch,
            ..ImageNode::new(art.brook.clone())
        },
        Pickable::IGNORE,
    ));
    let wash = child(commands, board, sheet::styled("selection.wash", full()));
    commands
        .entity(wash)
        .insert((Paint(Role::SelectionWash), Pickable::IGNORE));
    board
}
pub(super) fn panel(commands: &mut Commands, directory: bool, height: f32) -> Entity {
    commands
        .spawn((
            TabGroup {
                order: 5,
                modal: true,
            },
            sheet::styled(
                "selection.window",
                Node {
                    max_width: percent(95.),
                    width: px(if directory { 572. } else { 484. }),
                    max_height: percent(if height <= 260. {
                        100.
                    } else if height <= 420. {
                        96.
                    } else {
                        90.
                    }),
                    flex_direction: FlexDirection::Column,
                    overflow: Overflow::clip(),
                    ..default()
                },
            ),
            Paint(Role::SelectionPanel),
            Surface::Panel,
            // `Paint` supplies the colours.
            BoxShadow(vec![
                ShadowStyle {
                    x_offset: px(0.),
                    y_offset: px(24.),
                    spread_radius: px(0.),
                    blur_radius: px(45.),
                    ..default()
                },
                ShadowStyle {
                    x_offset: px(0.),
                    y_offset: px(0.),
                    spread_radius: px(3.),
                    blur_radius: px(0.),
                    ..default()
                },
            ]),
        ))
        .id()
}

#[cfg(test)]
#[test]
fn unavailable_selection_never_uses_the_active_row_style() {
    let mut world = World::new();
    let row = world.spawn(Node::default()).id();
    style_row(&mut world.commands(), row, true, true);
    world.flush();
    assert!(world.get::<InteractionDisabled>(row).is_some());
    assert!(world.get::<Checked>(row).is_none());
    assert!(world.get::<BackgroundGradient>(row).is_none());
    let expected =
        crate::bevy_shell::game_ui::options::theme::embedded_fill(Role::SelectionRowDisabled);
    assert_eq!(
        world.get::<BackgroundColor>(row).map(|fill| fill.0),
        Some(expected)
    );
}

mod channels;
use channels::{channel_click, load_cell};
