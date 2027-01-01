//! The parts of the Task Board window after OTClient's `main_taskboard.html`: a strip of tabs,
//! one scrolled page of framed cards, and a footer.
use super::*;
use crate::bevy_shell::ui::sheet;
use crate::bevy_shell::{
    game_ui::parts::{HoverText, exact},
    gameplay_dialogs::popup::context_caption,
};
use bevy::ui::{Checked, InteractionDisabled};

/// One framed offer, task or reward; its `Entry` keeps the action of the button.
#[derive(Default)]
pub struct Card {
    pub title: String,
    pub picture: Picture,
    pub lines: Vec<Line>,
    /// The caption of the button; a card without one is only read.
    pub button: Option<String>,
    /// The rarity of a bounty and whether the bonus chance raised it.
    pub rarity: Option<(u8, bool)>,
    /// The Bestiary entry of the creature is finished.
    pub known: bool,
    /// The kind of a shop reward.
    pub reward: Option<u8>,
    /// A path of the talisman, which has its own panel under the bounties.
    pub talisman: bool,
}
/// One line of a card.
pub struct Line {
    text: String,
    mark: Option<Mark>,
}
impl Line {
    pub(super) fn marked(text: impl Into<String>, mark: Mark) -> Self {
        Self {
            text: text.into(),
            mark: Some(mark),
        }
    }
}
impl From<String> for Line {
    fn from(text: String) -> Self {
        Self { text, mark: None }
    }
}
impl From<&str> for Line {
    fn from(text: &str) -> Self {
        text.to_owned().into()
    }
}
/// Where a row stands on the page.
#[derive(Default)]
pub enum Place {
    /// On a line of its own.
    #[default]
    Line,
    /// In the framed panel of the board's settings.
    Setup,
    /// One of several equal choices in columns.
    Choice,
    Card(Card),
    /// The caption of a framed panel that takes the cards after it.
    Heading,
    /// A text over the paths of the talisman.
    Talisman,
}
#[derive(Clone, Copy, PartialEq)]
enum Group {
    Setup,
    Grid,
    /// The bounties to choose from, framed and in the middle.
    Offers,
    /// The tasks of one of the two weekly panels.
    Tasks,
    /// The texts over the paths of the talisman and the paths themselves.
    TalismanTexts,
    TalismanPaths,
}
impl Place {
    fn group(&self, tab: Tab) -> Option<Group> {
        match self {
            Self::Line | Self::Heading => None,
            Self::Setup => Some(Group::Setup),
            Self::Talisman => Some(Group::TalismanTexts),
            Self::Card(card) if card.talisman => Some(Group::TalismanPaths),
            Self::Card(_) if tab == Tab::Bounty => Some(Group::Offers),
            Self::Card(_) if tab == Tab::Weekly => Some(Group::Tasks),
            Self::Choice | Self::Card(_) => Some(Group::Grid),
        }
    }
}
/// The four parts under the caption, from top to bottom.
pub(super) struct Panes {
    pub tabs: Entity,
    pub head: Entity,
    pub page: Entity,
    pub footer: Entity,
}
/// Marks the scrolled page and the footer for the layout tests.
#[derive(Component)]
pub struct Page;
#[derive(Component)]
pub struct Footer;

const GAP: f32 = 10.;
/// Four cards or choices stand side by side in the 1000 pixel window.
const CARD: f32 = 229.;
/// The width of a bounty and of a shop offer, three in a row, and the height of each.
const WIDE_CARD: f32 = 296.;
const BOUNTY_HEIGHT: f32 = 251.;
const OFFER_HEIGHT: f32 = 146.;
/// One of the two weekly panels, and a task in its three columns.
const TASKS: [f32; 2] = [465., 347.];
const TASK: [f32; 2] = [144., 100.];
/// The least height of the talisman's panel and the width of one of its four paths.
const TALISMAN: f32 = 122.;
const PATH: f32 = 224.;

