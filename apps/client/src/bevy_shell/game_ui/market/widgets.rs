//! The layout of OTClient's `game_market`: the catalogue on the left, the offers of the chosen
//! item on the right, and the pages in the bottom row.
use super::{
    super::{
        hud::grouped,
        parts::{self, Combo, HoverText, SearchSpec},
    },
    tables::Table,
    *,
};
use bevy::{
    input_focus::tab_navigation::TabGroup, ui::InteractionDisabled, ui_widgets::ValueChange,
};
use oteryn_client_ui::market::details::Filter;
use std::time::Duration;

pub(super) fn build(commands: &mut Commands, skin: &Skins, parent: Entity) -> Entity {
    let root = commands
        .spawn((
            crate::bevy_shell::window_drag::DraggableDialog,
            Name::new("market.window"),
            TabGroup {
                order: 3,
                modal: true,
            },
            crate::bevy_shell::game_ui::install::dialog_frame(skin.frame.clone()),
            // Tibia Global market: 1000 wide over a 600px content area.
            crate::bevy_shell::ui::window_layout::window(
                "market",
                Node {
                    max_width: percent(96.),
                    max_height: percent(94.),
                    padding: UiRect {
                        top: px(24.),
                        bottom: px(10.),
                        left: px(10.),
                        right: px(10.),
                    },
                    flex_direction: FlexDirection::Column,
                    row_gap: px(8.),
                    ..default()
                },
            ),
        ))
        .id();
    commands.entity(parent).add_child(root);
    source::dialog_caption(commands, root, term("Market"), skin.font.clone());
    root
}

/// Draws the window's body and returns it with the search field, if this page has one.
pub(super) fn render(
    commands: &mut Commands,
    skin: &Skins,
    frame: Entity,
    key: Key,
    panel: &MarketPanel,
    state: &State,
    drafts: &mut Drafts,
) -> (Entity, Option<Entity>) {
    let root = column(commands, frame, percent(100.));
    let mut search = None;
    if panel.view == MarketView::Browse {
        let content = commands
            .spawn((
                Node {
                    width: percent(100.),
                    flex_grow: 1.,
                    flex_basis: px(0.),
                    min_height: px(0.),
                    column_gap: px(10.),
                    ..default()
                },
                ChildOf(root),
            ))
            .id();
        let left = column(commands, content, px(170.));
        search = Some(catalogue(commands, skin, left, key, panel, state, drafts));
        let right = column(commands, content, Val::Auto);
        if state.details_tab && panel.book_definition().is_some() {
            details(commands, skin, right, panel, state);
        } else {
            offers::browse(commands, skin, right, panel, state, drafts);
        }
    } else {
        let content = column(commands, root, percent(100.));
        offers::personal(commands, skin, content, panel, state, drafts);
    }
    messages(commands, skin, root, panel);
    footer(commands, skin, root, key, panel, state, drafts);
    (root, search)
}

fn messages(commands: &mut Commands, skin: &Skins, root: Entity, panel: &MarketPanel) {
    if !panel.selected {
        label(
            commands,
            skin,
            root,
            "Market is unavailable in this session",
        );
    }
    let mut shown = Vec::new();
    for feedback in [panel.details.feedback, panel.feedback, panel.funds_feedback]
        .into_iter()
        .flatten()
    {
        if !shown.contains(&feedback) {
            label(commands, skin, root, feedback);
            shown.push(feedback);
        }
    }
    if panel.trade_pending() && shown.is_empty() {
        label(commands, skin, root, "Waiting for the server…");
    }
}

