//! The parts of the Task Board window after OTClient's `main_taskboard.html`: a strip of tabs,
//! one scrolled page of framed cards, and a footer.
use super::*;
use crate::bevy_shell::game_ui::parts::{HoverText, exact, progress};
use crate::bevy_shell::ui::sheet;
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
    /// What the button costs in bounty points.
    pub cost: Option<String>,
    /// A path of the talisman, which has its own panel under the bounties.
    pub talisman: bool,
}
/// A creature of the Soulpit with what its fight asks for.
pub struct FightRow {
    pub picture: Picture,
    pub difficulty: &'static str,
    pub cost: u16,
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
    /// The sign that explains the settings of the board.
    Help,
    /// The sign that explains the talisman.
    TalismanHelp,
    /// The done tasks of the week on the way to the next multiplier.
    Progress(usize),
    /// A choice with the picture of its creature.
    Creature(Picture),
    /// A fight of the Soulpit over the whole width.
    Fight(FightRow),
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
            Self::Line | Self::Heading | Self::Progress(_) | Self::Fight(_) => None,
            Self::Setup | Self::Help => Some(Group::Setup),
            Self::Talisman | Self::TalismanHelp => Some(Group::TalismanTexts),
            Self::Card(card) if card.talisman => Some(Group::TalismanPaths),
            Self::Card(_) if tab == Tab::Bounty => Some(Group::Offers),
            Self::Card(_) if tab == Tab::Weekly => Some(Group::Tasks),
            Self::Choice | Self::Creature(_) | Self::Card(_) => Some(Group::Grid),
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
/// A task in the three columns of a weekly panel.
const TASK: [f32; 2] = [144., 100.];

/// The overlay and the window with its caption, which stay while the content is drawn again.
pub(super) fn window(commands: &mut Commands, skins: &Skins) -> Entity {
    let root = commands
        .spawn((
            Root,
            GameModal,
            crate::bevy_shell::ui::window_layout::WindowLayer("task_board"),
            GlobalZIndex(159),
            sheet::named("task_board.overlay"),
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
            sheet::named("task_board.window"),
            ChildOf(root),
        ))
        .id();
    source::dialog_caption(commands, frame, tr!("Task Board"), skins.font.clone());
    frame
}

pub(super) fn panes(commands: &mut Commands, skins: &Skins, frame: Entity, tab: Tab) -> Panes {
    let tabs = commands
        .spawn((sheet::named("task_board.tabs"), ChildOf(frame)))
        .id();
    let head = commands
        .spawn((sheet::named("task_board.head"), ChildOf(frame)))
        .id();
    let page = commands
        .spawn((
            Page,
            source::frame(skins.inset.clone(), [1.; 4]),
            sheet::named("task_board.page"),
            bevy::ui_widgets::ScrollArea,
            crate::bevy_shell::game_ui::dialog::RememberScroll("task_board", tab as u32),
            ChildOf(frame),
        ))
        .id();
    let footer = commands
        .spawn((
            sheet::border_color("task_board.footer"),
            sheet::named("task_board.footer"),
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
        commands
            .entity(entity)
            .try_insert(sheet::named("task_board.tab"));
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
            sheet::named("task_board.footer.bar"),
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
                    sheet::named("task_board.points"),
                    ChildOf(bar),
                ))
                .id();
            widget(commands, skins, field, state, &grouped(amount), None);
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
    commands.spawn((sheet::named("task_board.gap"), ChildOf(bar)));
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
                    padding: px(GAP).all(),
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
            sheet::named("task_board.talisman"),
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
            sheet::named("task_board.path"),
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
        let row = offer_line(commands, entity);
        let button = widget(commands, skins, row, state, caption, Some(action));
        low(commands, button, 108.);
        if !enabled {
            disable(commands, button);
        }
        if let Some(cost) = &card.cost {
            let cost = Line::marked(cost, Mark::after(pictures::BOUNTY_POINTS));
            card_line(commands, skins, row, state, &cost);
        }
    }
    entity
}

/// The multipliers of the week and the done tasks that each of them asks for.
const STEPS: [(usize, &str); 5] = [(0, "x1"), (4, "x2"), (8, "x3"), (12, "x5"), (16, "x8")];
/// All tasks of a week with the unlocked ones.
const WEEK: usize = 18;

/// The bar of the week in hundredths of a step; the steps are equally wide.
pub fn week_share(done: usize) -> u64 {
    let ends = STEPS.iter().skip(1).map(|step| step.0).chain([WEEK]);
    let share = STEPS.iter().zip(ends).map(|((start, _), end)| {
        let reached = done.clamp(*start, end) - start;
        reached * 100 / (end - start)
    });
    u64::try_from(share.sum::<usize>()).unwrap_or_default()
}