/// The overlay and the window with its caption, which stay while the content is drawn again.
pub(super) fn window(commands: &mut Commands, skins: &Skins) -> Entity {
    let root = commands
        .spawn((
            Root,
            GameModal,
            crate::bevy_shell::ui::window_layout::WindowLayer("task_board"),
            GlobalZIndex(159),
            sheet::styled(
                "task_board.overlay",
                Node {
                    position_type: PositionType::Absolute,
                    width: percent(100.),
                    height: percent(100.),
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Center,
                    ..default()
                },
            ),
        ))
        .id();
    let frame = commands
        .spawn((
            crate::bevy_shell::window_drag::DraggableDialog,
            bevy::input_focus::tab_navigation::TabGroup {
                order: 3,
                modal: true,
            },
            crate::bevy_shell::game_ui::dialog::dialog_frame(skins.frame.clone()),
            sheet::styled(
                "task_board.window",
                Node {
                    max_width: percent(100.),
                    max_height: percent(100.),
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
            ChildOf(root),
        ))
        .id();
    source::dialog_caption(commands, frame, tr!("Task Board"), skins.font.clone());
    frame
}

pub(super) fn panes(commands: &mut Commands, skins: &Skins, frame: Entity, tab: Tab) -> Panes {
    let tabs = commands
        .spawn((
            sheet::styled(
                "task_board.tabs",
                Node {
                    width: percent(100.),
                    flex_shrink: 0.,
                    ..default()
                },
            ),
            ChildOf(frame),
        ))
        .id();
    let head = commands
        .spawn((
            sheet::styled(
                "task_board.head",
                Node {
                    width: percent(100.),
                    flex_direction: FlexDirection::Column,
                    flex_shrink: 0.,
                    ..default()
                },
            ),
            ChildOf(frame),
        ))
        .id();
    let page = commands
        .spawn((
            Page,
            source::frame(skins.inset.clone(), [1.; 4]),
            sheet::styled(
                "task_board.page",
                Node {
                    width: percent(100.),
                    flex_grow: 1.,
                    flex_basis: px(0.),
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::FlexStart,
                    overflow: Overflow::scroll_y(),
                    ..default()
                },
            ),
            bevy::ui_widgets::ScrollArea,
            crate::bevy_shell::game_ui::dialog::RememberScroll("task_board", tab as u32),
            ChildOf(frame),
        ))
        .id();
    let footer = commands
        .spawn((
            sheet::border_color("task_board.footer"),
            sheet::styled(
                "task_board.footer",
                Node {
                    width: percent(100.),
                    flex_direction: FlexDirection::Column,
                    flex_shrink: 0.,
                    ..default()
                },
            ),
            ChildOf(frame),
        ))
        .id();
    Panes {
        tabs,
        head,
        page,
        footer,
    }
}

pub fn tabs(commands: &mut Commands, skins: &Skins, strip: Entity, state: &State) {
    for (name, tab, file) in [
        (
            tr!("Bounty Tasks"),
            Tab::Bounty,
            "images/taskboard/icon-bountytasks.png",
        ),
        (
            context_caption("Weekly Tasks", "Zadania tygodniowe"),
            Tab::Weekly,
            "images/taskboard/icon-weeklytasks.png",
        ),
        (
            context_caption("Hunting Task Shop", "Sklep"),
            Tab::Shop,
            "images/taskboard/icon-huntingtaskshop.png",
        ),
    ] {
        let entity = widget(commands, skins, strip, state, name, Some(Kind::Tab(tab)));
        commands.entity(entity).try_insert(sheet::styled(
            "task_board.tab",
            Node {
                flex_grow: 1.,
                flex_basis: px(0.),
                min_width: px(0.),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                overflow: Overflow::clip(),
                ..default()
            },
        ));
        if tab == state.tab {
            commands.entity(entity).try_insert(Checked);
        }
        // The picture stands at the left end, the caption stays in the middle.
        let icon = Picture::Local(LocalPicture::whole(file, 32, 32), Box::default());
        let icon = picture(commands, skins, entity, &icon, 32.);
        commands
            .entity(icon)
            .entry::<Node>()
            .and_modify(|mut node| {
                node.position_type = PositionType::Absolute;
                node.left = px(10.);
            });
    }
}

/// The points of the player at the left, the board's own buttons and Close at the right.
pub fn footer(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    state: &State,
    panel: &TaskBoardPanel,
) {
    let bar = commands
        .spawn((
            Footer,
            sheet::styled(
                "task_board.footer.bar",
                Node {
                    width: percent(100.),
                    flex_wrap: FlexWrap::Wrap,
                    ..default()
                },
            ),
            ChildOf(parent),
        ))
        .id();
    if let Some(reply) = &panel.weekly {
        for (amount, picture, name) in [
            (
                reply.bounty_points,
                pictures::BOUNTY_POINTS,
                context_caption("Bounty points", "Punkty zleceń"),
            ),
            (
                reply.points,
                pictures::TASK_POINTS,
                context_caption("Hunting task points", "Punkty zadań"),
            ),
            (reply.soulseals, pictures::SOULSEALS, tr!("Soulseals")),
        ] {
            let field = commands
                .spawn((
                    source::frame(skins.inset.clone(), [1.; 4]),
                    HoverText(name.to_owned()),
                    sheet::styled(
                        "task_board.points",
                        Node {
                            flex_shrink: 0.,
                            justify_content: JustifyContent::FlexEnd,
                            align_items: AlignItems::Center,
                            ..default()
                        },
                    ),
                    ChildOf(bar),
                ))
                .id();
            widget(commands, skins, field, state, &amount.to_string(), None);
            exact(commands, skins, field, picture);
        }
    }
    let store = Some(Kind::Store);
    let store = widget(commands, skins, bar, state, tr!("Task Store offers"), store);
    low(commands, store, 100.);
    let refresh = widget(
        commands,
        skins,
        bar,
        state,
        tr!("Refresh"),
        Some(Kind::Refresh),
    );
    low(commands, refresh, 66.);
    if panel.pending || !panel.selected {
        disable(commands, refresh);
    }
    // The pages of ours that the original has no tab for.
    for (name, tab) in [
        (tr!("Preferred / unwanted"), Tab::Preferences),
        (tr!("Soulseals"), Tab::Soulseals),
    ] {
        let page = widget(commands, skins, bar, state, name, Some(Kind::Tab(tab)));
        low(commands, page, 66.);
        if tab == state.tab {
            commands.entity(page).try_insert(Checked);
        }
    }
    commands.spawn((
        sheet::styled(
            "task_board.gap",
            Node {
                flex_grow: 1.,
                ..default()
            },
        ),
        ChildOf(bar),
    ));
    let close = Some(Kind::Close);
    let close = widget(commands, skins, bar, state, tr!("Close"), close);
    low(commands, close, 43.);
}

/// Gives a button the 20 pixels of the original's rows and at least this width.
fn low(commands: &mut Commands, button: Entity, width: f32) {
    commands
        .entity(button)
        .entry::<Node>()
        .and_modify(move |mut node| {
            node.min_width = px(width);
            node.min_height = px(20.);
            node.padding = px(5.).horizontal();
        });
}

fn disable(commands: &mut Commands, button: Entity) {
    commands
        .entity(button)
        .try_insert(InteractionDisabled)
        .remove::<Action>();
}

/// A question over the page with its two answers.
pub fn question(
    commands: &mut Commands,
    skins: &Skins,
    (head, state): (Entity, &State),
    text: &str,
    yes: Kind,
) {
    let panel = commands
        .spawn((
            source::frame(skins.inset.clone(), [1.; 4]),
            sheet::styled(
                "task_board.question",
                Node {
                    width: percent(100.),
                    padding: px(GAP).all(),
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    row_gap: px(GAP),
                    ..default()
                },
            ),
            ChildOf(head),
        ))
        .id();
    widget(commands, skins, panel, state, text, None);
    let answers = commands
        .spawn((
            sheet::styled("task_board.question.answers", Node::default()),
            ChildOf(panel),
        ))
        .id();
    widget(commands, skins, answers, state, tr!("Confirm"), Some(yes));
    let no = Some(Kind::Cancel);
    widget(commands, skins, answers, state, tr!("Cancel"), no);
}

fn group(commands: &mut Commands, skins: &Skins, page: Entity, kind: Group) -> Entity {
    let (name, justify_content, align_items) = match kind {
        Group::Setup => (
            "task_board.setup",
            JustifyContent::DEFAULT,
            AlignItems::Center,
        ),
        Group::Offers => (
            "task_board.offers",
            JustifyContent::Center,
            AlignItems::Stretch,
        ),
        Group::Tasks => (
            "task_board.group.tasks",
            JustifyContent::DEFAULT,
            AlignItems::Stretch,
        ),
        Group::TalismanTexts => (
            "task_board.group.talisman_texts",
            JustifyContent::Center,
            AlignItems::Stretch,
        ),
        Group::TalismanPaths => (
            "task_board.group.talisman_paths",
            JustifyContent::SpaceBetween,
            AlignItems::Stretch,
        ),
        Group::Grid => (
            "task_board.group.grid",
            JustifyContent::DEFAULT,
            AlignItems::Stretch,
        ),
    };
    let entity = commands
        .spawn((
            sheet::styled(
                name,
                Node {
                    width: percent(100.),
                    flex_wrap: FlexWrap::Wrap,
                    flex_shrink: 0.,
                    justify_content,
                    align_items,
                    ..default()
                },
            ),
            ChildOf(page),
        ))
        .id();
    if matches!(kind, Group::Setup | Group::Offers) {
        commands
            .entity(entity)
            .try_insert(source::frame(skins.inset.clone(), [1.; 4]));
    }
    entity
}

/// The framed panel of the talisman below the bounties.
fn talisman_panel(commands: &mut Commands, skins: &Skins, page: Entity) -> Entity {
    commands
        .spawn((
            source::frame(skins.inset.clone(), [1.; 4]),
            sheet::styled(
                "task_board.talisman",
                Node {
                    width: percent(100.),
                    min_height: px(TALISMAN),
                    padding: UiRect::axes(px(GAP), px(4.)),
                    flex_direction: FlexDirection::Column,
                    flex_shrink: 0.,
                    ..default()
                },
            ),
            ChildOf(page),
        ))
        .id()
}

/// One path of the talisman: its picture and texts, and the button of the next level below.
fn path_card(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    state: &State,
    (card, action): (&Card, Option<Kind>),
) -> Entity {
    let entity = commands
        .spawn((
            sheet::styled(
                "task_board.path",
                Node {
                    width: px(PATH),
                    flex_direction: FlexDirection::Column,
                    flex_shrink: 0.,
                    ..default()
                },
            ),
            sheet::border_color("task_board.path"),
            ChildOf(parent),
        ))
        .id();
    let body = offer_line(commands, entity);
    picture(commands, skins, body, &card.picture, 32.);
    let texts = offer_texts(commands, body);
    commands
        .entity(texts)
        .entry::<Node>()
        .and_modify(|mut node| node.row_gap = px(1.));
    widget(commands, skins, texts, state, &card.title, None);
    for line in &card.lines {
        card_line(commands, skins, texts, state, line);
    }
    if let Some(caption) = &card.button {
        let enabled = action.is_some();
        let action = action.unwrap_or(Kind::Cancel);
        let button = widget(commands, skins, entity, state, caption, Some(action));
        low(commands, button, 108.);
        if !enabled {
            disable(commands, button);
        }
    }
    entity
}

/// The line that holds the weekly panels beside each other.
fn panel_line(commands: &mut Commands, page: Entity) -> Entity {
    commands
        .spawn((
            sheet::styled(
                "task_board.panels",
                Node {
                    width: percent(100.),
                    flex_wrap: FlexWrap::Wrap,
                    flex_shrink: 0.,
                    row_gap: px(GAP),
                    ..default()
                },
            ),
            ChildOf(page),
        ))
        .id()
}

/// A weekly panel with its caption; returns the grid of its tasks.
fn task_panel(
    commands: &mut Commands,
    skins: &Skins,
    line: Entity,
    state: &State,
    caption: &str,
) -> Entity {
    let panel = commands
        .spawn((
            source::frame(skins.inset.clone(), [1.; 4]),
            sheet::styled(
                "task_board.tasks",
                Node {
                    width: px(TASKS[0]),
                    min_height: px(TASKS[1]),
                    padding: px(GAP).all(),
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
            ChildOf(line),
        ))
        .id();
    let title = widget(commands, skins, panel, state, caption, None);
    commands
        .entity(title)
        .entry::<Node>()
        .and_modify(|mut node| node.align_self = AlignSelf::Center);
    group(commands, skins, panel, Group::Tasks)
}

pub fn rows(
    commands: &mut Commands,
    skins: &Skins,
    page: Entity,
    state: &State,
    panel: &TaskBoardPanel,
    rows: Vec<Entry>,
) {
    let ready = panel.selected && !panel.pending;
    let mut open: Option<(Group, Entity)> = None;
    let mut line: Option<Entity> = None;
    let mut talisman: Option<Entity> = None;
    for mut row in rows {
        if let Some(id) = row.delivery_market
            && let Some(name) = state.names.get(&id)
        {
            row.text = row.text.replacen(&format!("Item {id}"), name, 1);
            if let Place::Card(card) = &mut row.place {
                card.title.clone_from(name);
            }
        }
        if matches!(row.place, Place::Heading) {
            let shared = line.unwrap_or_else(|| panel_line(commands, page));
            line = Some(shared);
            let grid = task_panel(commands, skins, shared, state, &row.text);
            open = Some((Group::Tasks, grid));
            continue;
        }
        open = row.place.group(state.tab).map(|kind| match open {
            Some((shown, entity)) if shown == kind => (kind, entity),
            _ => {
                let home = if matches!(kind, Group::TalismanTexts | Group::TalismanPaths) {
                    *talisman.get_or_insert_with(|| talisman_panel(commands, skins, page))
                } else {
                    page
                };
                (kind, group(commands, skins, home, kind))
            }
        });
        let parent = open.map_or(page, |(_, entity)| entity);
        let action = row.action.filter(|_| ready);
        let enabled = action.is_some();
        let entity = match &row.place {
            Place::Card(card) => {
                let entity = if card.talisman {
                    path_card(commands, skins, parent, state, (card, action))
                } else {
                    framed_card(commands, skins, parent, state, (card, action))
                };
                commands.entity(entity).try_insert(Name::new(row.text));
                entity
            }
            _ if row.button => {
                // A button that waits keeps its place, and presses nothing.
                let action = action.unwrap_or(Kind::Cancel);
                let setup = matches!(row.place, Place::Setup);
                let entity =
                    pictures::beside(commands, skins, parent, row.mark, |commands, parent| {
                        let button =
                            widget(commands, skins, parent, state, &row.text, Some(action));
                        if setup {
                            commands
                                .entity(button)
                                .entry::<Node>()
                                .and_modify(|mut node| node.min_width = px(108.));
                        }
                        button
                    });
                if matches!(row.place, Place::Choice) {
                    commands
                        .entity(entity)
                        .entry::<Node>()
                        .and_modify(|mut node| {
                            node.width = px(CARD);
                        });
                }
                if !enabled {
                    disable(commands, entity);
                }
                entity
            }
            _ => pictures::beside(commands, skins, parent, row.mark, |commands, parent| {
                widget(commands, skins, parent, state, &row.text, None)
            }),
        };
        delivery_market::attach(commands, entity, state, row.delivery_market, panel);
    }
}

fn framed_card(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    state: &State,
    (card, action): (&Card, Option<Kind>),
) -> Entity {
    let bounty = state.tab == Tab::Bounty;
    let shop = state.tab == Tab::Shop;
    let weekly = state.tab == Tab::Weekly;
    let ([width, height], padding, edge) = match state.tab {
        Tab::Bounty => ([WIDE_CARD, BOUNTY_HEIGHT], GAP, 66.),
        Tab::Shop => ([WIDE_CARD, OFFER_HEIGHT], GAP, 64.),
        Tab::Weekly => (TASK, 5., 66.),
        _ => ([CARD, 0.], 8., 32.),
    };
    let entity = commands
        .spawn((
            source::frame(skins.inset.clone(), [1.; 4]),
            sheet::styled(
                "task_board.card",
                Node {
                    width: px(width),
                    min_height: px(height),
                    padding: UiRect {
                        top: px(if bounty { 6. } else { padding }),
                        ..px(padding).all()
                    },
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    flex_shrink: 0.,
                    ..default()
                },
            ),
            ChildOf(parent),
        ))
        .id();
    if let Some(rarity) = card.rarity {
        pictures::plate(commands, skins, entity, width, rarity);
    }
    if let Some(kind) = card.reward {
        pictures::corner(commands, skins, entity, kind);
    }
    let title = widget(commands, skins, entity, state, &card.title, None);
    if bounty {
        // The creature stands 40 pixels below the upper edge.
        commands
            .entity(title)
            .entry::<Node>()
            .and_modify(|mut node| node.min_height = px(30.));
    }
    // An offer and a weekly task have their texts beside the picture.
    let body = if shop || weekly {
        offer_line(commands, entity)
    } else {
        entity
    };
    if card.picture != Picture::None {
        let shown = (&card.picture, card.known);
        pictures::creature(commands, skins, body, shown, edge);
    }
    let column = if shop || weekly {
        offer_texts(commands, body)
    } else {
        entity
    };
    // The first line of an offer is its price, which stands beside the button.
    let (price, texts) = card.lines.split_at(usize::from(shop).min(card.lines.len()));
    for line in texts {
        card_line(commands, skins, column, state, line);
    }
    if let Some(caption) = &card.button {
        // The buttons of one row of cards stand at the same height.
        commands.spawn((
            sheet::styled(
                "task_board.card.gap",
                Node {
                    flex_grow: 1.,
                    ..default()
                },
            ),
            ChildOf(if weekly { column } else { entity }),
        ));
        let row = if shop {
            let row = offer_line(commands, entity);
            // The separator above the button and the price.
            commands
                .entity(row)
                .try_insert(BorderColor::all(Color::srgb_u8(33, 33, 33)))
                .entry::<Node>()
                .and_modify(|mut node| {
                    node.border = px(2.).top();
                    node.padding = px(6.).top();
                });
            row
        } else {
            column
        };
        let enabled = action.is_some();
        let action = action.unwrap_or(Kind::Cancel);
        let button = widget(commands, skins, row, state, caption, Some(action));
        if shop {
            low(commands, button, 64.);
        }
        if weekly {
            low(commands, button, 0.);
            commands
                .entity(button)
                .entry::<Node>()
                .and_modify(|mut node| {
                    node.width = percent(100.);
                    node.padding = UiRect::ZERO;
                });
        }
        if bounty {
            commands
                .entity(button)
                .entry::<Node>()
                .and_modify(|mut node| node.width = percent(100.));
        }
        if !enabled {
            disable(commands, button);
        }
        for line in price {
            let field = commands
                .spawn((
                    source::frame(skins.inset.clone(), [1.; 4]),
                    sheet::styled(
                        "task_board.price",
                        Node {
                            justify_content: JustifyContent::FlexEnd,
                            align_items: AlignItems::Center,
                            ..default()
                        },
                    ),
                    ChildOf(row),
                ))
                .id();
            card_line(commands, skins, field, state, line);
        }
    }
    entity
}

fn card_line(commands: &mut Commands, skins: &Skins, parent: Entity, state: &State, line: &Line) {
    pictures::beside(commands, skins, parent, line.mark, |commands, parent| {
        widget(commands, skins, parent, state, &line.text, None)
    });
}

/// A line over the whole width of a shop offer.
fn offer_line(commands: &mut Commands, card: Entity) -> Entity {
    commands
        .spawn((
            sheet::styled(
                "task_board.offer.line",
                Node {
                    width: percent(100.),
                    ..default()
                },
            ),
            ChildOf(card),
        ))
        .id()
}

/// The column of texts at the right of an offer's picture.
fn offer_texts(commands: &mut Commands, line: Entity) -> Entity {
    commands
        .spawn((
            sheet::styled(
                "task_board.offer.texts",
                Node {
                    flex_grow: 1.,
                    flex_basis: px(0.),
                    min_width: px(0.),
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::FlexStart,
                    ..default()
                },
            ),
            ChildOf(line),
        ))
        .id()
}
