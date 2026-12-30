//! The frame of the window: the tabs, the line with the server's word and the resource bar.
use super::{
    parts::{HoverText, LocalPicture, TabsSpec, Tile, mark, tabs, tile},
    wording::{CORE, DUST, GOLD, SLIVER, Slot, grouped, status},
    *,
};
use crate::bevy_shell::local_art::controls::{BuiltIn, Sign};
use bevy::{
    input_focus::tab_navigation::{TabGroup, TabIndex},
    ui::InteractionDisabled,
    ui_widgets::ValueChange,
};
use oteryn_client_ui_bevy as source;

/// The page below the tabs.
pub(super) const MAIN: Vec2 = Vec2::new(468., 313.);
const TABS: f32 = 36.;
pub(super) const SHORT: Color = Color::srgb_u8(211, 60, 60);
pub(super) const GOOD: Color = Color::srgb_u8(68, 173, 37);

const RIGHT: Sign = Sign::new("images/icon-arrow-rightlarge.png", 14, 25);
const RIGHT_FILLED: Sign = Sign::new("images/icon-arrow-rightlarge-filled.png", 14, 25);
const DOWN: Sign = Sign::new("images/icon-arrow-downlarge.png", 25, 14);
/// The three small arrows between the two items of the button.
pub(super) const THREE: Sign = Sign {
    width: Some(15.),
    ..Sign::new("images/icon_3arrows.png", 15, 7)
};
pub(super) const QUESTION: LocalPicture =
    LocalPicture::whole("images/icon-questionmark.png", 8, 21);

/// The picture of a tab, before its name.
fn tab_picture(tab: Tab) -> Picture {
    let picture = match tab {
        Tab::Fusion => LocalPicture::whole("images/icon-fusion.png", 28, 26),
        Tab::Transfer => LocalPicture::whole("images/icon-transfer.png", 27, 22),
        Tab::Conversion => LocalPicture::whole("images/icon-conversion.png", 21, 27),
        Tab::History => LocalPicture::whole("images/icon-history.png", 28, 23),
    };
    Picture::Local(picture, Box::default())
}

enum Body {
    Pair(Box<pair::View>),
    Conversion(Box<conversion::View>),
    History(history::View),
}
#[derive(PartialEq)]
struct Status {
    text: String,
    retry: bool,
    /// Above the page buttons of the history.
    raised: bool,
}
#[derive(PartialEq)]
struct Funds {
    balance: Balance,
    /// The gold, dust and cores the shown price asks for.
    price: Option<wire::Cost>,
}

/// The window of a result; its button stays while the pictures change.
struct ResultWindow {
    dialog: Entity,
    pictures: Region<result::Shown>,
    button: Region<Option<&'static str>>,
}

pub(super) struct Window {
    pub root: Entity,
    panel: Entity,
    main: Entity,
    tabs: Region<Tab>,
    body: Option<((Tab, bool), Body)>,
    status: Region<Status>,
    funds: Region<Funds>,
    result: Option<ResultWindow>,
}

pub(super) fn group(commands: &mut Commands, parent: Entity, node: Node) -> Entity {
    commands.spawn((node, ChildOf(parent))).id()
}

/// A window of the forge in the middle of the screen.
pub(super) fn dialog(
    commands: &mut Commands,
    skins: &Skins,
    root: Entity,
    title: &str,
    width: f32,
) -> Entity {
    let panel = commands
        .spawn((
            crate::bevy_shell::window_drag::DraggableDialog,
            crate::bevy_shell::game_ui::install::dialog_frame(skins.frame.clone()),
            Node {
                width: px(width),
                max_width: percent(100.),
                max_height: percent(100.),
                padding: UiRect {
                    left: px(16.),
                    right: px(16.),
                    top: px(29.),
                    bottom: px(16.),
                },
                flex_direction: FlexDirection::Column,
                row_gap: px(5.),
                ..default()
            },
            ChildOf(root),
        ))
        .id();
    source::dialog_caption(commands, panel, title, skins.font.clone());
    panel
}

