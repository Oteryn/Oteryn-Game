use super::offers::PendingFilter;
use super::*;
use bevy::{
    input_focus::tab_navigation::{TabGroup, TabIndex},
    text::TextCursorStyle,
    ui_widgets::{ScrollArea, TextInput},
};
use oteryn_client_ui::market::details::DepotCount;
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
// The window projects its panel, item, offer selection and offer type together.
#[allow(clippy::too_many_arguments)]
pub(super) fn render(
    commands: &mut Commands,
    skin: &Skins,
    frame: Entity,
    key: Key,
    panel: &MarketPanel,
    selected: Option<&Ware>,
    selected_offer: Option<usize>,
    details_tab: bool,
    sell: bool,
    drafts: &mut Drafts,
) -> Entity {
    let root = commands
        .spawn(Node {
            width: percent(100.),
            flex_grow: 1.,
            min_height: px(0.),
            flex_direction: FlexDirection::Column,
            row_gap: px(8.),
            ..default()
        })
        .id();
    commands.entity(frame).add_child(root);
    let content = commands
        .spawn(Node {
            width: percent(100.),
            flex_grow: 1.,
            min_height: px(0.),
            column_gap: px(10.),
            ..default()
        })
        .id();
    commands.entity(root).add_child(content);
    let left = pane(commands, skin, content, px(160.));
    label(commands, skin, left, "Categories");
    let categories = scroll(commands, left, px(137.), 0);
    commands
        .entity(categories)
        .try_insert(Name::new("market.categories"));
    button(
        commands,
        skin,
        categories,
        key,
        Kind::Category(0),
        "All",
        140.,
    );
    for (index, category) in panel.details.categories.iter().enumerate() {
        category_button(commands, skin, categories, key, index + 1, category);
    }
    label(commands, skin, left, "Search catalogue");
    let field = drafts.field(
        commands,
        DraftRole::Search,
        &panel.details.filter.search,
        |commands| {
            let mut text = EditableText::new(&panel.details.filter.search);
            text.max_characters = Some(80);
            commands
                .spawn((
                    Search,
                    TextInput,
                    text,
                    source::font(skin.font.clone(), false),
                    TextColor(source::TEXT_COLOR),
                    TextLayout::no_wrap(),
                    TextCursorStyle::default(),
                    TabIndex(0),
                    Node {
                        width: percent(100.),
                        height: px(25.),
                        flex_shrink: 0.,
                        padding: px(4.).all(),
                        ..default()
                    },
                    source::frame(skin.inset.clone(), [1.; 4]),
                ))
                .id()
        },
    );
    commands.entity(left).add_child(field);
    button(commands, skin, left, key, Kind::Search, "Search", 140.);
    catalogue_filters(commands, skin, left, key, panel, drafts);
    let items = scroll(commands, left, Val::Auto, 1);
    for (index, ware) in panel.details.items.iter().enumerate() {
        if !panel.matches_hand_filter(ware.definition) {
            continue;
        }
        let control = button(
            commands,
            skin,
            items,
            key,
            Kind::Item(index),
            &ware.name,
            140.,
        );
        if selected.is_some_and(|item| item.definition == ware.definition) {
            commands.entity(control).try_insert(bevy::ui::Checked);
        }
        if let Some(icon) = artwork(commands, ware) {
            commands.entity(control).insert_children(0, &[icon]);
        }
    }
    if panel.hand_filter.is_some() && panel.hand_pending.is_some() {
        label(commands, skin, items, "Checking weapon positions…");
    } else if panel.hand_filter.is_some()
        && !panel
            .details
            .items
            .iter()
            .any(|w| panel.matches_hand_filter(w.definition))
    {
        label(commands, skin, items, "No matching weapons on this page");
    } else if panel.details.items.is_empty() {
        if panel.details.filter.forge_tier.is_some()
            && panel.details.pending.is_none()
            && panel.details.feedback.is_none()
        {
            label(
                commands,
                skin,
                items,
                "No items match these catalogue filters",
            );
        } else {
            label(commands, skin, items, "No catalogue items loaded");
        }
    }
    label(
        commands,
        skin,
        left,
        &format!("{} {}", term("Catalogue page"), panel.details.page + 1),
    );
    let navigation = row(commands, left);
    button(
        commands,
        skin,
        navigation,
        key,
        Kind::Catalogue(-1),
        "Previous",
        72.,
    );
    button(
        commands,
        skin,
        navigation,
        key,
        Kind::Catalogue(1),
        "Next",
        70.,
    );
    let right = pane(commands, skin, content, Val::Auto);
    let right = scroll(commands, right, Val::Auto, 2);
    let book_definition = selected
        .map(|ware| ware.definition)
        .or(shortcut_book(panel));
    let caption = match (selected, book_definition) {
        (Some(ware), _) => ware.name.clone(),
        (None, Some(definition)) => format!("Item {definition}"),
        (None, None) => "Select an item".into(),
    };
    let details_tab = details_tab && panel.view == MarketView::Browse && book_definition.is_some();
    let heading = match panel.view {
        MarketView::Own => "My Offers",
        MarketView::History => "Offer History",
        _ => &caption,
    };
    label(commands, skin, right, heading);
    if panel.view != MarketView::Browse {
        offers::list(commands, skin, right, key, panel);
    }
    if let Some(definition) = book_definition.filter(|_| panel.view == MarketView::Browse) {
        if let Some(ware) = selected {
            if let Some(icon) = artwork(commands, ware) {
                commands.entity(right).add_child(icon);
            } else {
                label(commands, skin, right, "Item artwork unavailable");
            }
            label(
                commands,
                skin,
                right,
                &format!(
                    "{}: {} · {}: {}",
                    term("Required level"),
                    ware.level
                        .map_or_else(|| term("Unknown").to_owned(), |level| level.to_string()),
                    term("Forge class"),
                    ware.forge_class
                        .map_or_else(|| term("Unknown").to_owned(), |class| class.to_string()),
                ),
            );
        }
        if panel.definition == definition {
            let depot = match panel.details.depot_count(definition) {
                DepotCount::Known(units) => units.to_string(),
                DepotCount::Unknown => term("Unknown").into(),
            };
            label(
                commands,
                skin,
                right,
                &format!("{}: {depot}", term("In depot")),
            );
            let book = section(commands, right, "market.book", !details_tab);
            for (side, title) in [(2, "Sell Offers"), (1, "Buy Offers")] {
                label(commands, skin, book, title);
                let table = pane(commands, skin, book, percent(100.));
                let headings = table_row(
                    commands,
                    skin,
                    table,
                    ["Name", "Amount", "Piece Price", "Total Price", "Ends at"]
                        .map(|v| term(v).to_owned()),
                );
                commands
                    .entity(headings)
                    .try_insert(BackgroundColor(Color::srgb_u8(35, 35, 35)));
                let offers = scroll(commands, table, px(138.), 2 + u32::from(side));
                let mut count = 0;
                for (index, offer) in panel
                    .rows
                    .iter()
                    .enumerate()
                    .filter(|(_, offer)| offer.definition == definition && offer.side == side)
                {
                    // MarketRow carries no trader name or expiry: those cells stay empty.
                    let line = table_row(
                        commands,
                        skin,
                        offers,
                        [
                            String::new(),
                            offer.amount.to_string(),
                            offer.price.to_string(),
                            (u128::from(offer.amount) * u128::from(offer.price)).to_string(),
                            String::new(),
                        ],
                    );
                    let color = if selected_offer == Some(index) {
                        Color::srgb_u8(82, 76, 55)
                    } else if count % 2 == 0 {
                        Color::srgb_u8(49, 49, 49)
                    } else {
                        Color::srgb_u8(57, 57, 57)
                    };
                    commands.entity(line).try_insert(BackgroundColor(color));
                    let actions = row(commands, offers);
                    offers::select_button(commands, skin, actions, key, index);
                    if offer.side == 2 {
                        purchase::row(commands, skin, actions, key, offer);
                    }
                    count += 1;
                }
                if count == 0 {
                    label(commands, skin, offers, "No offers");
                }
            }
            // The server pages each item's offers; the list scrolls within a page.
            let navigation = row(commands, book);
            button(
                commands,
                skin,
                navigation,
                key,
                Kind::Book(-1),
                "Previous",
                75.,
            );
            button(commands, skin, navigation, key, Kind::Book(1), "Next", 75.);
            let stats = section(commands, right, "market.details", details_tab);
            label(commands, skin, stats, "Details");
            statistics::render(commands, skin, stats, panel);
            label(
                commands,
                skin,
                stats,
                &oteryn_client_ui::market::details::statistics_text(panel),
            );
        }
    }
    let right = section(commands, right, "market.editor", !details_tab);
    if panel.view == MarketView::Browse {
        offers::anonymity(commands, skin, right, key);
    }
    if panel.view != MarketView::History {
        offers::editor(
            commands,
            skin,
            right,
            key,
            panel,
            book_definition.map(|definition| (definition, caption.as_str())),
            selected_offer,
            sell,
            drafts,
        );
    }
    if !panel.selected {
        label(
            commands,
            skin,
            root,
            "Market is unavailable in this session",
        );
    }
    if panel.details.pending.is_some() || panel.pending.is_some() {
        label(commands, skin, root, "Waiting for the server…");
    }
    if let Some(feedback) = panel.details.feedback {
        label(commands, skin, root, feedback);
    }
    if let Some(feedback) = panel.feedback
        && panel.details.feedback != Some(feedback)
    {
        label(commands, skin, root, feedback);
    }
    let services = row(commands, root);
    button(
        commands,
        skin,
        services,
        key,
        Kind::Funds,
        "Check funds",
        110.,
    );
    button(
        commands,
        skin,
        services,
        key,
        Kind::Potions,
        "Get potions",
        110.,
    );
    if let Some(feedback) = panel.funds_feedback {
        label(commands, skin, root, feedback);
    } else if let Some((carried, bank)) = panel.funds {
        label(
            commands,
            skin,
            root,
            &format!(
                "{} gold ({carried} carried, {bank} bank)",
                u128::from(carried) + u128::from(bank)
            ),
        );
    }
    // Tibia Global's bottom row: 75px buttons, Close last.
    let footer = row(commands, root);
    commands
        .entity(footer)
        .try_insert(Name::new("market.footer"));
    for (kind, title) in [
        (Kind::Browse, "Offers"),
        (Kind::Statistics, "Details"),
        (Kind::Intent(Intent::OwnOffers), "My Offers"),
        (Kind::Book(0), "Current Offers"),
        (Kind::Intent(Intent::History), "Offer History"),
        (Kind::Coins, "Coin Market"),
        (Kind::Close, "Close"),
    ] {
        let selected = match kind {
            Kind::Browse => !details_tab && panel.view == MarketView::Browse,
            Kind::Statistics => details_tab,
            Kind::Intent(Intent::OwnOffers) => panel.view == MarketView::Own,
            Kind::Intent(Intent::History) => panel.view == MarketView::History,
            _ => false,
        };
        let control = button(commands, skin, footer, key, kind, title, 75.);
        if selected {
            commands.entity(control).try_insert(bevy::ui::Checked);
        }
        if matches!(kind, Kind::Close) {
            commands
                .entity(control)
                .entry::<Node>()
                .and_modify(|mut n| n.margin.left = Val::Auto);
        }
    }
    root
}
/// Offer table widths from Tibia Global: Name 244, Amount, Piece Price, Total Price 130, Ends 150.
const OFFER_COLUMNS: [f32; 5] = [244., 130., 130., 130., 150.];
fn table_row(commands: &mut Commands, skin: &Skins, parent: Entity, cells: [String; 5]) -> Entity {
    let line = commands
        .spawn((
            Name::new("market.offer_row"),
            Node {
                width: percent(100.),
                flex_shrink: 0.,
                align_items: AlignItems::Center,
                column_gap: px(5.),
                ..default()
            },
        ))
        .id();
    commands.entity(parent).add_child(line);
    for (index, (value, width)) in cells.iter().zip(OFFER_COLUMNS).enumerate() {
        // The first column fills the width the user gives the window.
        let fill = index == 0;
        let cell = commands
            .spawn(source::text(value, source::font(skin.font.clone(), false)))
            .try_insert((
                TextLayout::justify(if index == 0 {
                    Justify::Left
                } else {
                    Justify::Right
                }),
                crate::bevy_shell::ui::window_layout::Scaled {
                    width: Some(width),
                    ..default()
                },
                Node {
                    width: px(width),
                    padding: UiRect::axes(px(3.), px(2.)),
                    flex_grow: if fill { 1. } else { 0. },
                    flex_shrink: 1.,
                    min_width: px(0.),
                    overflow: Overflow::clip(),
                    ..default()
                },
            ))
            .id();
        commands.entity(line).add_child(cell);
    }
    line
}
/// A category entry shows its Tibia Global icon; the name stays until the icon file loads.
fn category_button(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    key: Key,
    index: usize,
    category: &str,
) {
    let entity = commands
        .spawn((
            source::button(skin.buttons.clone(), 140.),
            Action {
                key,
                kind: Kind::Category(index),
            },
            Name::new("market.category"),
        ))
        .try_insert(Node {
            width: px(140.),
            min_height: px(22.),
            flex_shrink: 0.,
            padding: px(3.).all(),
            column_gap: px(4.),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            ..default()
        })
        .observe(activate)
        .id();
    let icon = commands
        .spawn((
            crate::bevy_shell::ui::ArtSlot::MarketCategory(category.to_owned()),
            crate::bevy_shell::ui::window_layout::Scaled::square(32.),
            Node {
                width: px(32.),
                height: px(32.),
                flex_shrink: 0.,
                display: Display::None,
                ..default()
            },
            bevy::picking::Pickable::IGNORE,
        ))
        .id();
    let text = commands
        .spawn((
            source::button_caption(category, skin.font.clone()),
            crate::bevy_shell::ui::ArtFallback,
        ))
        .id();
    commands.entity(entity).add_children(&[icon, text]);
    commands.entity(parent).add_child(entity);
}
fn pane(commands: &mut Commands, skin: &Skins, parent: Entity, width: Val) -> Entity {
    let entity = commands
        .spawn((
            source::frame(skin.inset.clone(), [1.; 4]),
            Node {
                width,
                flex_grow: if width == Val::Auto { 1. } else { 0. },
                min_width: px(0.),
                min_height: px(0.),
                padding: px(5.).all(),
                flex_direction: FlexDirection::Column,
                row_gap: px(5.),
                ..default()
            },
        ))
        .id();
    commands.entity(parent).add_child(entity);
    entity
}
pub(super) fn row(commands: &mut Commands, parent: Entity) -> Entity {
    let entity = commands
        .spawn(Node {
            width: percent(100.),
            column_gap: px(5.),
            row_gap: px(5.),
            flex_wrap: FlexWrap::Wrap,
            flex_shrink: 0.,
            ..default()
        })
        .id();
    commands.entity(parent).add_child(entity);
    entity
}
pub(super) fn scroll(commands: &mut Commands, parent: Entity, height: Val, role: u32) -> Entity {
    let entity = commands
        .spawn((
            ScrollArea,
            crate::bevy_shell::game_ui::install::RememberScroll("market", role),
            Node {
                width: percent(100.),
                height,
                min_height: px(0.),
                flex_grow: if height == Val::Auto { 1. } else { 0. },
                flex_shrink: 1.,
                overflow: Overflow::scroll_y(),
                flex_direction: FlexDirection::Column,
                ..default()
            },
        ))
        .id();
    commands.entity(parent).add_child(entity);
    entity
}
pub(super) fn label(commands: &mut Commands, skin: &Skins, parent: Entity, value: &str) {
    let entity = commands
        .spawn(source::text(
            term(value),
            source::font(skin.font.clone(), false),
        ))
        .try_insert((
            TextLayout::default(),
            Node {
                width: percent(100.),
                flex_shrink: 0.,
                ..default()
            },
        ))
        .id();
    commands.entity(parent).add_child(entity);
}
pub(super) fn button(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    key: Key,
    kind: Kind,
    value: &str,
    width: f32,
) -> Entity {
    let entity = commands
        .spawn((
            source::button(skin.buttons.clone(), width),
            Action { key, kind },
            Name::new(match kind {
                Kind::Hands(1) => "market.filter.one_handed",
                Kind::Hands(2) => "market.filter.two_handed",
                Kind::Funds => "market.funds",
                Kind::Potions => "market.potions",
                Kind::MyLevel => "market.filter.my_level",
                Kind::MyVocation => "market.filter.my_vocation",
                Kind::Coins => "market.operations.coins",
                Kind::Browse => "market.tab.browse",
                Kind::Intent(Intent::OwnOffers) => "market.tab.own",
                Kind::Intent(Intent::History) => "market.tab.history",
                _ => "market.action",
            }),
        ))
        .try_insert(Node {
            width: px(width),
            max_width: percent(100.),
            min_height: px(22.),
            height: Val::Auto,
            flex_shrink: 0.,
            padding: px(3.).all(),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            ..default()
        })
        .observe(activate)
        .id();
    let text = commands
        .spawn(source::button_caption(
            if matches!(kind, Kind::Item(_)) {
                value
            } else {
                term(value)
            },
            skin.font.clone(),
        ))
        .try_insert((
            TextLayout::default(),
            Node {
                width: percent(100.),
                ..default()
            },
        ))
        .id();
    commands.entity(entity).add_child(text);
    commands.entity(parent).add_child(entity);
    entity
}

