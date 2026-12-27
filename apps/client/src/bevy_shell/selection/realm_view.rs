//! Two-pane directory based on the Oteryn entry screen. Only directory measurements and owned characters enter the table.
use super::route::{Entry, PingCell};
use super::*;
use crate::bevy_shell::game_ui::options::theme::{Ink, Surface};
use crate::bevy_shell::login::EntryArt;
use crate::bevy_shell::preview_selection::{Availability, capacity};
use bevy::text::LetterSpacing;

const GOLD: Color = Color::srgb_u8(231, 203, 148);
const CREAM: Color = Color::srgb_u8(237, 236, 232);
const MUTED: Color = Color::srgb_u8(191, 191, 191);
const LINE: Color = Color::srgb_u8(36, 36, 36);
const ROW: Color = Color::srgb_u8(57, 57, 57);
const DIM: Color = Color::srgb_u8(39, 39, 39);
const COLS: [f32; 5] = [22., 24., 14., 20., 20.];

fn gradient(a: Color, b: Color) -> BackgroundGradient {
    BackgroundGradient::from(LinearGradient::to_right(vec![
        ColorStop::new(a, percent(0)),
        ColorStop::new(b, percent(100)),
    ]))
}
pub(super) fn label(
    commands: &mut Commands,
    parent: Entity,
    face: &Handle<Font>,
    text: &str,
    size: f32,
    color: Color,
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
            TextColor(color),
            TextLayout::no_wrap(),
            Pickable::IGNORE,
        ))
        .id();
    commands.entity(id).insert(if color == MUTED {
        Ink::Muted
    } else if color == GOLD {
        Ink::Accent
    } else {
        Ink::Text
    });
    commands.entity(parent).add_child(id);
    id
}

fn child(commands: &mut Commands, parent: Entity, node: Node) -> Entity {
    let id = commands.spawn(node).id();
    commands.entity(parent).add_child(id);
    id
}

fn surface(commands: &mut Commands, entity: Entity, color: Color, role: Surface) {
    commands
        .entity(entity)
        .insert((BackgroundColor(color), BorderColor::all(LINE), role));
}

fn grey(value: u8) -> Color {
    Color::srgb_u8(value, value, value)
}

fn vertical(top: u8, bottom: u8) -> BackgroundGradient {
    BackgroundGradient::from(LinearGradient::to_bottom(vec![
        ColorStop::new(grey(top), percent(0)),
        ColorStop::new(grey(bottom), percent(100)),
    ]))
}

fn edge(top: u8, bottom: u8) -> BorderColor {
    BorderColor {
        top: grey(top),
        left: grey(top),
        bottom: grey(bottom),
        right: grey(bottom),
    }
}

// Keep feedback independent of the selected interface theme and its restored gradient.
fn feedback(commands: &mut Commands, parent: Entity) {
    use bevy::picking::events::{PointerEnter, PointerLeave};
    let tint = commands
        .spawn((
            Pickable::IGNORE,
            BackgroundColor(Color::NONE),
            ChildOf(parent),
            Node {
                position_type: PositionType::Absolute,
                left: px(0.),
                top: px(0.),
                width: percent(100.),
                height: percent(100.),
                ..default()
            },
        ))
        .id();
    let hover = BackgroundColor(Color::srgba_u8(255, 255, 255, 18));
    commands
        .entity(parent)
        .observe(move |_: On<PointerEnter>, mut c: Commands| {
            c.entity(tint).try_insert(hover);
        })
        .observe(move |_: On<PointerLeave>, mut c: Commands| {
            c.entity(tint).try_insert(BackgroundColor(Color::NONE));
        })
        .observe(move |_: On<PointerPress>, mut c: Commands| {
            c.entity(tint)
                .try_insert(BackgroundColor(Color::srgba_u8(0, 0, 0, 56)));
        })
        .observe(move |_: On<PointerRelease>, mut c: Commands| {
            c.entity(tint).try_insert(BackgroundColor(Color::NONE));
        });
}

