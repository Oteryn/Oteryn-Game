mod boxes;
mod browse;
mod history;
use super::{
    super::{
        parts::{HoverText, LocalPicture, icon, scrollbar},
        shared::grouped,
    },
    *,
};
use crate::bevy_shell::ui::sheet;
use bevy::{
    input_focus::tab_navigation::{TabGroup, TabIndex},
    text::TextCursorStyle,
    ui_widgets::{ScrollArea, TextInput},
};
/// Texts of OTClient's store: a price the player cannot pay, a debit and a credit.
const RED: Color = Color::srgb_u8(211, 60, 60);
const GREEN: Color = Color::srgb_u8(60, 211, 60);
pub(super) fn build(commands: &mut Commands, skin: &Skins, parent: Entity) -> Entity {
    let root = commands
        .spawn((
            crate::bevy_shell::window_drag::DraggableDialog,
            TabGroup {
                order: 5,
                modal: true,
            },
            crate::bevy_shell::game_ui::dialog::dialog_frame(skin.frame.clone()),
            sheet::styled(
                "store.window",
                Node {
                    width: px(super::super::otui::STORE[0]),
                    height: px(super::super::otui::STORE[1]),
                    max_width: percent(96.),
                    max_height: percent(94.),
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
        ))
        .id();
    commands.entity(parent).add_child(root);
    source::dialog_caption(
        commands,
        root,
        oteryn_client_ui::tr!("Coin Store"),
        skin.font.clone(),
    );
    root
}
pub(super) fn render(
    commands: &mut Commands,
    skin: &Skins,
    frame: Entity,
    key: Key,
    state: &State,
    snapshot: &Snapshot,
) -> Entity {
    let panel = &snapshot.store;
    let root = commands
        .spawn(sheet::styled(
            "store.body",
            Node {
                flex_grow: 1.,
                min_height: px(0.),
                flex_direction: FlexDirection::Column,
                ..default()
            },
        ))
        .id();
    commands.entity(frame).add_child(root);
    let content = commands
        .spawn((
            sheet::styled(
                "store.content",
                Node {
                    flex_grow: 1.,
                    min_height: px(0.),
                    ..default()
                },
            ),
            ChildOf(root),
        ))
        .id();
    browse::categories(commands, skin, content, key, state, panel);
    let page = commands
        .spawn((
            source::frame(skin.inset.clone(), [1.; 4]),
            sheet::styled(
                "store.page",
                Node {
                    flex_grow: 1.,
                    flex_basis: px(0.),
                    min_width: px(0.),
                    min_height: px(0.),
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
            ChildOf(content),
        ))
        .id();
    match state.page {
        Page::Products if panel.browser.recent => {
            browse::home(commands, skin, page, key, panel);
        }
        Page::Products => browse::products(commands, skin, page, key, panel, &state.fields),
        Page::History | Page::Ledger => {
            history::page(commands, skin, page, key, state, snapshot);
        }
    }
    let notice = notices::current(state, panel);
    messages(commands, skin, root, key, state, panel, notice.is_some());
    commands.spawn((
        crate::bevy_shell::local_art::skin::Dress::Groove,
        sheet::styled(
            "store.separator",
            Node {
                flex_shrink: 0.,
                ..default()
            },
        ),
        sheet::border_color("store.separator"),
        sheet::background("store.separator"),
        ChildOf(root),
    ));
    footer(commands, skin, root, key, state, snapshot);
    boxes::render(commands, skin, root, key, state, panel, notice);
    root
}
/// The buttons that ask the server wait for its last answer.
pub(super) fn wait(
    mut commands: Commands,
    state: Res<State>,
    actions: Controls<Action>,
    sorters: Controls<browse::Sorter>,
) {
    let Some(seen) = &state.seen else {
        return;
    };
    let busy = !idle(&seen.store);
    let listing = busy || seen.history.pending || seen.store.coin_history.pending;
    hold(&mut commands, &sorters, |_| busy);
    hold(&mut commands, &actions, |action| match action.kind {
        Kind::Close | Kind::Cancel | Kind::Dismiss => false,
        Kind::History(true) | Kind::Ledger(true) | Kind::HistoryBack | Kind::Filter => listing,
        Kind::History(false) => busy || seen.history.pending,
        _ => busy,
    });
}
fn messages(
    commands: &mut Commands,
    skin: &Skins,
    root: Entity,
    key: Key,
    state: &State,
    panel: &StorePanel,
    boxed: bool,
) {
    if !panel.selected {
        label(
            commands,
            skin,
            root,
            oteryn_client_ui::tr!("Store unavailable in this session"),
        );
    }
    // The products that are already shown stay as tall while the server is asked.
    let shown = state.page != Page::Products
        || panel.browser.page.is_some()
        || panel.catalogue.is_some()
        || panel.home_banners.is_some();
    if (panel.pending || panel.gift.pending.is_some()) && !shown {
        label(
            commands,
            skin,
            root,
            oteryn_client_ui::tr!("Waiting for the server…"),
        );
    }
    if let Some(feedback) = &panel.feedback
        && !boxed
        && state.gifting.is_none()
        && state.read.as_ref() != Some(feedback)
    {
        let line = row(commands, root);
        label(commands, skin, line, feedback);
        if state.page == Page::Products {
            button(
                commands,
                skin,
                line,
                key,
                Kind::Products,
                oteryn_client_ui::tr!("Refresh"),
                idle(panel) && panel.confirmed_purchase.is_none(),
            );
        }
    }
}
/// The coins and what they are for on the left, the history and Close on the right.
fn footer(
    commands: &mut Commands,
    skin: &Skins,
    root: Entity,
    key: Key,
    state: &State,
    snapshot: &Snapshot,
) {
    let panel = &snapshot.store;
    let ready = idle(panel);
    let bar = row(commands, root);
    commands.entity(bar).try_insert(Name::new("store.footer"));
    // The quote of a locked purchase stays frozen, so its balance can be older than the page's.
    let balance = panel
        .browser
        .page
        .as_ref()
        .map(|page| page.total)
        .or_else(|| panel.catalogue.as_ref().map(|quote| quote.total_coins));
    let coins = balance.map_or_else(
        || oteryn_client_ui::tr!("Coin balance not received").to_owned(),
        |balance| oteryn_client_ui::lfmt!("Coin balance: {}", grouped(balance)),
    );
    // One box holds the coins and how many of them can be given away.
    let purse = commands
        .spawn((
            sheet::styled(
                "store.purse",
                Node {
                    flex_shrink: 0.,
                    justify_content: JustifyContent::End,
                    ..default()
                },
            ),
            sheet::background("store.purse"),
            ChildOf(bar),
        ))
        .id();
    wallet(commands, skin, purse, &coins, Some(COIN));
    if let Some(page) = &panel.browser.page
        && page.transferable_known
    {
        let coins = oteryn_client_ui::lfmt!("Transferable coins: {}", grouped(page.transferable));
        let picture = LocalPicture::whole("images/icon-tibiacointransferable.png", 12, 12);
        wallet(commands, skin, purse, &coins, Some(picture));
    }
    button(
        commands,
        skin,
        bar,
        key,
        Kind::CoinCheckout,
        oteryn_client_ui::tr!("Get Oteryn coins"),
        ready && snapshot.coin_checkout,
    );
    button(
        commands,
        skin,
        bar,
        key,
        Kind::Transfer,
        oteryn_client_ui::tr!("Transfer coins"),
        ready,
    );
    if let Some(tokens) = panel.cosmetic_tokens {
        let tokens =
            oteryn_client_ui::lfmt!("Cosmetic Tokens (this character): {}", grouped(tokens));
        wallet(commands, skin, bar, &tokens, None);
    }
    commands.spawn((
        sheet::styled(
            "store.gap",
            Node {
                flex_grow: 1.,
                ..default()
            },
        ),
        ChildOf(bar),
    ));
    let (kind, enabled) = if state.page == Page::Products {
        (
            Kind::History(false),
            ready && snapshot.history.selected && !snapshot.history.pending,
        )
    } else {
        // The same button leaves the history again.
        (Kind::Products, ready)
    };
    button(commands, skin, bar, key, kind, tr!("History"), enabled);
    button(
        commands,
        skin,
        bar,
        key,
        Kind::Close,
        oteryn_client_ui::tr!("Close"),
        true,
    );
}
/// A scrolled column; `role` keeps its place when the window is drawn again. A column that fits
/// has no `bar` and takes the whole width.
fn scrolled(commands: &mut Commands, parent: Entity, role: u32, bar: bool) -> Entity {
    let line = commands
        .spawn((
            sheet::styled(
                "store.scroll_line",
                Node {
                    flex_grow: 1.,
                    ..default()
                },
            ),
            ChildOf(parent),
        ))
        .id();
    let entity = commands
        .spawn((
            ScrollArea,
            crate::bevy_shell::game_ui::dialog::RememberScroll("store", role),
            sheet::styled(
                "store.scrolled",
                Node {
                    flex_grow: 1.,
                    flex_basis: px(0.),
                    min_width: px(0.),
                    min_height: px(0.),
                    flex_direction: FlexDirection::Column,
                    overflow: Overflow::scroll_y(),
                    ..default()
                },
            ),
            ChildOf(line),
        ))
        .id();
    if bar {
        scrollbar(commands, line, entity);
    }
    entity
}
fn row(commands: &mut Commands, parent: Entity) -> Entity {
    let entity = commands
        .spawn(sheet::styled(
            "store.row",
            Node {
                width: percent(100.),
                flex_wrap: FlexWrap::Wrap,
                align_items: AlignItems::Center,
                flex_shrink: 0.,
                ..default()
            },
        ))
        .id();
    commands.entity(parent).add_child(entity);
    entity
}
const COIN: LocalPicture = LocalPicture::whole("images/icon-tibiacoin.png", 12, 12);
fn wallet(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    value: &str,
    coin: Option<LocalPicture>,
) {
    let entity = commands
        .spawn((
            sheet::styled(
                "store.wallet",
                Node {
                    align_items: AlignItems::Center,
                    ..default()
                },
            ),
            sheet::background("store.wallet"),
            ChildOf(parent),
        ))
        .with_child(source::text(value, source::font(skin.font.clone(), false)))
        .id();
    if let Some(coin) = coin {
        coin_after(commands, skin, entity, coin);
    }
}
/// The coin stands behind its number.
fn coin_after(commands: &mut Commands, skin: &Skins, parent: Entity, coin: LocalPicture) {
    let entity = icon(commands, skin, parent, coin, 12.);
    commands
        .entity(entity)
        .entry::<Node>()
        .and_modify(|mut node| node.margin = UiRect::left(px(3.)));
}
fn label(commands: &mut Commands, skin: &Skins, parent: Entity, value: &str) -> Entity {
    let entity = commands
        .spawn(source::text(value, source::font(skin.font.clone(), false)))
        .try_insert((
            TextLayout::default(),
            sheet::styled(
                "store.label",
                Node {
                    max_width: percent(100.),
                    flex_shrink: 0.,
                    ..default()
                },
            ),
        ))
        .id();
    commands.entity(parent).add_child(entity);
    entity
}
fn field(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    index: usize,
    value: &str,
) -> Entity {
    let mut text = EditableText::new(value);
    text.max_characters = Some(if matches!(index, SEARCH | NEW_NAME) {
        128
    } else {
        64
    });
    commands
        .spawn((
            Field(index),
            TextInput,
            text,
            source::font(skin.font.clone(), false),
            TextColor(source::TEXT_COLOR),
            TextLayout::no_wrap(),
            TextCursorStyle::default(),
            TabIndex(0),
            source::frame(skin.inset.clone(), [1.; 4]),
            sheet::styled(
                "store.field",
                Node {
                    flex_grow: 1.,
                    min_width: px(0.),
                    flex_shrink: 0.,
                    ..default()
                },
            ),
            ChildOf(parent),
        ))
        .id()
}
fn button(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    key: Key,
    kind: Kind,
    title: &str,
    enabled: bool,
) -> Entity {
    choice(commands, skin, parent, (key, kind), title, enabled, false)
}
/// A button that stays pressed while it is the chosen one.
fn choice(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    (key, kind): (Key, Kind),
    title: &str,
    enabled: bool,
    chosen: bool,
) -> Entity {
    let mut images = skin.buttons.clone();
    if chosen {
        images.up = images.down.clone();
    }
    let entity = commands
        .spawn((source::button(images, 60.), Action { key, kind }))
        .try_insert(sheet::styled(
            "store.button",
            Node {
                max_width: percent(100.),
                flex_shrink: 0.,
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
        ))
        .observe(activate)
        .id();
    if !enabled {
        commands.entity(entity).try_insert(InteractionDisabled);
    }
    commands
        .entity(entity)
        .with_child(source::button_caption(title, skin.font.clone()));
    commands.entity(parent).add_child(entity);
    entity
}
/// A frame that is one button: a product of a list. Its content lets the pointer through.
fn card(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    action: Action,
    size: Vec2,
    chosen: bool,
    ready: bool,
) -> Entity {
    let entity = commands
        .spawn((
            bevy::ui_widgets::Button,
            bevy::picking::hover::Hovered::default(),
            TabIndex(0),
            action,
            sheet::styled(
                "store.card",
                Node {
                    width: px(size.x),
                    max_width: percent(100.),
                    min_height: px(size.y),
                    flex_shrink: 0.,
                    align_items: AlignItems::Center,
                    ..default()
                },
            ),
            source::frame(skin.inset.clone(), [1.; 4]),
            BorderColor::all(if chosen { Color::WHITE } else { Color::NONE }),
            ChildOf(parent),
        ))
        .observe(activate)
        .id();
    if !ready {
        commands.entity(entity).try_insert(InteractionDisabled);
    }
    entity
}
/// Lines beside a picture; the pointer reaches the button below them.
fn lines(commands: &mut Commands, parent: Entity) -> Entity {
    commands
        .spawn((
            sheet::styled(
                "store.card.lines",
                Node {
                    flex_grow: 1.,
                    flex_basis: px(0.),
                    min_width: px(0.),
                    align_self: AlignSelf::Stretch,
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
            Pickable::IGNORE,
            ChildOf(parent),
        ))
        .id()
}
fn line(commands: &mut Commands, skin: &Skins, parent: Entity, value: &str, color: Color) {
    let entity = label(commands, skin, parent, value);
    commands
        .entity(entity)
        .try_insert((TextColor(color), Pickable::IGNORE));
}
