//! Categories and search on the left; the home, or the products with their details, on the right.
use super::super::{
    super::parts::{HoverText, Picture, Tile, arrow, combo, local_over, picture, tile},
    extensions::{Banner, BannerStep, step_banner},
    offers,
};
use super::*;
use bevy::ui_widgets::ValueChange;
use oteryn_client_runtime::cui3::store::{
    StoreOffer,
    browse::{Artwork, Banners, Product},
};

/// The server's five orders by their numbers.
const SORTS: [&str; 5] = [
    "Most Popular First",
    "Alphabetically",
    "Alphabetically, Z–A",
    "Lowest Price First",
    "Highest Price First",
];

fn free(panel: &StorePanel) -> bool {
    idle(panel) && panel.confirmed_purchase.is_none()
}
/// The chosen category and its parents, whose children are unfolded.
fn unfolded<'a>(categories: &'a [Category], chosen: &'a str) -> Vec<&'a str> {
    let mut chain = vec![chosen];
    while let Some(parent) = chain
        .last()
        .and_then(|key| categories.iter().find(|category| category.key == *key))
        .map(|category| category.parent.as_str())
        .filter(|parent| !parent.is_empty() && !chain.contains(parent))
    {
        chain.push(parent);
    }
    chain
}
pub(super) fn categories(
    commands: &mut Commands,
    skin: &Skins,
    root: Entity,
    key: Key,
    state: &State,
    panel: &StorePanel,
) {
    let ready = free(panel);
    let left = commands
        .spawn((
            Node {
                width: px(190.),
                flex_shrink: 0.,
                min_height: px(0.),
                row_gap: px(5.),
                flex_direction: FlexDirection::Column,
                ..default()
            },
            ChildOf(root),
        ))
        .id();
    let list = scrolled(commands, left, 2);
    let chosen = panel.browser.category.as_str();
    let open = unfolded(&state.categories, chosen);
    for (index, category) in state.categories.iter().enumerate() {
        let child = state
            .categories
            .iter()
            .any(|parent| parent.key == category.parent);
        let selected = category.key == chosen && state.page == Page::Products;
        let entity = choice(
            commands,
            skin,
            list,
            (key, Kind::Category(index)),
            &category.title,
            ready,
            selected,
        );
        commands.entity(entity).try_insert(Node {
            display: if !child || open.contains(&category.parent.as_str()) {
                Display::Flex
            } else {
                Display::None
            },
            width: px(if child { 163. } else { 166. }),
            height: px(if child { 20. } else { 22. }),
            margin: UiRect::left(px(if child { 11. } else { 0. })),
            flex_shrink: 0.,
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            ..default()
        });
        let folded = !open.contains(&category.key.as_str())
            && state
                .categories
                .iter()
                .any(|child| child.parent == category.key);
        if let Some(symbol) = super::super::art::category(&category.key) {
            let symbol = icon(commands, skin, entity, symbol, 13.);
            let down = if selected { 1. } else { 0. };
            commands
                .entity(symbol)
                .entry::<Node>()
                .and_modify(move |mut node| {
                    node.position_type = PositionType::Absolute;
                    node.left = px(6. + down);
                });
        }
        if selected || folded {
            let holder = commands
                .spawn((
                    Node {
                        position_type: PositionType::Absolute,
                        left: px(0.),
                        top: px(0.),
                        width: percent(100.),
                        height: percent(100.),
                        ..default()
                    },
                    Pickable::IGNORE,
                    ChildOf(entity),
                ))
                .id();
            arrow(commands, holder, selected);
            let picture = if selected {
                super::super::art::CHOSEN
            } else {
                super::super::art::FOLDED
            };
            let drawn = local_over(commands, entity, holder, picture, 7., Color::WHITE);
            commands
                .entity(drawn)
                .entry::<Node>()
                .and_modify(|mut node| {
                    node.position_type = PositionType::Absolute;
                    node.right = px(6.);
                });
        }
    }
    let search = row(commands, left);
    field(commands, skin, search, SEARCH, &state.fields[SEARCH]);
    let clear = button(commands, skin, search, key, Kind::ClearSearch, "X", ready);
    commands
        .entity(clear)
        .try_insert(HoverText(tr!("Clear the search").into()));
    let go = button(
        commands,
        skin,
        left,
        key,
        Kind::Search,
        tr!("Search"),
        ready,
    );
    commands
        .entity(go)
        .entry::<Node>()
        .and_modify(|mut node| node.align_self = AlignSelf::End);
}
fn art(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    offer: &StoreOffer,
    artwork: &Artwork,
    size: f32,
) {
    let count = offers::stack(&offer.title).0;
    tile(
        commands,
        skin,
        parent,
        Tile {
            picture: offers::picture(offer, artwork, count),
            size,
            ..default()
        },
    );
}
fn price(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    panel: &StorePanel,
    offer: &StoreOffer,
    before: &str,
) {
    let color = if offers::affordable(panel, offer) {
        Color::WHITE
    } else {
        RED
    };
    let text = format!("{before}{}", offers::price(offer));
    let place = commands
        .spawn((
            Node {
                align_items: AlignItems::Center,
                ..default()
            },
            Pickable::IGNORE,
            ChildOf(parent),
        ))
        .id();
    if offer.currency == "TIBIA_COIN" {
        icon(commands, skin, place, COIN, 12.);
    }
    line(commands, skin, place, &text, color);
}
pub(super) fn home(
    commands: &mut Commands,
    skin: &Skins,
    root: Entity,
    key: Key,
    panel: &StorePanel,
) {
    if let Some(banners) = &panel.home_banners {
        banner(commands, skin, root, banners);
    }
    label(commands, skin, root, tr!("Recently Added"));
    let list = scrolled(commands, root, 3);
    let grid = row(commands, list);
    let products = panel
        .browser
        .page
        .as_ref()
        .map_or(&[][..], |page| page.products.as_slice());
    for (index, product) in products.iter().enumerate() {
        let kind = Kind::Open(index);
        let entity = card(
            commands,
            skin,
            grid,
            Action { key, kind },
            Vec2::new(254., 94.),
            false,
            free(panel),
        );
        let title = &product.offer.title;
        art(
            commands,
            skin,
            entity,
            &product.offer,
            &product.artwork,
            64.,
        );
        let text = lines(commands, entity);
        line(commands, skin, text, title, source::TEXT_COLOR);
        price(commands, skin, text, panel, &product.offer, "");
    }
    if products.is_empty() && panel.browser.page.is_some() {
        label(commands, skin, list, tr!("No recent offers on this page"));
    }
    pages(commands, skin, root, key, panel);
}
fn banner(commands: &mut Commands, skin: &Skins, parent: Entity, banners: &Banners) {
    let area = commands
        .spawn((
            Node {
                width: percent(100.),
                min_height: px(40.),
                flex_shrink: 0.,
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
            ChildOf(parent),
        ))
        .id();
    let image = commands
        .spawn((
            ImageNode::default(),
            Node {
                display: Display::None,
                width: px(500.),
                aspect_ratio: Some(3.),
                max_width: percent(100.),
                flex_shrink: 0.,
                ..default()
            },
            ChildOf(area),
        ))
        .id();
    let caption = label(commands, skin, parent, "");
    commands
        .entity(caption)
        .try_insert(Banner::new(banners.clone(), image));
    for forward in [false, true] {
        let entity = commands
            .spawn((
                source::button(skin.buttons.clone(), 16.),
                BannerStep {
                    banner: caption,
                    forward,
                },
                ZIndex(1),
                ChildOf(area),
            ))
            .try_insert(Node {
                position_type: PositionType::Absolute,
                left: if forward { Val::Auto } else { px(0.) },
                right: if forward { px(0.) } else { Val::Auto },
                top: percent(50.),
                margin: UiRect::top(px(-14.5)),
                width: px(16.),
                height: px(29.),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            })
            .observe(step_banner)
            .id();
        let (sign, file) = if forward {
            (">", "images/button-featured-offers-right.png")
        } else {
            ("<", "images/button-featured-offers-left.png")
        };
        let arrow = Picture::Local(
            LocalPicture::whole(file, 16, 29),
            Box::new(Picture::Letters(sign.into(), source::TEXT_COLOR)),
        );
        picture(commands, skin, entity, &arrow, 29.);
    }
}
/// The combo box of the order, with the key of the shown page.
#[derive(Component)]
struct Sorter(Key);
fn sort(
    event: On<ValueChange<usize>>,
    sorters: Query<(&Sorter, Has<InteractionDisabled>)>,
    typed: actions::Typed,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
    guard: ModalGuard,
) {
    if guard.allows(event.source)
        && let Ok((sorter, false)) = sorters.get(event.source)
        && let Ok(order) = u8::try_from(event.value)
    {
        let action = Action {
            key: sorter.0,
            kind: Kind::Sort(order),
        };
        actions::submit(&owner, &mut state, action, event.source, &typed);
    }
}
pub(super) fn products(
    commands: &mut Commands,
    skin: &Skins,
    root: Entity,
    key: Key,
    panel: &StorePanel,
    fields: &[String; 5],
) {
    let ready = free(panel);
    let order = usize::from(panel.browser.sort).min(SORTS.len() - 1);
    let options = SORTS
        .map(|caption| oteryn_client_ui::localization::tr(caption).to_owned())
        .to_vec();
    let sorter = combo(commands, skin, root, options, order, 260.);
    commands
        .entity(sorter)
        .try_insert(Sorter(key))
        .observe(sort);
    if !ready {
        commands.entity(sorter).try_insert(InteractionDisabled);
    }
    let content = commands
        .spawn((
            Node {
                flex_grow: 1.,
                min_height: px(0.),
                column_gap: px(6.),
                ..default()
            },
            ChildOf(root),
        ))
        .id();
    let left = commands
        .spawn((
            Node {
                width: px(260.),
                flex_shrink: 0.,
                min_height: px(0.),
                row_gap: px(4.),
                flex_direction: FlexDirection::Column,
                ..default()
            },
            ChildOf(content),
        ))
        .id();
    let list = scrolled(commands, left, 3);
    let products = panel
        .browser
        .page
        .as_ref()
        .map_or(&[][..], |page| page.products.as_slice());
    let groups = offers::groups(products);
    for group in &groups {
        product(commands, skin, list, key, panel, products, group);
    }
    if panel.browser.page.is_some() && products.is_empty() {
        label(commands, skin, list, tr!("No products on this page"));
    }
    pages(commands, skin, left, key, panel);
    let right = scrolled(commands, content, 4);
    details(commands, skin, right, key, panel, fields, &groups);
}
/// The way through a list the server cuts into pages.
fn pages(commands: &mut Commands, skin: &Skins, parent: Entity, key: Key, panel: &StorePanel) {
    let Some(page) = &panel.browser.page else {
        return;
    };
    let (back, on) = (panel.browser.cursors.len() > 1, !page.next.is_empty());
    if !back && !on {
        return;
    }
    let ready = free(panel);
    let line = row(commands, parent);
    for (step, title, there) in [(-1, tr!("Previous page"), back), (1, tr!("Next page"), on)] {
        let kind = Kind::Page(step);
        button(commands, skin, line, key, kind, title, ready && there);
    }
}
fn product(
    commands: &mut Commands,
    skin: &Skins,
    list: Entity,
    key: Key,
    panel: &StorePanel,
    products: &[Product],
    group: &offers::Group,
) {
    let selected = panel.browser.selected;
    let chosen = group.members.contains(&selected);
    let Some(first) = group.members.first().copied() else {
        return;
    };
    let Some(shown) = products.get(first) else {
        return;
    };
    let action = Action {
        key,
        kind: Kind::Product(if chosen { selected } else { first }),
    };
    let size = Vec2::new(246., 78.);
    let entity = card(commands, skin, list, action, size, chosen, free(panel));
    art(commands, skin, entity, &shown.offer, &shown.artwork, 64.);
    let text = lines(commands, entity);
    line(commands, skin, text, &group.title, source::TEXT_COLOR);
    for member in &group.members {
        if let Some(product) = products.get(*member) {
            let count = offers::stack(&product.offer.title).0;
            let before = if count > 1 {
                format!("{count}x  ")
            } else {
                String::new()
            };
            price(commands, skin, text, panel, &product.offer, &before);
        }
    }
}
fn details(
    commands: &mut Commands,
    skin: &Skins,
    root: Entity,
    key: Key,
    panel: &StorePanel,
    fields: &[String; 5],
    groups: &[offers::Group],
) {
    let Some(offer) = panel
        .catalogue
        .as_ref()
        .and_then(|quote| quote.offers.first())
    else {
        return;
    };
    let products = panel
        .browser
        .page
        .as_ref()
        .map_or(&[][..], |page| page.products.as_slice());
    let selected = panel.browser.selected;
    let product = products
        .get(selected)
        .filter(|product| product.offer.offer_key == offer.offer_key);
    let (_, name) = offers::stack(&offer.title);
    line(commands, skin, root, name, Color::WHITE);
    let artwork = product.map(|product| product.artwork).unwrap_or_default();
    art(commands, skin, root, offer, &artwork, 96.);
    let grid = row(commands, root);
    let group = groups
        .iter()
        .find(|group| product.is_some() && group.members.contains(&selected));
    let several = group.is_some_and(|group| group.members.len() > 1);
    let members = group.map_or(&[][..], |group| group.members.as_slice());
    if members.is_empty() {
        amount(
            commands,
            skin,
            grid,
            (key, Kind::Buy),
            panel,
            fields,
            offer,
            several,
        );
    }
    for member in members {
        let (kind, offer) = if *member == selected {
            (Kind::Buy, offer)
        } else if let Some(other) = products.get(*member) {
            (Kind::BuyOther(*member), &other.offer)
        } else {
            continue;
        };
        amount(
            commands,
            skin,
            grid,
            (key, kind),
            panel,
            fields,
            offer,
            several,
        );
    }
    extras(commands, skin, root, key, panel, fields, offer);
}
/// One amount of a product: its Buy button over its price.
// The button, its offer and the typed details belong together.
#[allow(clippy::too_many_arguments)]
fn amount(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    (key, kind): (Key, Kind),
    panel: &StorePanel,
    fields: &[String; 5],
    offer: &StoreOffer,
    several: bool,
) {
    let refusal = offers::refusal(panel, offer, fields);
    let ready = if kind == Kind::Buy {
        offers::buy_enabled(panel, fields)
    } else {
        free(panel) && refusal.is_none()
    };
    let cell = commands
        .spawn((
            Node {
                width: px(120.),
                min_height: px(50.),
                flex_shrink: 0.,
                row_gap: px(3.),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Stretch,
                ..default()
            },
            ChildOf(parent),
        ))
        .id();
    let count = offers::stack(&offer.title).0;
    let caption = if several || count > 1 {
        lfmt!("Buy {count}x", count = count)
    } else {
        tr!("Buy").to_owned()
    };
    let buy = button(commands, skin, cell, key, kind, &caption, ready);
    if let Some(reason) = refusal {
        commands.entity(buy).try_insert(HoverText(reason.into()));
    }
    let cost = commands
        .spawn((
            source::frame(skin.inset.clone(), [1.; 4]),
            Node {
                padding: px(4.).all(),
                justify_content: JustifyContent::Center,
                ..default()
            },
            ChildOf(cell),
        ))
        .id();
    price(commands, skin, cost, panel, offer, "");
}
/// What some products need besides the price.
fn extras(
    commands: &mut Commands,
    skin: &Skins,
    root: Entity,
    key: Key,
    panel: &StorePanel,
    fields: &[String; 5],
    offer: &StoreOffer,
) {
    let ready = free(panel);
    if matches!(
        offer.offer_key.as_str(),
        HIRE_OFFER | "store:hireling:25438" | "store:hireling:25437"
    ) {
        let name = row(commands, root);
        label(commands, skin, name, tr!("Hireling name"));
        field(commands, skin, name, HIRELING, &fields[HIRELING]);
        // Only hiring sends a sex; renaming and the sex change keep or toggle the current one.
        if offer.offer_key == HIRE_OFFER {
            let choices = row(commands, root);
            label(
                commands,
                skin,
                choices,
                oteryn_client_ui::tr!("Hireling sex"),
            );
            for (sex, name) in hireling_sexes() {
                let chosen = hireling_sex(fields) == Some(name);
                let kind = Kind::HirelingSex(sex);
                choice(commands, skin, choices, (key, kind), name, ready, chosen);
            }
        }
    }
    if panel.token_supported {
        // Tokens pay for few products; coins can always be chosen again.
        let switchable = panel.cosmetic_tokens.is_none()
            || offer.currency == cosmetic_tokens::CURRENCY
            || panel
                .browser
                .page
                .as_ref()
                .and_then(|page| page.products.get(panel.browser.selected))
                .is_some_and(|product| cosmetic_tokens::eligible(&product.category));
        let title = if panel.cosmetic_tokens.is_none() {
            tr!("Refresh token balance")
        } else {
            tr!("Switch coins / tokens")
        };
        let switch = Kind::TokenPayment;
        button(
            commands,
            skin,
            root,
            key,
            switch,
            title,
            ready && switchable,
        );
    }
}