pub(super) fn style_row(commands: &mut Commands, row: Entity, selected: bool, disabled: bool) {
    if disabled {
        commands.entity(row).insert((
            InteractionDisabled,
            BackgroundColor(DIM),
            edge(52, 29),
            Surface::Inset,
        ));
    } else {
        if selected {
            commands.entity(row).insert((
                Checked,
                vertical(96, 75),
                BorderColor::all(GOLD),
                Surface::Selected,
                BackgroundColor(grey(75)),
            ));
        } else {
            commands.entity(row).insert((
                vertical(70, 54),
                edge(90, 31),
                Surface::Inset,
                BackgroundColor(ROW),
            ));
        }
        feedback(commands, row);
    }
}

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
            Node {
                width: px(width),
                height: px(29.),
                flex_shrink: 0.,
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                border: px(1.).all(),
                ..default()
            },
        ))
        .id();
    if disabled {
        commands
            .entity(id)
            .insert((BackgroundColor(grey(48)), edge(61, 33), Surface::Inset));
    } else {
        if primary {
            commands.entity(id).insert((
                vertical(112, 81),
                BorderColor::all(Color::srgb_u8(190, 178, 150)),
                Surface::Primary,
                BackgroundColor(grey(81)),
            ));
        } else if matches!(choice, Choice::Channel) {
            commands
                .entity(id)
                .insert((BackgroundColor(Color::NONE), BorderColor::all(Color::NONE)));
        } else {
            commands.entity(id).insert((
                vertical(81, 58),
                edge(117, 24),
                BackgroundColor(grey(58)),
                Surface::Button,
            ));
        }
        feedback(commands, id);
    }
    let text = label(
        commands,
        id,
        face,
        caption,
        13.,
        if disabled {
            grey(149)
        } else if primary {
            Color::srgb_u8(255, 244, 215)
        } else {
            CREAM
        },
    );
    if disabled {
        commands.entity(text).insert(Ink::Muted);
    } else if primary {
        commands.entity(text).insert(Ink::OnPrimary);
    }
    tag_button(commands, id, request, choice);
    if disabled {
        commands.entity(id).insert(InteractionDisabled);
    }
    id
}

fn pane(
    commands: &mut Commands,
    parent: Entity,
    title: &str,
    face: &Handle<Font>,
    width: Val,
) -> Entity {
    let p = child(
        commands,
        parent,
        Node {
            width,
            min_width: px(0.),
            min_height: px(0.),
            flex_direction: FlexDirection::Column,
            ..default()
        },
    );
    let caption = label(commands, p, face, title, 11., CREAM);
    commands.entity(caption).insert((
        LetterSpacing::Px(1.45),
        Node {
            margin: UiRect::bottom(px(8.)),
            ..default()
        },
    ));
    p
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
        Node {
            width: percent(100.),
            min_height: px(0.),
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
            border: px(1.).all(),
            ..default()
        },
    );
    commands.entity(e).insert((
        Name::new(name.to_owned()),
        bevy::ui_widgets::ScrollArea,
        scroll,
    ));
    surface(commands, e, DIM, Surface::Inset);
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