// The offer editor stays mounted, preserving draft amounts across tab changes.
fn section(commands: &mut Commands, parent: Entity, name: &'static str, visible: bool) -> Entity {
    let id = commands
        .spawn((
            Name::new(name),
            Node {
                display: if visible {
                    Display::Flex
                } else {
                    Display::None
                },
                width: percent(100.),
                flex_shrink: 0.,
                flex_direction: FlexDirection::Column,
                row_gap: px(4.),
                ..default()
            },
        ))
        .id();
    commands.entity(parent).add_child(id);
    id
}

#[derive(Component, Clone, Copy, PartialEq, Eq)]
pub(super) enum FilterKind {
    Vocation,
    Minimum,
    Maximum,
    Forge,
    Tier,
}
#[derive(Component)]
pub(super) struct FilterEditor {
    pub key: Key,
    pub kind: FilterKind,
}
#[derive(Component)]
pub(super) struct FilterApply(pub Key);
#[derive(Component)]
pub(super) struct FilterDepot(pub Key);
mod filters;
use filters::catalogue_filters;

// Only use the optional appearance issued with the catalogue by the server.
// A definition or offer ID is never an atlas index.
fn artwork(commands: &mut Commands, ware: &Ware) -> Option<Entity> {
    let art = ware
        .appearance
        .as_ref()
        .filter(|a| a.catalogue_digest != [0; 32])?;
    Some(
        commands
            .spawn((
                super::super::projection::ItemArtwork {
                    key: (art.object_appearance_id.get(), 1, 0),
                    show_count: false,
                },
                ImageNode {
                    color: Color::NONE,
                    ..default()
                },
                Node {
                    width: px(32.),
                    height: px(32.),
                    flex_shrink: 0.,
                    ..default()
                },
                Pickable::IGNORE,
            ))
            .id(),
    )
}

