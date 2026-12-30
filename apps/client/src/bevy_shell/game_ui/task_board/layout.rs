//! The parts of the Task Board window after OTClient's `main_taskboard.html`: a strip of tabs,
//! one scrolled page of framed cards, and a footer.
use super::*;
use bevy::ui::{Checked, InteractionDisabled};

/// One framed offer, task or reward; its `Entry` keeps the action of the button.
#[derive(Default)]
pub(super) struct Card {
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
}
/// One line of a card.
pub(super) struct Line {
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
pub(super) enum Place {
    /// On a line of its own.
    #[default]
    Line,
    /// In the framed panel of the board's settings.
    Setup,
    /// One of several equal choices in columns.
    Choice,
    Card(Card),
}
#[derive(Clone, Copy, PartialEq)]
enum Group {
    Setup,
    Grid,
}
impl Place {
    fn group(&self) -> Option<Group> {
        match self {
            Self::Line => None,
            Self::Setup => Some(Group::Setup),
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
pub(super) struct Page;
#[derive(Component)]
pub(super) struct Footer;

const GAP: f32 = 8.;
/// Four cards or choices stand side by side in the 1000 pixel window, or three wide ones.
const CARD: f32 = 230.;
const WIDE_CARD: f32 = 305.;

pub(super) fn panes(commands: &mut Commands, skins: &Skins) -> Panes {
    let root = commands
        .spawn((
            Root,
            GameModal,
            crate::bevy_shell::ui::window_layout::WindowLayer("task_board"),
            GlobalZIndex(159),
            Node {
                position_type: PositionType::Absolute,
                width: percent(100.),
                height: percent(100.),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..default()
            },
        ))
        .id();
    let frame = commands
        .spawn((
            crate::bevy_shell::window_drag::DraggableDialog,
            bevy::input_focus::tab_navigation::TabGroup {
                order: 3,
                modal: true,
            },
            crate::bevy_shell::game_ui::install::dialog_frame(skins.frame.clone()),
            Node {
                width: px(1000.),
                height: px(602.),
                max_width: percent(96.),
                max_height: percent(92.),
                padding: UiRect {
                    top: px(25.),
                    ..px(10.).all()
                },
                flex_direction: FlexDirection::Column,
                row_gap: px(6.),
                ..default()
            },
            ChildOf(root),
        ))
        .id();
    source::dialog_caption(commands, frame, tr!("Task Board"), skins.font.clone());
    let tabs = commands
        .spawn((
            Node {
                width: percent(100.),
                column_gap: px(4.),
                flex_shrink: 0.,
                ..default()
            },
            ChildOf(frame),
        ))
        .id();
    let head = commands
        .spawn((
            Node {
                width: percent(100.),
                flex_direction: FlexDirection::Column,
                row_gap: px(4.),
                flex_shrink: 0.,
                ..default()
            },
            ChildOf(frame),
        ))
        .id();
    let page = commands
        .spawn((
            Page,
            source::frame(skins.inset.clone(), [1.; 4]),
            Node {
                width: percent(100.),
                flex_grow: 1.,
                flex_basis: px(0.),
                min_height: px(0.),
                padding: px(GAP).all(),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::FlexStart,
                row_gap: px(GAP),
                overflow: Overflow::scroll_y(),
                ..default()
            },
            bevy::ui_widgets::ScrollArea,
            crate::bevy_shell::game_ui::install::RememberScroll("task_board", 0),
            ChildOf(frame),
        ))
        .id();
    let footer = commands
        .spawn((
            Node {
                width: percent(100.),
                flex_direction: FlexDirection::Column,
                row_gap: px(4.),
                flex_shrink: 0.,
                ..default()
            },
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

pub(super) fn tabs(commands: &mut Commands, skins: &Skins, strip: Entity, state: &State) {
    for (name, tab, file) in [
        (
            tr!("Bounty Tasks"),
            Tab::Bounty,
            Some("images/taskboard/icon-bountytasks.png"),
        ),
        (
            tr!("Weekly"),
            Tab::Weekly,
            Some("images/taskboard/icon-weeklytasks.png"),
        ),
        (
            tr!("Shop"),
            Tab::Shop,
            Some("images/taskboard/icon-huntingtaskshop.png"),
        ),
        (tr!("Bounty Talisman"), Tab::Talisman, None),
        (tr!("Preferred / unwanted"), Tab::Preferences, None),
        (tr!("Soulseals"), Tab::Soulseals, None),
    ] {
        let entity = widget(commands, skins, strip, state, name, Some(Kind::Tab(tab)));
        commands.entity(entity).try_insert(Node {
            height: px(36.),
            flex_grow: 1.,
            flex_basis: px(0.),
            min_width: px(0.),
            border: px(1.).all(),
            column_gap: px(4.),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            overflow: Overflow::clip(),
            ..default()
        });
        if tab == state.tab {
            commands.entity(entity).try_insert(Checked);
        }
        if let Some(file) = file {
            let icon = Picture::Local(LocalPicture::whole(file, 32, 32), Box::default());
            let icon = picture(commands, skins, entity, &icon, 32.);
            commands.entity(entity).insert_children(0, &[icon]);
        }
    }
}

/// The buttons under the page: the board's own on the left and Close on the right.
pub(super) fn footer(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    state: &State,
    ready: bool,
) {
    let bar = commands
        .spawn((
            Footer,
            Node {
                width: percent(100.),
                column_gap: px(GAP),
                ..default()
            },
            ChildOf(parent),
        ))
        .id();
    let store = Some(Kind::Store);
    widget(commands, skins, bar, state, tr!("Task Store offers"), store);
    let refresh = widget(
        commands,
        skins,
        bar,
        state,
        tr!("Refresh"),
        Some(Kind::Refresh),
    );
    if !ready {
        disable(commands, refresh);
    }
    commands.spawn((
        Node {
            flex_grow: 1.,
            ..default()
        },
        ChildOf(bar),
    ));
    let close = Some(Kind::Close);
    widget(commands, skins, bar, state, tr!("Close"), close);
}

fn disable(commands: &mut Commands, button: Entity) {
    commands
        .entity(button)
        .try_insert(InteractionDisabled)
        .remove::<Action>();
}

/// A question over the page with its two answers.
pub(super) fn question(
    commands: &mut Commands,
    skins: &Skins,
    (head, state): (Entity, &State),
    text: &str,
    yes: Kind,
) {
    let panel = commands
        .spawn((
            source::frame(skins.inset.clone(), [1.; 4]),
            Node {
                width: percent(100.),
                padding: px(GAP).all(),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                row_gap: px(GAP),
                ..default()
            },
            ChildOf(head),
        ))
        .id();
    widget(commands, skins, panel, state, text, None);
    let answers = commands
        .spawn((
            Node {
                column_gap: px(GAP),
                ..default()
            },
            ChildOf(panel),
        ))
        .id();
    widget(commands, skins, answers, state, tr!("Confirm"), Some(yes));
    let no = Some(Kind::Cancel);
    widget(commands, skins, answers, state, tr!("Cancel"), no);
}

fn group(commands: &mut Commands, skins: &Skins, page: Entity, kind: Group) -> Entity {
    let framed = kind == Group::Setup;
    let node = Node {
        width: percent(100.),
        padding: px(if framed { GAP } else { 0. }).all(),
        flex_wrap: FlexWrap::Wrap,
        flex_shrink: 0.,
        align_items: if framed {
            AlignItems::Center
        } else {
            AlignItems::Stretch
        },
        column_gap: px(GAP),
        row_gap: px(GAP),
        ..default()
    };
    let entity = commands.spawn((node, ChildOf(page))).id();
    if framed {
        commands
            .entity(entity)
            .try_insert(source::frame(skins.inset.clone(), [1.; 4]));
    }
    entity
}

pub(super) fn rows(
    commands: &mut Commands,
    skins: &Skins,
    page: Entity,
    state: &State,
    panel: &TaskBoardPanel,
    rows: Vec<Entry>,
) {
    let ready = panel.selected && !panel.pending;
    let mut open: Option<(Group, Entity)> = None;
    for mut row in rows {
        if let Some(id) = row.delivery_market
            && let Some(name) = state.names.get(&id)
        {
            row.text = row.text.replacen(&format!("Item {id}"), name, 1);
            if let Place::Card(card) = &mut row.place {
                card.title.clone_from(name);
            }
        }
        open = row.place.group().map(|kind| match open {
            Some((shown, entity)) if shown == kind => (kind, entity),
            _ => (kind, group(commands, skins, page, kind)),
        });
        let parent = open.map_or(page, |(_, entity)| entity);
        let action = row.action.filter(|_| ready);
        let enabled = action.is_some();
        let entity = match &row.place {
            Place::Card(card) => {
                let entity = framed_card(commands, skins, parent, state, (card, action));
                commands.entity(entity).try_insert(Name::new(row.text));
                entity
            }
            _ if row.button => {
                // A button that waits keeps its place, and presses nothing.
                let action = action.unwrap_or(Kind::Cancel);
                let entity =
                    pictures::beside(commands, skins, parent, row.mark, |commands, parent| {
                        widget(commands, skins, parent, state, &row.text, Some(action))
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
    let wide = matches!(state.tab, Tab::Bounty | Tab::Shop);
    let width = if wide { WIDE_CARD } else { CARD };
    let entity = commands
        .spawn((
            source::frame(skins.inset.clone(), [1.; 4]),
            Node {
                width: px(width),
                padding: px(GAP).all(),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                row_gap: px(4.),
                flex_shrink: 0.,
                ..default()
            },
            ChildOf(parent),
        ))
        .id();
    if let Some(rarity) = card.rarity {
        pictures::plate(commands, skins, entity, width, rarity);
    }
    if let Some(kind) = card.reward {
        pictures::corner(commands, skins, entity, kind);
    }
    widget(commands, skins, entity, state, &card.title, None);
    if card.picture != Picture::None {
        let edge = if wide { 64. } else { 32. };
        let shown = (&card.picture, card.known);
        pictures::creature(commands, skins, entity, shown, edge);
    }
    for line in &card.lines {
        pictures::beside(commands, skins, entity, line.mark, |commands, parent| {
            widget(commands, skins, parent, state, &line.text, None)
        });
    }
    if let Some(caption) = &card.button {
        // The buttons of one row of cards stand at the same height.
        commands.spawn((
            Node {
                flex_grow: 1.,
                ..default()
            },
            ChildOf(entity),
        ));
        let enabled = action.is_some();
        let action = action.unwrap_or(Kind::Cancel);
        let button = widget(commands, skins, entity, state, caption, Some(action));
        if !enabled {
            disable(commands, button);
        }
    }
    entity
}