fn footer(
    commands: &mut Commands,
    skin: &Skins,
    root: Entity,
    key: Key,
    panel: &MarketPanel,
    state: &State,
    drafts: &mut Drafts,
) {
    let footer = line(commands, root);
    commands
        .entity(footer)
        .try_insert(Name::new("market.footer"));
    let sum = state::gold(panel).map_or_else(|| "?".to_owned(), grouped);
    let gold = button(
        commands,
        skin,
        footer,
        drafts,
        key,
        (Kind::Funds, "market.funds"),
        "",
        130.,
    );
    // The caption follows the sum, so it is drawn anew over the kept button.
    commands.entity(gold).despawn_children();
    let coin = parts::LocalPicture::whole("images/icon-goldcoin.png", 9, 9);
    parts::icon(commands, skin, gold, coin, 9.);
    commands.spawn((
        source::button_caption(format!("{}: {sum}", term("Gold")), skin.font.clone()),
        ChildOf(gold),
    ));
    if let Some((carried, bank)) = panel.funds {
        commands.entity(gold).try_insert(HoverText(format!(
            "{}: {}\n{}: {}",
            term("Cash"),
            grouped(carried),
            term("Bank"),
            grouped(bank)
        )));
    }
    button(
        commands,
        skin,
        footer,
        drafts,
        key,
        (Kind::Coins, "market.operations.coins"),
        "Coin Market",
        90.,
    );
    gap(commands, footer);
    let pages: &[(Kind, &'static str, &str)] = if panel.view == MarketView::Browse {
        &[
            (Kind::Browse, "market.tab.browse", "Offers"),
            (Kind::Statistics, "market.tab.details", "Details"),
            (
                Kind::Intent(Intent::OwnOffers),
                "market.tab.own",
                "My Offers",
            ),
        ]
    } else {
        &[
            (
                Kind::Intent(Intent::OwnOffers),
                "market.tab.own",
                "Current Offers",
            ),
            (
                Kind::Intent(Intent::History),
                "market.tab.history",
                "Offer History",
            ),
            (Kind::Browse, "market.tab.browse", "Market"),
        ]
    };
    for (kind, name, title) in pages {
        let checked = match kind {
            Kind::Browse => panel.view == MarketView::Browse && !state.details_tab,
            Kind::Statistics => state.details_tab,
            Kind::Intent(Intent::History) => panel.view == MarketView::History,
            _ => panel.view == MarketView::Own,
        };
        let page = button(
            commands,
            skin,
            footer,
            drafts,
            key,
            (*kind, *name),
            title,
            90.,
        );
        check(commands, page, checked);
        enable(
            commands,
            page,
            !matches!(kind, Kind::Statistics) || panel.book_definition().is_some(),
        );
    }
    button(
        commands,
        skin,
        footer,
        drafts,
        key,
        (Kind::Close, "market.close"),
        "Close",
        75.,
    );
}

fn catalogue(
    commands: &mut Commands,
    skin: &Skins,
    left: Entity,
    key: Key,
    panel: &MarketPanel,
    state: &State,
    drafts: &mut Drafts,
) -> Entity {
    let filter = state.want.as_ref().unwrap_or(&panel.details.filter);
    let categories = commands
        .spawn((
            Node {
                width: percent(100.),
                height: px(137.),
                flex_shrink: 0.,
                flex_direction: FlexDirection::Column,
                ..default()
            },
            ChildOf(left),
        ))
        .id();
    // A search covers every category, so none is marked then.
    let category = match &filter.category {
        Some(name) => state
            .categories
            .iter()
            .position(|category| category == name)
            .map(|index| index + 1),
        None => filter.search.is_empty().then_some(0),
    };
    tables::list(
        commands,
        drafts,
        categories,
        (Table::Categories, 0),
        state.categories.len() + 1,
        category,
        &state.categories,
    );
    filters(commands, skin, left, key, panel, filter, drafts);
    label(commands, skin, left, "Items:");
    let open = state
        .selected
        .as_ref()
        .map(|ware| ware.definition)
        .or(panel.book_definition());
    let selected = state.listed.iter().position(|index| {
        state
            .wares
            .get(*index)
            .is_some_and(|ware| Some(ware.definition) == open)
    });
    let listed: Vec<_> = state
        .listed
        .iter()
        .filter_map(|index| state.wares.get(*index))
        .map(|ware| (ware.definition, ware.depot_units))
        .collect();
    let items = column(commands, left, percent(100.));
    tables::list(
        commands,
        drafts,
        items,
        (Table::Items, state.items_epoch),
        listed.len(),
        selected,
        &listed,
    );
    if listed.is_empty() && panel.details.pending.is_none() && panel.hand_pending.is_none() {
        label(commands, skin, left, "No items found");
    }
    let chosen = line(commands, left);
    let ware = state.selected.as_ref();
    parts::tile(
        commands,
        skin,
        chosen,
        parts::Tile {
            picture: ware.map_or(parts::Picture::None, tables::picture),
            count: ware.map_or(0, |ware| ware.depot_units),
            ..default()
        },
    );
    let name = match open {
        Some(definition) => ware.map_or_else(|| state.name(definition), |ware| ware.name.as_str()),
        None => term("Select an item"),
    };
    let title = tables::text(commands, skin, chosen, name, None);
    commands.entity(title).try_insert((
        Name::new("market.selected"),
        TextLayout::default(),
        tables::column(100., true),
    ));
    label(commands, skin, left, "Search:");
    let row = line(commands, left);
    let search = drafts.keep(
        commands,
        row,
        DraftRole::Search(state.search_epoch),
        |commands| {
            let entity = parts::search(
                commands,
                skin,
                row,
                SearchSpec {
                    text: &filter.search,
                    width: px(148.),
                    max: 80,
                    // Each search asks the server; the typing rests a moment first.
                    rest: Duration::from_millis(350),
                },
            );
            commands
                .entity(entity)
                .try_insert((Search, Name::new("market.search")))
                .observe(typed);
            entity
        },
    );
    button(
        commands,
        skin,
        row,
        drafts,
        key,
        (Kind::ClearSearch, "market.search.clear"),
        "X",
        18.,
    );
    search
}

fn filters(
    commands: &mut Commands,
    skin: &Skins,
    left: Entity,
    key: Key,
    panel: &MarketPanel,
    filter: &Filter,
    drafts: &mut Drafts,
) {
    let toggles = line(commands, left);
    let weapons = actions::weapons(filter.category.as_deref());
    for (kind, name, title, checked, usable) in [
        (
            Kind::MyLevel,
            "market.filter.my_level",
            "Level",
            filter.maximum_level.is_some(),
            true,
        ),
        (
            Kind::MyVocation,
            "market.filter.my_vocation",
            "Voc.",
            filter.vocation.is_some(),
            true,
        ),
        (
            Kind::Hands(1),
            "market.filter.one_handed",
            "1H",
            panel.hand_filter == Some(1),
            weapons,
        ),
        (
            Kind::Hands(2),
            "market.filter.two_handed",
            "2H",
            panel.hand_filter == Some(2),
            weapons,
        ),
    ] {
        let toggle = button(
            commands,
            skin,
            toggles,
            drafts,
            key,
            (kind, name),
            title,
            38.,
        );
        check(commands, toggle, checked);
        enable(commands, toggle, usable);
    }
    let boxes = line(commands, left);
    let class = filter.forge_class.map_or(0, |class| usize::from(class) + 1);
    let classes = ["All", "None"]
        .into_iter()
        .map(|name| term(name).to_owned())
        .chain((1..=4).map(|class| format!("{} {class}", term("Class"))))
        .collect();
    let entity = drafts.keep(commands, boxes, DraftRole::Class, |commands| {
        let entity = parts::combo(commands, skin, boxes, classes, class, 82.);
        commands
            .entity(entity)
            .try_insert(Name::new("market.filter.class"))
            .observe(class_picked);
        entity
    });
    pick(commands, entity, class);
    if panel.details.presentation_selected {
        let tier = filter.forge_tier.map_or(0, |tier| usize::from(tier) + 1);
        let tiers = std::iter::once(term("All").to_owned())
            .chain((0..=10).map(|tier| format!("{} {tier}", term("Tier"))))
            .collect();
        let entity = drafts.keep(commands, boxes, DraftRole::Tier, |commands| {
            let entity = parts::combo(commands, skin, boxes, tiers, tier, 82.);
            commands
                .entity(entity)
                .try_insert(Name::new("market.filter.tier"))
                .observe(tier_picked);
            entity
        });
        pick(commands, entity, tier);
    }
    let entity = drafts.keep(commands, left, DraftRole::Depot, |commands| {
        let entity = parts::check_box(
            commands,
            skin,
            left,
            term("Show Locker only"),
            filter.depot_only,
        );
        commands
            .entity(entity)
            .try_insert(Name::new("market.filter.depot"))
            .observe(depot_changed);
        entity
    });
    check(commands, entity, filter.depot_only);
    if filter
        .category
        .as_deref()
        .is_some_and(|name| name.eq_ignore_ascii_case("potions"))
    {
        button(
            commands,
            skin,
            left,
            drafts,
            key,
            (Kind::Potions, "market.potions"),
            "Get Potions",
            108.,
        );
    }
}

fn pick(commands: &mut Commands, combo: Entity, option: usize) {
    commands
        .entity(combo)
        .entry::<Combo>()
        .and_modify(move |mut combo| combo.selected = option);
}

/// The choices of the check box and the combo boxes act at once.
fn act(owner: &HostOwner, state: &mut State, kind: Kind) {
    if let Some(key) = state.key
        && !actions::perform(owner, state, Action { key, kind }, "")
    {
        state.dirty = true;
    }
}
fn class_picked(
    event: On<ValueChange<usize>>,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
    guard: ModalGuard,
) {
    if guard.allows(event.source) {
        act(&owner, &mut state, Kind::Class(event.value));
    }
}
fn tier_picked(
    event: On<ValueChange<usize>>,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
    guard: ModalGuard,
) {
    if guard.allows(event.source) {
        act(&owner, &mut state, Kind::Tier(event.value));
    }
}
fn depot_changed(
    event: On<ValueChange<bool>>,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
    guard: ModalGuard,
) {
    if guard.allows(event.source) {
        act(&owner, &mut state, Kind::Depot(event.value));
    }
}
fn typed(
    event: On<ValueChange<String>>,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
    guard: ModalGuard,
) {
    let searched = state.want.as_ref().map_or_else(
        || {
            state
                .seen
                .as_ref()
                .is_some_and(|panel| panel.details.filter.search == event.value)
        },
        |filter| filter.search == event.value,
    );
    // Enter has already sent the same text.
    if !searched
        && guard.allows(event.source)
        && let Some(key) = state.key
    {
        let kind = Kind::Search;
        actions::typed(&owner, &mut state, Action { key, kind }, &event.value);
    }
}

/// OTClient's details page: what the item is, and the completed prices of both sides.
fn details(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    panel: &MarketPanel,
    state: &State,
) {
    let page = commands
        .spawn((
            Name::new("market.details"),
            Node {
                width: percent(100.),
                flex_grow: 1.,
                min_height: px(0.),
                flex_direction: FlexDirection::Column,
                row_gap: px(3.),
                overflow: Overflow::scroll_y(),
                ..default()
            },
            bevy::ui_widgets::ScrollArea,
            ChildOf(parent),
        ))
        .id();
    label(commands, skin, page, "Details:");
    let mut described = false;
    if let Some(item) = panel.described.get(&panel.definition) {
        for (name, value) in &item.attributes {
            described = true;
            pair(commands, skin, page, name, value);
        }
    }
    if let Some(ware) = state.selected.as_ref().filter(|_| !described) {
        if let Some(level) = ware.level {
            pair(
                commands,
                skin,
                page,
                term("Required level"),
                &level.to_string(),
            );
        }
        if let Some(class) = ware.forge_class {
            pair(
                commands,
                skin,
                page,
                term("Forge class"),
                &class.to_string(),
            );
        }
    }
    label(commands, skin, page, "Statistics:");
    let Some(stats) = panel
        .details
        .statistics
        .as_ref()
        .filter(|stats| stats.definition == panel.definition)
    else {
        return;
    };
    for (title, summary) in [("Buy Offers:", &stats.buy), ("Sell Offers:", &stats.sell)] {
        label(commands, skin, page, title);
        for (name, value) in [
            ("Number of Transactions", Some(summary.trades)),
            ("Highest Price", summary.maximum),
            ("Average Price", summary.average),
            ("Lowest Price", summary.minimum),
        ] {
            pair(
                commands,
                skin,
                page,
                term(name),
                &value.map_or_else(|| "-".to_owned(), grouped),
            );
        }
    }
}

fn pair(commands: &mut Commands, skin: &Skins, parent: Entity, name: &str, value: &str) {
    let row = line(commands, parent);
    let name = tables::text(commands, skin, row, name, None);
    commands
        .entity(name)
        .try_insert(tables::column(220., false));
    let value = tables::text(commands, skin, row, value, None);
    commands
        .entity(value)
        .try_insert((TextLayout::default(), tables::column(300., true)));
}

/// A column that shares the height its parent has left.
pub(super) fn column(commands: &mut Commands, parent: Entity, width: Val) -> Entity {
    commands
        .spawn((
            Node {
                width,
                flex_grow: if matches!(width, Val::Px(_)) { 0. } else { 1. },
                flex_basis: if matches!(width, Val::Percent(_)) {
                    px(0.)
                } else {
                    Val::Auto
                },
                min_width: px(0.),
                min_height: px(0.),
                flex_direction: FlexDirection::Column,
                row_gap: px(4.),
                ..default()
            },
            ChildOf(parent),
        ))
        .id()
}
pub(super) fn line(commands: &mut Commands, parent: Entity) -> Entity {
    commands
        .spawn((
            Node {
                width: percent(100.),
                column_gap: px(5.),
                align_items: AlignItems::Center,
                flex_shrink: 0.,
                ..default()
            },
            ChildOf(parent),
        ))
        .id()
}
/// Pushes what follows in a line to its right end.
pub(super) fn gap(commands: &mut Commands, parent: Entity) {
    commands.spawn((
        Node {
            flex_grow: 1.,
            ..default()
        },
        ChildOf(parent),
    ));
}
pub(super) fn label(commands: &mut Commands, skin: &Skins, parent: Entity, value: &str) -> Entity {
    tables::text(commands, skin, parent, term(value), None)
}

/// A button that keeps its press while the window is drawn again.
// The parent, the action, its name, the caption and the width differ for every button.
#[allow(clippy::too_many_arguments)]
pub(super) fn button(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    drafts: &mut Drafts,
    key: Key,
    (kind, name): (Kind, &'static str),
    caption: &str,
    width: f32,
) -> Entity {
    let entity = drafts.keep(commands, parent, DraftRole::Button(name), |commands| {
        commands
            .spawn((
                source::button(skin.buttons.clone(), width),
                Name::new(name),
                ChildOf(parent),
            ))
            .observe(activate)
            .id()
    });
    commands
        .entity(entity)
        .try_insert(Action { key, kind })
        .despawn_children();
    commands.spawn((
        source::button_caption(term(caption), skin.font.clone()),
        ChildOf(entity),
    ));
    entity
}
fn check(commands: &mut Commands, entity: Entity, checked: bool) {
    if checked {
        commands.entity(entity).try_insert(bevy::ui::Checked);
    } else {
        commands.entity(entity).try_remove::<bevy::ui::Checked>();
    }
}
fn enable(commands: &mut Commands, entity: Entity, enabled: bool) {
    if enabled {
        commands.entity(entity).try_remove::<InteractionDisabled>();
    } else {
        commands.entity(entity).try_insert(InteractionDisabled);
    }
}

pub(super) fn term(value: &str) -> &str {
    use oteryn_client_ui::localization::{Language, current};
    if current() != Language::Pl {
        return value;
    }
    match value {
        "Required level" => "Wymagany poziom",
        "Forge class" | "Class" => "Klasa",
        "Tier" => "Stopień",
        "Market" => "Rynek",
        "All" => "Wszystkie",
        "None" => "Brak",
        "Level" => "Poz.",
        "Voc." => "Prof.",
        "Show Locker only" => "Tylko depozyt",
        "Items:" => "Przedmioty:",
        "No items found" => "Brak przedmiotów",
        "Unknown item" => "Nieznany przedmiot",
        "Select an item" => "Wybierz przedmiot",
        "Search:" => "Szukaj:",
        "Item Name" => "Nazwa",
        "Amount" => "Ilość",
        "Amount:" => "Ilość:",
        "Piece Price" => "Cena za szt.",
        "Piece Price:" => "Cena za szt.:",
        "Total" | "Total Price" => "Łącznie",
        "Total Price:" => "Łącznie:",
        "Price:" => "Cena:",
        "Fee:" => "Opłata:",
        "Gross Profit:" => "Przychód:",
        "Total Profit:" => "Zysk:",
        "Status" => "Stan",
        "Active" => "Aktywna",
        "Accepted" => "Przyjęta",
        "Cancelled" => "Anulowana",
        "Expired" => "Wygasła",
        "Ended" => "Zakończona",
        "Accept" => "Przyjmij",
        "Create" => "Utwórz",
        "Create Offer:" => "Nowa oferta:",
        "Cancel Offer" => "Anuluj ofertę",
        "Sell" => "Sprzedaż",
        "Buy" => "Kupno",
        "Anonymous" => "Anonimowo",
        "Offers" => "Oferty",
        "Details" => "Szczegóły",
        "Details:" => "Szczegóły:",
        "Statistics:" => "Statystyki:",
        "Number of Transactions" => "Liczba transakcji",
        "Highest Price" => "Najwyższa cena",
        "Average Price" => "Średnia cena",
        "Lowest Price" => "Najniższa cena",
        "My Offers" => "Moje oferty",
        "Current Offers" => "Bieżące oferty",
        "Offer History" => "Historia ofert",
        "Coin Market" => "Rynek monet",
        "Close" => "Zamknij",
        "Sell Offers" => "Oferty sprzedaży",
        "Buy Offers" => "Oferty kupna",
        "Sell Offers:" => "Oferty sprzedaży:",
        "Buy Offers:" => "Oferty kupna:",
        "Gold" => "Złoto",
        "Cash" => "Gotówka",
        "Bank" => "Bank",
        "Get Potions" => "Kup mikstury",
        "Piece price is far from the market average." => "Cena odbiega od średniej rynkowej.",
        "Counting the items in your depot…" => "Liczenie przedmiotów w depozycie…",
        "Market is unavailable in this session" => "Rynek niedostępny w tej sesji",
        "Waiting for the server…" => "Oczekiwanie na serwer…",
        _ => value,
    }
}