fn character_count(n: usize) -> String {
    let noun = if n == 1 {
        "postać"
    } else if (2..=4).contains(&(n % 10)) && !(12..=14).contains(&(n % 100)) {
        "postacie"
    } else {
        "postaci"
    };
    format!("{n} {noun}")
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
            min_width: px(0.),
            flex_shrink: 1.,
            align_items: AlignItems::Center,
            overflow: Overflow::clip(),
            ..default()
        },
    );
    label(
        commands,
        c,
        face,
        value,
        size,
        if size == 10. || col > 2 { MUTED } else { CREAM },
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
        Node {
            margin: UiRect::all(px(3.)),
            height: px(25.),
            flex_shrink: 0.,
            align_items: AlignItems::Center,
            justify_content: JustifyContent::Center,
            ..default()
        },
    );
    surface(commands, bar, Color::srgb_u8(36, 36, 36), Surface::Header);
    label(commands, bar, sans, title, 13., CREAM);
    if !subtitle.is_empty() {
        let note = label(commands, panel, sans, subtitle, 11., MUTED);
        commands.entity(note).insert(Node {
            margin: UiRect {
                left: px(16.),
                top: px(12.),
                ..default()
            },
            ..default()
        });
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
        Node {
            width: percent(100.),
            min_height: px(0.),
            flex_direction: FlexDirection::Column,
            row_gap: px(9.),
            padding: UiRect::axes(px(15.), px(7.)),
            ..default()
        },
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
            Node {
                width: px(0.),
                flex_grow: 1.,
                justify_content: JustifyContent::Center,
                min_width: px(125.),
                height: px(40.),
                align_items: AlignItems::Center,
                column_gap: px(9.),
                padding: UiRect::horizontal(px(if compact { 7. } else { 11. })),
                border: px(1.).all(),
                flex_shrink: 0.,
                ..default()
            },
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
                Node {
                    width: px(20.),
                    height: px(26.),
                    ..default()
                },
            );
            commands.entity(mark).insert((
                ImageNode {
                    color: if index == 1 {
                        Color::srgb_u8(140, 209, 255)
                    } else {
                        Color::WHITE
                    },
                    ..ImageNode::new(skin.world_shield.clone())
                },
                Pickable::IGNORE,
            ));
        }
        let labels = child(
            commands,
            b,
            Node {
                flex_direction: FlexDirection::Column,
                min_width: px(0.),
                overflow: Overflow::clip(),
                ..default()
            },
        );
        label(
            commands,
            labels,
            serif,
            row.world_name,
            if compact { 13. } else { 14. },
            CREAM,
        );
    }
    let world = state.route.world_row.map(|i| &request.rows[i]);
    let right = child(
        commands,
        columns,
        Node {
            width: percent(100.),
            min_height: px(0.),
            flex_direction: FlexDirection::Column,
            ..default()
        },
    );
    let titles = child(
        commands,
        right,
        Node {
            width: percent(100.),
            padding: UiRect::axes(px(10.), px(8.)),
            border: px(1.).all(),
            ..default()
        },
    );
    surface(
        commands,
        titles,
        Color::srgb_u8(48, 48, 48),
        Surface::Header,
    );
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
            Node {
                width: percent(100.),
                height: px(if short && state.viewport.y < 560 {
                    30.
                } else {
                    37.
                }),
                flex_shrink: 0.,
                align_items: AlignItems::Center,
                padding: UiRect::horizontal(px(10.)),
                border: px(1.).all(),
                ..default()
            },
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
                label(commands, b, sans, "Dobór przez serwer", 12., GOLD);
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
                        Node {
                            width: percent(100.),
                            align_items: AlignItems::Center,
                            ..default()
                        },
                    )
                } else {
                    b
                };
                let name = child(
                    commands,
                    top,
                    Node {
                        width: percent(if phone { 36. } else { COLS[0] }),
                        min_width: px(0.),
                        overflow: Overflow::clip(),
                        column_gap: px(6.),
                        align_items: AlignItems::Baseline,
                        ..default()
                    },
                );
                let _ = index;
                label(
                    commands,
                    name,
                    serif,
                    &ch.name,
                    17.,
                    if unavailable {
                        Color::srgb_u8(138, 138, 138)
                    } else {
                        CREAM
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
                        Node {
                            width: percent(100.),
                            align_items: AlignItems::Center,
                            column_gap: px(12.),
                            ..default()
                        },
                    );
                    label(commands, lower, sans, "Ping", 10., MUTED);
                    let ping = label(commands, lower, sans, &value, 10., MUTED);
                    let load = sample.and_then(|(_, v)| v).map_or_else(
                        || "Obłożenie: brak danych".to_owned(),
                        |(players, limit)| format!("Obłożenie: {players} / {limit}"),
                    );
                    label(commands, lower, sans, &load, 10., MUTED);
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
                Node {
                    position_type: PositionType::Absolute,
                    left: px(0.),
                    top: px(0.),
                    width: percent(100.),
                    height: percent(100.),
                    ..default()
                },
                BackgroundColor(Color::srgba_u8(35, 35, 35, 96)),
                Pickable::IGNORE,
            ));
        }
    }
    let footer = child(
        commands,
        panel,
        Node {
            width: percent(100.),
            justify_content: JustifyContent::SpaceBetween,
            align_items: AlignItems::Center,
            flex_wrap: FlexWrap::Wrap,
            border: UiRect::top(px(1.)),
            padding: UiRect::axes(px(15.), px(if compact || short { 8. } else { 10. })),
            flex_shrink: 0.,
            ..default()
        },
    );
    surface(commands, footer, Color::srgb_u8(55, 55, 55), Surface::Panel);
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
            MUTED,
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
    let wall = child(commands, root, full());
    commands.entity(wall).insert((
        BackgroundColor(Color::srgb_u8(25, 25, 25)),
        Pickable::IGNORE,
    ));
    let narrow = width <= 600.;
    let (side, top, bottom) = if height <= 260. {
        (2., 1., 1.)
    } else {
        (0., 40., 40.)
    };
    let board = child(
        commands,
        root,
        Node {
            position_type: PositionType::Absolute,
            left: px(side),
            right: px(side),
            top: px(top),
            bottom: px(bottom),
            border: px(1.).all(),
            overflow: Overflow::clip(),
            align_items: AlignItems::Center,
            justify_content: JustifyContent::Center,
            ..default()
        },
    );
    commands
        .entity(board)
        .insert(BorderColor::all(Color::srgba_u8(93, 93, 93, 166)));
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
    let scene = child(commands, board, full());
    commands.entity(scene).insert((
        ImageNode {
            rect: Some(Rect::from_corners(origin, origin + crop)),
            image_mode: bevy::ui::widget::NodeImageMode::Stretch,
            ..ImageNode::new(art.brook.clone())
        },
        Pickable::IGNORE,
    ));
    let wash = child(commands, board, full());
    commands.entity(wash).insert((
        BackgroundColor(Color::srgba_u8(12, 12, 12, 20)),
        Pickable::IGNORE,
    ));
    board
}
pub(super) fn panel(commands: &mut Commands, directory: bool, height: f32) -> Entity {
    let area = commands
        .spawn((
            Name::new("selection.window"),
            TabGroup {
                order: 5,
                modal: true,
            },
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
                border: px(1.).all(),
                flex_direction: FlexDirection::Column,
                min_height: px(0.),
                overflow: Overflow::clip(),
                ..default()
            },
            BorderColor::all(Color::srgb_u8(23, 23, 23)),
            BackgroundColor(Color::srgb_u8(53, 53, 53)),
            Surface::Panel,
            vertical(67, 54),
        ))
        .id();
    commands.entity(area).insert(BoxShadow(vec![
        ShadowStyle {
            color: Color::srgba_u8(5, 5, 5, 168),
            x_offset: px(0.),
            y_offset: px(24.),
            spread_radius: px(0.),
            blur_radius: px(45.),
        },
        ShadowStyle {
            color: Color::srgba_u8(18, 18, 18, 218),
            x_offset: px(0.),
            y_offset: px(0.),
            spread_radius: px(3.),
            blur_radius: px(0.),
        },
    ]));
    area
}