fn term(value: &str) -> &str {
    use oteryn_client_ui::localization::{Language, current};
    if current() != Language::Pl {
        return value;
    }
    match value {
        "Required level" => "Wymagany poziom",
        "Forge class" => "Klasa przedmiotu",
        "Unknown" => "Brak danych",
        "In depot" => "W depozycie",
        "Catalogue page" => "Strona katalogu",
        "Market" => "Rynek",
        "Categories" => "Kategorie",
        "All" => "Wszystkie",
        "Search catalogue" => "Szukaj w katalogu",
        "Search" => "Szukaj",
        "My level" => "Mój poziom",
        "My vocation" => "Moja profesja",
        "One-handed" => "Jednoręczne",
        "Two-handed" => "Dwuręczne",
        "[x] One-handed" => "[x] Jednoręczne",
        "[x] Two-handed" => "[x] Dwuręczne",
        "Vocation (1–6; blank = any)" => "Profesja (1–6, puste = dowolna)",
        "Minimum level" => "Poziom od",
        "Maximum level" => "Poziom do",
        "Forge class (0–4; blank = any)" => "Klasa (0–4, puste = dowolna)",
        "Exact forge tier (0–255; blank = any)" => "Stopień (0–255, puste = dowolny)",
        "Apply filters" => "Zastosuj filtry",
        "[x] Depot only" => "[x] Tylko depozyt",
        "[ ] Depot only" => "[ ] Tylko depozyt",
        "No catalogue items loaded" => "Brak przedmiotów w katalogu",
        "No items match these catalogue filters" => "Brak pasujących przedmiotów",
        "Checking weapon positions…" => "Sprawdzanie broni…",
        "No matching weapons on this page" => "Brak pasującej broni na tej stronie",
        "Select an item" => "Wybierz przedmiot",
        "Item artwork unavailable" => "Brak grafiki przedmiotu",
        "Previous" => "Wstecz",
        "Next" => "Dalej",
        "Name" => "Nazwa",
        "Amount" => "Ilość",
        "Piece Price" => "Cena za szt.",
        "Total Price" => "Łącznie",
        "Ends at" => "Wygasa",
        "Offers" => "Oferty",
        "Details" => "Szczegóły",
        "My Offers" => "Moje oferty",
        "Current Offers" => "Bieżące oferty",
        "Offer History" => "Historia ofert",
        "Coin Market" => "Rynek monet",
        "Close" => "Zamknij",
        "Sell Offers" => "Oferty sprzedaży",
        "Buy Offers" => "Oferty kupna",
        "No offers" => "Brak ofert",
        "Check funds" => "Sprawdź saldo",
        "Get potions" => "Kup mikstury",
        "Market is unavailable in this session" => "Rynek niedostępny w tej sesji",
        "Waiting for the server…" => "Oczekiwanie na serwer…",
        "No completed prices to chart" => "Brak transakcji do wyświetlenia",
        _ => value,
    }
}