pub(super) fn build(commands: &mut Commands, skins: &Skins) -> Window {
    let root = commands
        .spawn((
            GameModal,
            crate::bevy_shell::ui::window_layout::WindowLayer("forge"),
            GlobalZIndex(165),
            TabGroup {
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
    let panel = dialog(commands, skins, root, tr!("Exaltation Forge"), MAIN.x + 32.);
    commands.entity(panel).try_insert(Name::new("forge.window"));
    let row = |commands: &mut Commands, height: f32| {
        group(
            commands,
            panel,
            Node {
                width: percent(100.),
                height: px(height),
                flex_shrink: 0.,
                column_gap: px(5.),
                align_items: AlignItems::Center,
                ..default()
            },
        )
    };
    let tabs = row(commands, TABS);
    // A window made smaller by the player scrolls its main area.
    let main = commands
        .spawn((
            Name::new("forge.page"),
            bevy::ui_widgets::ScrollArea,
            Node {
                width: percent(100.),
                height: px(MAIN.y),
                min_height: px(0.),
                overflow: Overflow::scroll(),
                ..default()
            },
            ChildOf(panel),
        ))
        .id();
    commands.spawn((
        crate::bevy_shell::local_art::skin::Dress::Groove,
        Node {
            width: percent(100.),
            height: px(2.),
            flex_shrink: 0.,
            margin: UiRect::bottom(px(5.)),
            border: UiRect::bottom(px(1.)),
            ..default()
        },
        BorderColor::all(Color::srgb_u8(112, 112, 112)),
        BackgroundColor(Color::srgb_u8(31, 31, 31)),
        ChildOf(panel),
    ));
    let footer = row(commands, 20.);
    commands
        .entity(footer)
        .try_insert(Name::new("forge.footer"));
    // The server's word lies over the lower end of the page while there is one.
    let status = commands
        .spawn((
            Name::new("forge.status"),
            source::frame(skins.inset.clone(), [1.; 4]),
            Node {
                display: Display::None,
                position_type: PositionType::Absolute,
                left: px(16.),
                right: px(16.),
                min_height: px(18.),
                padding: UiRect::axes(px(7.), px(1.)),
                column_gap: px(5.),
                align_items: AlignItems::Center,
                ..default()
            },
            BackgroundColor(Color::srgb_u8(64, 64, 64)),
            ZIndex(1),
            ChildOf(panel),
        ))
        .id();
    let funds = group(
        commands,
        footer,
        Node {
            flex_grow: 1.,
            min_width: px(0.),
            height: percent(100.),
            column_gap: px(5.),
            align_items: AlignItems::Center,
            ..default()
        },
    );
    let close = button(
        commands,
        skins,
        footer,
        Kind::Close,
        tr!("Close"),
        43.,
        true,
    );
    // A longer translation makes the button wider.
    commands
        .entity(close)
        .entry::<Node>()
        .and_modify(|mut node| {
            node.width = Val::Auto;
            node.min_width = px(43.);
            node.padding = px(1.).horizontal();
        });
    Window {
        root,
        panel,
        main,
        tabs: Region::new(tabs),
        body: None,
        status: Region::new(status),
        funds: Region::new(funds),
        result: None,
    }
}

impl Window {
    /// Draws the open tab anew.
    pub fn rebuild(&mut self) {
        self.body = None;
    }
    pub fn show(
        &mut self,
        commands: &mut Commands,
        draw: &Draw,
        lists: &mut Query<(&mut List, &mut pair::Grid)>,
    ) {
        let (skins, panel, state) = (draw.skins, draw.panel, draw.state);
        self.show_result(commands, draw);
        let bar = self.tabs.entity;
        self.tabs.show(commands, state.tab, |commands, tab| {
            let entries = Tab::ALL.map(|tab| (Picture::None, tab.label()));
            let spec = TabsSpec {
                selected: Tab::ALL.iter().position(|t| t == tab).unwrap_or(0),
                width: MAIN.x / 4.,
                height: TABS,
                icon: 28.,
            };
            let row = tabs(commands, skins, bar, &entries, spec);
            commands
                .entity(row)
                .observe(opened)
                .entry::<Node>()
                .and_modify(|mut node| node.column_gap = px(0.));
            // The pictures stand at the left ends and take little room from the names.
            commands.queue(move |world: &mut World| {
                let shown: Vec<Entity> = world
                    .get::<Children>(row)
                    .map(|tabs| tabs.iter().collect())
                    .unwrap_or_default();
                for tab in shown {
                    if let Some(mut node) = world.get_mut::<Node>(tab) {
                        node.padding.left = px(15.);
                    }
                }
            });
            let mut left: f32 = 7.;
            for tab in Tab::ALL {
                let holder = group(
                    commands,
                    bar,
                    Node {
                        position_type: PositionType::Absolute,
                        left: px(left),
                        top: px(0.),
                        height: percent(100.),
                        align_items: AlignItems::Center,
                        ..default()
                    },
                );
                commands
                    .entity(holder)
                    .try_insert(bevy::picking::Pickable::IGNORE);
                parts::picture(commands, skins, holder, &tab_picture(tab), 28.);
                left += MAIN.x / 4.;
            }
        });
        // A tab whose operation is not taken over yet shows its plain form.
        let key = (
            state.tab,
            state.tab.forges(panel.operation) && convergence(panel.operation),
        );
        if self.body.as_ref().is_none_or(|(shown, _)| *shown != key) {
            commands.entity(self.main).despawn_children();
            let page = group(
                commands,
                self.main,
                Node {
                    width: px(MAIN.x),
                    height: px(MAIN.y),
                    flex_shrink: 0.,
                    flex_direction: FlexDirection::Column,
                    row_gap: px(5.),
                    ..default()
                },
            );
            let body = match state.tab {
                Tab::Fusion | Tab::Transfer => {
                    Body::Pair(Box::new(pair::build(commands, draw, page, key.1)))
                }
                Tab::Conversion => Body::Conversion(Box::new(conversion::build(commands, page))),
                Tab::History => Body::History(history::build(page)),
            };
            self.body = Some((key, body));
        }
        match &mut self.body {
            Some((_, Body::Pair(view))) => view.show(commands, draw, lists),
            Some((_, Body::Conversion(view))) => view.show(commands, draw),
            Some((_, Body::History(view))) => view.show(commands, draw),
            None => {}
        }
        self.show_status(commands, draw);
        self.show_funds(commands, draw);
    }

    /// The result stands in the place of the window, as in OTClient.
    fn show_result(&mut self, commands: &mut Commands, draw: &Draw) {
        let show = draw.state.result.as_ref();
        let shown = show.map(result::Show::shown);
        let title = shown.as_ref().map(|shown| shown.title.clone());
        let old = self
            .result
            .as_ref()
            .and_then(|window| window.pictures.shown.as_ref())
            .map(|shown| shown.title.clone());
        if let Some(window) = self.result.take_if(|_| old != title) {
            commands.entity(window.dialog).try_despawn();
        }
        let hidden = shown.is_some();
        commands
            .entity(self.panel)
            .entry::<Node>()
            .and_modify(move |mut node| {
                let display = if hidden { Display::None } else { Display::Flex };
                if node.display != display {
                    node.display = display;
                }
            });
        let (Some(show), Some(shown)) = (show, shown) else {
            return;
        };
        let (root, skins) = (self.root, draw.skins);
        let window = self.result.get_or_insert_with(|| {
            let panel = dialog(commands, skins, root, &shown.title, 416.);
            let body = group(
                commands,
                panel,
                Node {
                    width: percent(100.),
                    height: px(187.),
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    ..default()
                },
            );
            let pictures = group(
                commands,
                body,
                Node {
                    width: percent(100.),
                    flex_shrink: 0.,
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            );
            ResultWindow {
                dialog: panel,
                pictures: Region::new(pictures),
                button: Region::new(result::row(commands, body, 30.)),
            }
        });
        let body = window.pictures.entity;
        window.pictures.show(commands, shown, |commands, shown| {
            result::draw(commands, skins, body, shown);
        });
        let footer = window.button.entity;
        window
            .button
            .show(commands, show.button(), |commands, caption| {
                result::draw_button(commands, skins, footer, *caption);
            });
    }

    fn show_status(&mut self, commands: &mut Commands, draw: &Draw) {
        let line = self.status.entity;
        let next = Status {
            text: status(draw.panel),
            retry: crate::play::feature_0152_item_forge::view::forge_retry_enabled(draw.panel),
            raised: draw.state.tab == Tab::History,
        };
        self.status.show(commands, next, |commands, status| {
            let silent = status.text.is_empty() && !status.retry;
            let bottom = if status.raised { 78. } else { 53. };
            commands
                .entity(line)
                .entry::<Node>()
                .and_modify(move |mut node| {
                    node.display = if silent { Display::None } else { Display::Flex };
                    node.bottom = px(bottom);
                });
            let text = label(commands, draw.skins, line, status.text.clone(), None);
            commands
                .entity(text)
                .entry::<Node>()
                .and_modify(|mut node| {
                    node.flex_grow = 1.;
                    node.flex_basis = px(0.);
                    node.min_width = px(0.);
                });
            if status.retry {
                button(
                    commands,
                    draw.skins,
                    line,
                    Kind::Retry,
                    tr!("Retry"),
                    50.,
                    true,
                );
            }
        });
    }

    fn show_funds(&mut self, commands: &mut Commands, draw: &Draw) {
        let bar = self.funds.entity;
        let next = Funds {
            balance: draw.state.balance,
            price: draw
                .state
                .price(draw.panel)
                .filter(|_| draw.state.tab.forges(draw.panel.operation))
                .map(|quote| quote.cost),
        };
        self.funds.show(commands, next, |commands, shown| {
            let Funds { balance, price } = shown;
            let short = |owned: Option<u64>, needed: Option<u64>| {
                owned
                    .zip(needed)
                    .is_some_and(|(owned, needed)| owned < needed)
            };
            let number = |value: Option<u64>| value.map_or("-".into(), grouped);
            let dust = match (balance.dust, balance.limit) {
                (Some(dust), Some(limit)) => format!("{dust}/{limit}"),
                _ => "-".into(),
            };
            for (picture, text, width, red, hint) in [
                (
                    GOLD,
                    number(balance.gold),
                    130.,
                    short(balance.gold, price.map(|cost| cost.gold)),
                    tr!("Your gold, carried and in the bank"),
                ),
                (
                    DUST,
                    dust,
                    130.,
                    short(balance.dust, price.map(|cost| cost.dust.into())),
                    tr!("Your dust and the most you can hold"),
                ),
                (
                    SLIVER,
                    number(balance.slivers),
                    52.,
                    false,
                    tr!("Your slivers"),
                ),
                (
                    CORE,
                    number(balance.cores),
                    52.,
                    short(balance.cores, price.map(|cost| cost.cores.into())),
                    tr!("Your exalted cores"),
                ),
            ] {
                amount(
                    commands,
                    draw.skins,
                    bar,
                    Some(picture),
                    text,
                    width,
                    red,
                    Some(hint),
                );
            }
        });
    }
}

fn opened(
    event: On<ValueChange<usize>>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
) {
    if guard.allows(event.source)
        && let Some(tab) = Tab::ALL.get(event.value)
    {
        open_tab(&owner, &mut state, *tab);
    }
}

/// A sunken box with an amount and its small resource picture, red when it is too little. What
/// the player owns has a `hover` and stands at the right end, a price in the middle.
#[allow(clippy::too_many_arguments)]
pub(super) fn amount(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    picture: Option<u16>,
    text: String,
    width: f32,
    short: bool,
    hover: Option<&str>,
) {
    let field = commands
        .spawn((
            source::frame(skins.inset.clone(), [1.; 4]),
            Node {
                min_width: px(width),
                height: px(20.),
                flex_shrink: 0.,
                padding: px(2.).horizontal(),
                column_gap: px(2.),
                justify_content: if hover.is_some() {
                    JustifyContent::End
                } else {
                    JustifyContent::Center
                },
                align_items: AlignItems::Center,
                ..default()
            },
            ChildOf(parent),
        ))
        .id();
    if let Some(hover) = hover {
        commands
            .entity(field)
            .try_insert(HoverText(hover.to_owned()));
    }
    label(commands, skins, field, text, short.then_some(SHORT));
    if let Some(picture) = picture {
        let picture = Slot::resource(picture).picture;
        parts::picture(commands, skins, field, &picture, 12.);
    }
}

/// A wrapped text; `color` replaces the usual grey.
pub(super) fn label(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    value: impl Into<String>,
    color: Option<Color>,
) -> Entity {
    let entity = commands
        .spawn((
            source::text(value, source::font(skins.font.clone(), false)),
            ChildOf(parent),
        ))
        .try_insert(TextLayout::default())
        .id();
    if let Some(color) = color {
        commands.entity(entity).try_insert(TextColor(color));
    }
    entity
}

/// A button without a caption, for pictures or a text of its own.
pub(super) fn plate(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    kind: Kind,
    size: Vec2,
    enabled: bool,
) -> Entity {
    let entity = commands
        .spawn((
            source::button(skins.buttons.clone(), size.x),
            Control(kind),
            ChildOf(parent),
        ))
        .observe(activate)
        .id();
    // Enter pays nothing in this window, so a button of it never takes the focus.
    commands.entity(entity).try_remove::<TabIndex>();
    commands
        .entity(entity)
        .entry::<Node>()
        .and_modify(move |mut node| {
            node.height = px(size.y);
            node.flex_shrink = 0.;
        });
    if !enabled {
        commands.entity(entity).try_insert(InteractionDisabled);
    }
    entity
}
pub(super) fn button(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    kind: Kind,
    caption: &str,
    width: f32,
    enabled: bool,
) -> Entity {
    let entity = plate(
        commands,
        skins,
        parent,
        kind,
        Vec2::new(width, 20.),
        enabled,
    );
    commands.spawn((
        source::button_caption(caption, skins.font.clone()),
        ChildOf(entity),
    ));
    entity
}

/// A framed box with its title on top. Returns the inner row.
pub(super) fn boxed(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    title: &str,
    size: Vec2,
) -> Entity {
    let frame = commands
        .spawn((
            source::frame(skins.inset.clone(), [1.; 4]),
            Node {
                width: px(size.x),
                height: px(size.y),
                flex_shrink: 0.,
                flex_direction: FlexDirection::Column,
                padding: px(2.).all(),
                ..default()
            },
            ChildOf(parent),
        ))
        .id();
    let head = commands
        .spawn((
            Node {
                width: percent(100.),
                height: px(17.),
                flex_shrink: 0.,
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
            BackgroundColor(Color::srgb_u8(54, 54, 54)),
            ChildOf(frame),
        ))
        .id();
    label(commands, skins, head, title, None);
    group(
        commands,
        frame,
        Node {
            width: percent(100.),
            flex_grow: 1.,
            min_height: px(0.),
            padding: UiRect::new(px(5.), px(5.), px(3.), px(5.)),
            justify_content: JustifyContent::SpaceBetween,
            align_items: AlignItems::Center,
            ..default()
        },
    )
}

/// The box at the bottom that explains what the pointer is over.
pub(super) fn description(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    height: f32,
) -> Entity {
    let frame = commands
        .spawn((
            Name::new("forge.description"),
            source::frame(skins.inset.clone(), [1.; 4]),
            Node {
                width: percent(100.),
                height: px(height),
                flex_shrink: 0.,
                padding: px(7.).all(),
                ..default()
            },
            ChildOf(parent),
        ))
        .id();
    let area = commands
        .spawn((
            bevy::ui_widgets::ScrollArea,
            Node {
                flex_grow: 1.,
                flex_basis: px(0.),
                min_width: px(0.),
                height: percent(100.),
                overflow: Overflow::scroll_y(),
                ..default()
            },
            ChildOf(frame),
        ))
        .id();
    parts::scrollbar(commands, frame, area);
    area
}
/// What the description box says: the tiers the player asked for, or what the pointer is over.
pub(super) fn described(draw: &Draw) -> String {
    match &draw.panel.resource_dialog.content {
        Some(Content::Effects(effects)) => wording::effects(effects),
        _ if draw.state.hint.is_empty() => pair::purpose(draw).into(),
        _ => draw.state.hint.clone(),
    }
}
/// Explains `text` in the description box while the pointer is over `entity`.
pub(super) fn hint(commands: &mut Commands, entity: Entity, text: impl Into<String>) {
    commands
        .entity(entity)
        .try_insert(Hint(text.into()))
        .observe(describe);
}

/// The picture of an item with its tier, or a question mark for an empty place.
pub(super) fn place(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    slot: Option<&Slot>,
    size: f32,
    kind: Option<Kind>,
) -> Entity {
    let hover = slot.map(hover).unwrap_or_default();
    let entity = tile(
        commands,
        skins,
        parent,
        Tile {
            picture: slot.map_or_else(
                || Picture::Local(QUESTION, Box::new(Picture::Unknown)),
                |slot| slot.picture.clone(),
            ),
            size,
            hover,
            button: kind.is_some(),
            ..default()
        },
    );
    if let Some(kind) = kind {
        commands
            .entity(entity)
            .try_insert(Control(kind))
            .try_remove::<TabIndex>()
            .observe(activate);
    }
    if let Some(slot) = slot {
        tier(commands, skins, entity, slot.tier);
    }
    entity
}
pub(super) fn hover(slot: &Slot) -> String {
    if slot.tier > 0 {
        lfmt!("{}\nTier {}", slot.name, slot.tier)
    } else {
        slot.name.clone()
    }
}
/// The tier at the top right of an item's picture.
pub(super) fn tier(commands: &mut Commands, skins: &Skins, parent: Entity, tier: u8) {
    if tier > 0 {
        let mut label = commands.spawn((
            source::text(format!("T{tier}"), source::font(skins.font.clone(), false)),
            Node {
                position_type: PositionType::Absolute,
                right: px(2.),
                top: px(0.),
                ..default()
            },
            ZIndex(3),
            ChildOf(parent),
        ));
        label.try_insert(TextColor(Color::srgb_u8(255, 215, 120)));
    }
}

/// A large arrow to the right; the client's font has none.
#[derive(Clone, Component, Copy, Debug, PartialEq)]
pub(super) struct Arrow(pub bool);
/// An arrow of a running attempt, filled when the attempt has come to it.
pub(super) fn arrow(commands: &mut Commands, parent: Entity, filled: bool) {
    let sign = if filled { RIGHT_FILLED } else { RIGHT };
    draw_arrow(commands, parent, filled, sign);
}
/// An arrow that only points the way.
pub(super) fn pointer(commands: &mut Commands, parent: Entity) {
    draw_arrow(commands, parent, true, RIGHT);
}
pub(super) fn draw_arrow(commands: &mut Commands, parent: Entity, filled: bool, sign: Sign) {
    let holder = commands
        .spawn((
            Arrow(filled),
            sign,
            Node {
                width: px(14.),
                height: px(25.),
                flex_shrink: 0.,
                ..default()
            },
            ChildOf(parent),
        ))
        .id();
    let shape = shape(commands, holder);
    let color = if filled {
        Color::srgb_u8(210, 205, 193)
    } else {
        Color::srgb_u8(74, 74, 74)
    };
    for column in 0_u8..13 {
        let column = f32::from(column);
        mark(
            commands,
            shape,
            Node {
                position_type: PositionType::Absolute,
                left: px(column),
                top: px(column),
                width: px(1.),
                height: px(25. - 2. * column),
                ..default()
            },
            color,
        );
    }
}
/// The built-in drawing of an arrow, which the player's own picture replaces.
fn shape(commands: &mut Commands, holder: Entity) -> Entity {
    let shape = group(
        commands,
        holder,
        Node {
            width: percent(100.),
            height: percent(100.),
            ..default()
        },
    );
    commands.entity(shape).try_insert(BuiltIn);
    shape
}
/// The arrow from what a conversion costs to what it gives.
pub(super) fn down(commands: &mut Commands, parent: Entity) {
    let holder = group(
        commands,
        parent,
        Node {
            width: px(25.),
            height: px(14.),
            flex_shrink: 0.,
            ..default()
        },
    );
    commands.entity(holder).try_insert(DOWN);
    let shape = shape(commands, holder);
    for row in 0_u8..13 {
        let row = f32::from(row);
        mark(
            commands,
            shape,
            Node {
                position_type: PositionType::Absolute,
                left: px(row),
                top: px(row),
                width: px(25. - 2. * row),
                height: px(1.),
                ..default()
            },
            Color::srgb_u8(210, 205, 193),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bevy_shell::local_art::tests::{TestResult, cells, window_app, write};

    #[test]
    fn arrows_and_empty_places_take_the_players_pictures_only_when_present() -> TestResult {
        for present in [true, false] {
            let folder = tempfile::tempdir()?;
            if present {
                for art in [
                    RIGHT.picture,
                    RIGHT_FILLED.picture,
                    THREE.picture,
                    DOWN.picture,
                    QUESTION.art,
                ] {
                    write(folder.path(), art)?;
                }
            }
            let (mut app, skins) = window_app(folder.path());
            parts::draw_pictures(&mut app);
            let mut spawn = || app.world_mut().spawn(Node::default()).id();
            let [still, running, button, below, empty] = std::array::from_fn(|_| spawn());
            let mut commands = app.world_mut().commands();
            pointer(&mut commands, still);
            arrow(&mut commands, running, true);
            arrow(&mut commands, running, false);
            draw_arrow(&mut commands, button, true, THREE);
            down(&mut commands, below);
            place(&mut commands, &skins, empty, None, 34., None);
            app.world_mut().flush();
            app.update();
            let count = |root, art| cells(&app, root, art).len();
            let one = usize::from(present);
            assert_eq!(count(still, RIGHT.picture), one);
            assert_eq!(count(still, RIGHT_FILLED.picture), 0);
            assert_eq!(count(running, RIGHT.picture), one);
            assert_eq!(count(running, RIGHT_FILLED.picture), one);
            assert_eq!(count(button, THREE.picture), one);
            assert_eq!(count(below, DOWN.picture), one);
            assert_eq!(count(empty, QUESTION.art), one);
            let mut shapes = app.world_mut().query_filtered::<&Node, With<BuiltIn>>();
            assert!(
                shapes
                    .iter(app.world())
                    .all(|node| (node.display == Display::None) == present)
            );
        }
        Ok(())
    }
}