/// The bar between the multipliers above it and the numbers of done tasks below it.
fn week_progress(
    commands: &mut Commands,
    skins: &Skins,
    page: Entity,
    state: &State,
    done: usize,
) -> Entity {
    let panel = commands
        .spawn((
            Name::new("task_board.progress"),
            sheet::named("task_board.progress"),
            ChildOf(page),
        ))
        .id();
    let line = |commands: &mut Commands, name: &'static str| {
        commands.spawn((sheet::named(name), ChildOf(panel))).id()
    };
    let above = line(commands, "task_board.progress.steps");
    for (_, multiplier) in STEPS {
        let step = commands
            .spawn((sheet::named("task_board.progress.step"), ChildOf(above)))
            .id();
        widget(commands, skins, step, state, multiplier, None);
    }
    let caption = context_caption("Completed Tasks", "Wykonane zadania");
    let all = (week_share(done), STEPS.len() as u64 * 100);
    let green = Color::srgb(0.1, 1., 0.1);
    progress(
        commands,
        skins,
        panel,
        all,
        &format!("{caption}: {done}"),
        green,
    );
    let below = line(commands, "task_board.progress.marks");
    for tasks in STEPS.iter().map(|step| step.0).chain([WEEK]) {
        widget(commands, skins, below, state, &tasks.to_string(), None);
    }
    panel
}

/// Puts the picture of a creature before the caption of its button.
fn portrait(
    commands: &mut Commands,
    skins: &Skins,
    button: Entity,
    shown: &Picture,
    rule: &'static str,
) {
    commands.entity(button).try_insert(sheet::named(rule));
    let icon = picture(commands, skins, button, shown, 32.);
    commands.entity(button).insert_children(0, &[icon]);
}

/// One fight: the creature, its difficulty and the Soulseals it costs.
fn fight_row(
    commands: &mut Commands,
    skins: &Skins,
    page: Entity,
    state: &State,
    (name, fight, action): (&str, &FightRow, Option<Kind>),
) -> Entity {
    let enabled = action.is_some();
    let action = action.unwrap_or(Kind::Cancel);
    let button = widget(commands, skins, page, state, name, Some(action));
    portrait(commands, skins, button, &fight.picture, "task_board.fight");
    commands.spawn((sheet::named("task_board.gap"), ChildOf(button)));
    for (rule, text, mark) in [
        (
            "task_board.fight.difficulty",
            tr(fight.difficulty).to_owned(),
            None,
        ),
        (
            "task_board.fight.cost",
            fight.cost.to_string(),
            Some(Mark::after(pictures::SOULSEALS)),
        ),
    ] {
        let cell = commands.spawn((sheet::named(rule), ChildOf(button))).id();
        card_line(commands, skins, cell, state, &Line { text, mark });
    }
    if !enabled {
        disable(commands, button);
    }
    button
}

/// The line that holds the weekly panels beside each other.
fn panel_line(commands: &mut Commands, page: Entity) -> Entity {
    commands
        .spawn((
            sheet::styled(
                "task_board.panels",
                Node {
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
            sheet::named("task_board.tasks"),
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
            Place::Help | Place::TalismanHelp => exact(commands, skins, parent, pictures::HELP),
            Place::Progress(done) => week_progress(commands, skins, parent, state, *done),
            Place::Fight(fight) => {
                let shown = (row.text.as_str(), fight, action);
                fight_row(commands, skins, parent, state, shown)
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
                if let Place::Creature(shown) = &row.place {
                    portrait(commands, skins, entity, shown, "task_board.creature");
                }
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
        if !row.hover.is_empty() {
            commands.entity(entity).try_insert(HoverText(row.hover));
        }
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
            sheet::named("task_board.card.gap"),
            ChildOf(if weekly { column } else { entity }),
        ));
        let row = if shop {
            let row = offer_line(commands, entity);
            // The separator above the button and the price.
            commands
                .entity(row)
                .try_insert(sheet::border_color("task_board.offer.separator"))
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
                    sheet::named("task_board.price"),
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
        .spawn((sheet::named("task_board.offer.line"), ChildOf(card)))
        .id()
}

/// The column of texts at the right of an offer's picture.
fn offer_texts(commands: &mut Commands, line: Entity) -> Entity {
    commands
        .spawn((sheet::named("task_board.offer.texts"), ChildOf(line)))
        .id()
}