fn channel_click(
    click: On<PointerClick>,
    targets: Query<&Target, Without<InteractionDisabled>>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    mut state: ResMut<PickerState>,
    settings: Option<Res<bevy::picking::PickingSettings>>,
) {
    if click.button != bevy::picking::pointer::PointerButton::Primary || !guard.allows(click.entity)
    {
        return;
    }
    let Ok(target) = targets.get(click.entity) else {
        return;
    };
    let Choice::Route(entry @ (Entry::Channel(_, _) | Entry::DefaultChannel)) = target.choice
    else {
        return;
    };
    let Some(request) = owner
        .selection
        .pending()
        .filter(|r| state.request == Some(r.id) && target.request == r.id)
    else {
        return;
    };
    if state.route.stage == Stage::Characters || !state.route.channels.contains(&entry) {
        return;
    }
    if let Entry::Channel(i, j) = entry
        && blocked(request.id, Some(&request.rows[i].channels[j].id))
    {
        return;
    }
    let now = std::time::Instant::now();
    let interval = settings.as_deref().map_or_else(
        || bevy::picking::PickingSettings::default().multi_click_interval,
        |s| s.multi_click_interval,
    );
    let double = state
        .route
        .last_click
        .is_some_and(|(previous, at)| previous == entry && now.duration_since(at) <= interval);
    state.route.last_click = Some((entry, now));
    if double || click.count >= 2 {
        state.choose(entry, &request.rows);
        state.proceed(&request.rows);
        state.route.last_click = None;
        state.revision = state.revision.wrapping_add(1);
    }
}

fn load_cell(
    commands: &mut Commands,
    row: Entity,
    face: &Handle<Font>,
    status: Availability,
    count: Option<(u16, u16)>,
) {
    if let Some((players, limit)) = count {
        let col = child(
            commands,
            row,
            Node {
                width: percent(COLS[3]),
                flex_direction: FlexDirection::Column,
                row_gap: px(3.),
                ..default()
            },
        );
        label(
            commands,
            col,
            face,
            &format!("{players} / {limit}"),
            10.,
            MUTED,
        );
        let meter = child(
            commands,
            col,
            Node {
                width: percent(86.),
                max_width: px(80.),
                height: px(6.),
                border: px(1.).all(),
                ..default()
            },
        );
        surface(commands, meter, Color::srgb_u8(25, 25, 25), Surface::Inset);
        let ratio = f32::from(players) / f32::from(limit);
        let fill = child(
            commands,
            meter,
            Node {
                width: percent(100. * ratio),
                height: percent(100.),
                ..default()
            },
        );
        let (start, end) = if status == Availability::Full {
            (Color::srgb_u8(167, 138, 109), Color::srgb_u8(167, 138, 109))
        } else if ratio >= 0.8 {
            (Color::srgb_u8(158, 131, 79), Color::srgb_u8(218, 187, 125))
        } else {
            (Color::srgb_u8(101, 137, 112), Color::srgb_u8(162, 185, 154))
        };
        commands
            .entity(fill)
            .insert((gradient(start, end), Pickable::IGNORE));
    } else {
        matrix_cell(commands, row, face, "—", 3, 11., false);
    }
    let col = child(
        commands,
        row,
        Node {
            width: percent(COLS[4]),
            justify_content: JustifyContent::FlexEnd,
            column_gap: px(7.),
            align_items: AlignItems::Center,
            overflow: Overflow::clip(),
            ..default()
        },
    );
    let (caption, _color) = match status {
        Availability::Open => ("Wolny", Color::srgb_u8(161, 196, 151)),
        Availability::Full => ("Pełny", Color::srgb_u8(191, 152, 106)),
        Availability::Offline => ("Niedostępny", Color::srgb_u8(174, 185, 175)),
    };
    label(
        commands,
        col,
        face,
        caption,
        11.,
        if status == Availability::Open {
            CREAM
        } else {
            MUTED
        },
    );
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
    assert_eq!(
        world.get::<BackgroundColor>(row).map(|fill| fill.0),
        Some(DIM)
    );
}
