//! Categories and search on the left; the home, or the products with their details, on the right.
use super::super::{
    super::parts::{HoverText, Picture, arrow, combo, local_over, picture},
    extensions::{Banner, BannerStep, step_banner},
    offers,
};
use super::*;
use crate::bevy_shell::ui::sheet;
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
            source::frame(skin.inset.clone(), [1.; 4]),
            sheet::styled(
                "store.categories",
                Node {
                    flex_shrink: 0.,
                    min_height: px(0.),
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
            ChildOf(root),
        ))
        .id();
    let chosen = panel.browser.category.as_str();
    let open = unfolded(&state.categories, chosen);
    let is_child = |category: &Category| {
        state
            .categories
            .iter()
            .any(|parent| parent.key == category.parent)
    };
    // The room above the search field holds 409 pixels. More entries make place for a bar.
    let needed: f32 = state
        .categories
        .iter()
        .map(|category| match is_child(category) {
            true if open.contains(&category.parent.as_str()) => 20.,
            true => 0.,
            false => 32.,
        })
        .sum();
    let bar = needed - 10. > 409.;
    let wide = if bar { 152. } else { 166. };
    let list = scrolled(commands, left, 2, bar);
    commands
        .entity(list)
        .entry::<Node>()
        .and_modify(|mut node| node.row_gap = px(0.));
    for (index, category) in state.categories.iter().enumerate() {
        let child = is_child(category);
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
        commands.entity(entity).try_insert(sheet::styled(
            "store.category",
            Node {
                display: if !child || open.contains(&category.parent.as_str()) {
                    Display::Flex
                } else {
                    Display::None
                },
                width: px(if child { wide - 14. } else { wide }),
                height: px(if child { 20. } else { 22. }),
                margin: UiRect {
                    left: px(if child { 13. } else { 0. }),
                    top: px(if child || index == 0 { 0. } else { 10. }),
                    ..default()
                },
                flex_shrink: 0.,
                align_items: AlignItems::Center,
                ..default()
            },
        ));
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
                    sheet::styled(
                        "store.category.mark",
                        Node {
                            position_type: PositionType::Absolute,
                            width: percent(100.),
                            height: percent(100.),
                            ..default()
                        },
                    ),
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
    commands
        .entity(search)
        .entry::<Node>()
        .and_modify(|mut node| {
            node.flex_wrap = FlexWrap::NoWrap;
            node.column_gap = px(2.);
        });
    let typed = field(commands, skin, search, SEARCH, &state.fields[SEARCH]);
    commands
        .entity(typed)
        .entry::<Node>()
        .and_modify(|mut node| {
            node.flex_basis = px(0.);
            node.height = px(22.);
        });
    let go = Kind::Search;
    button(commands, skin, search, key, go, tr!("Search"), ready);
    let clear = button(commands, skin, search, key, Kind::ClearSearch, "X", ready);
    commands
        .entity(clear)
        .try_insert(HoverText(tr!("Clear the search").into()))
        .entry::<Node>()
        .and_modify(|mut node| {
            node.min_width = px(20.);
            node.width = px(20.);
        });
}
/// A picture `size` pixels wide in the middle of a frame of `edge` pixels.
fn art(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    offer: &StoreOffer,
    artwork: &Artwork,
    [edge, size]: [f32; 2],
) {
    let count = offers::stack(&offer.title).0;
    let frame = commands
        .spawn((
            source::frame(skin.inset.clone(), [1.; 4]),
            sheet::styled(
                "store.picture",
                Node {
                    width: px(edge),
                    height: px(edge),
                    flex_shrink: 0.,
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    ..default()
                },
            ),
            Pickable::IGNORE,
            ChildOf(parent),
        ))
        .id();
    let shown = offers::picture(offer, artwork, count);
    picture(commands, skin, frame, &shown, size);
}
/// The field with a price: at the right end of a product, or as wide as its Buy button.
fn price(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    panel: &StorePanel,
    offer: &StoreOffer,
    before: &str,
    right: bool,
) {
    let color = if offers::affordable(panel, offer) {
        Color::WHITE
    } else {
        RED
    };
    let text = format!("{before}{}", offers::price(offer));
    let place = commands
        .spawn((
            source::frame(skin.inset.clone(), [1.; 4]),
            sheet::styled(
                "store.price",
                Node {
                    flex_shrink: 0.,
                    justify_content: if right {
                        JustifyContent::End
                    } else {
                        JustifyContent::Center
                    },
                    align_items: AlignItems::Center,
                    ..default()
                },
            ),
            Pickable::IGNORE,
            ChildOf(parent),
        ))
        .id();
    line(commands, skin, place, &text, color);
    if offer.currency == "TIBIA_COIN" {
        coin_after(commands, skin, place, COIN);
    }
}
/// The column of prices at the lower right corner of a product.
fn prices(commands: &mut Commands, text: Entity) -> Entity {
    commands
        .spawn((
            sheet::styled(
                "store.prices",
                Node {
                    margin: UiRect::top(Val::Auto),
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::End,
                    ..default()
                },
            ),
            Pickable::IGNORE,
            ChildOf(text),
        ))
        .id()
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
    let recent = commands
        .spawn((
            source::frame(skin.inset.clone(), [1.; 4]),
            sheet::styled(
                "store.recent",
                Node {
                    flex_grow: 1.,
                    min_height: px(0.),
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
            ChildOf(root),
        ))
        .id();
    let head = commands
        .spawn((
            sheet::styled(
                "store.recent.title",
                Node {
                    flex_shrink: 0.,
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    ..default()
                },
            ),
            sheet::background("store.recent.title"),
            ChildOf(recent),
        ))
        .id();
    label(commands, skin, head, tr!("Recently Added"));
    let sunken = sunken(commands, skin, recent, "store.offers");
    let list = scrolled(commands, sunken, 3, true);
    let grid = row(commands, list);
    commands
        .entity(grid)
        .entry::<Node>()
        .and_modify(|mut node| {
            node.column_gap = px(0.);
            node.row_gap = px(0.);
        });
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
            Vec2::new(250., 78.),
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
            [70., 64.],
        );
        let text = lines(commands, entity);
        line(commands, skin, text, title, source::TEXT_COLOR);
        let place = prices(commands, text);
        price(commands, skin, place, panel, &product.offer, "", true);
    }
    if products.is_empty() && panel.browser.page.is_some() {
        label(commands, skin, list, tr!("No recent offers on this page"));
    }
    pages(commands, skin, recent, key, panel);
}
/// The darker frame of a list, which takes the free height.
fn sunken(commands: &mut Commands, skin: &Skins, parent: Entity, name: &'static str) -> Entity {
    commands
        .spawn((
            source::frame(skin.inset.clone(), [1.; 4]),
            sheet::styled(
                name,
                Node {
                    flex_grow: 1.,
                    min_height: px(0.),
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
            ChildOf(parent),
        ))
        .id()
}
fn banner(commands: &mut Commands, skin: &Skins, parent: Entity, banners: &Banners) {
    let area = commands
        .spawn((
            source::frame(skin.inset.clone(), [1.; 4]),
            sheet::styled(
                "store.banner",
                Node {
                    width: percent(100.),
                    flex_direction: FlexDirection::Column,
                    flex_shrink: 0.,
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    ..default()
                },
            ),
            ChildOf(parent),
        ))
        .id();
    let image = commands
        .spawn((
            ImageNode::default(),
            sheet::styled(
                "store.banner.picture",
                Node {
                    display: Display::None,
                    aspect_ratio: Some(3.),
                    max_width: percent(100.),
                    flex_shrink: 0.,
                    ..default()
                },
            ),
            ChildOf(area),
        ))
        .id();
    let caption = label(commands, skin, area, "");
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
            .try_insert(sheet::styled(
                "store.banner.step",
                Node {
                    position_type: PositionType::Absolute,
                    left: if forward { Val::Auto } else { px(16.) },
                    right: if forward { px(16.) } else { Val::Auto },
                    top: percent(50.),
                    margin: UiRect::top(px(-14.5)),
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    ..default()
                },
            ))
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
pub(in crate::bevy_shell::game_ui::store) struct Sorter(Key);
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
    fields: &[String; FIELDS],
) {
    let ready = free(panel);
    let order = usize::from(panel.browser.sort).min(SORTS.len() - 1);
    let options = SORTS
        .map(|caption| oteryn_client_ui::localization::tr(caption).to_owned())
        .to_vec();
    // The way through the pages stands over the list, the order over the details.
    let top = commands
        .spawn((
            source::frame(skin.inset.clone(), [1.; 4]),
            sheet::styled(
                "store.order",
                Node {
                    flex_shrink: 0.,
                    ..default()
                },
            ),
            ChildOf(root),
        ))
        .id();
    let turn = commands
        .spawn((
            sheet::styled(
                "store.pages",
                Node {
                    flex_shrink: 0.,
                    ..default()
                },
            ),
            ChildOf(top),
        ))
        .id();
    pages(commands, skin, turn, key, panel);
    let sorter = combo(commands, skin, top, options, order, 276.);
    commands
        .entity(sorter)
        .try_insert(Sorter(key))
        .observe(sort)
        .entry::<Node>()
        .and_modify(|mut node| {
            node.width = Val::Auto;
            node.flex_grow = 1.;
            node.flex_basis = px(0.);
            node.min_width = px(0.);
        });
    if !ready {
        commands.entity(sorter).try_insert(InteractionDisabled);
    }
    let content = commands
        .spawn((
            sheet::styled(
                "store.products.content",
                Node {
                    flex_grow: 1.,
                    min_height: px(0.),
                    ..default()
                },
            ),
            ChildOf(root),
        ))
        .id();
    let left = commands
        .spawn((
            source::frame(skin.inset.clone(), [1.; 4]),
            sheet::styled(
                "store.products",
                Node {
                    flex_shrink: 0.,
                    min_height: px(0.),
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
            ChildOf(content),
        ))
        .id();
    let list = scrolled(commands, left, 3, true);
    commands
        .entity(list)
        .entry::<Node>()
        .and_modify(|mut node| node.row_gap = px(1.));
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
    // Only a product with very many amounts is longer than the window.
    let selected = panel.browser.selected;
    let amounts = groups
        .iter()
        .find(|group| group.members.contains(&selected))
        .map_or(1, |group| group.members.len());
    let right = scrolled(commands, content, 4, amounts > 6);
    commands
        .entity(right)
        .entry::<Node>()
        .and_modify(|mut node| node.row_gap = px(10.));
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
    let size = Vec2::new(236., 78.);
    let entity = card(commands, skin, list, action, size, chosen, free(panel));
    art(
        commands,
        skin,
        entity,
        &shown.offer,
        &shown.artwork,
        [70., 64.],
    );
    let text = lines(commands, entity);
    line(commands, skin, text, &group.title, source::TEXT_COLOR);
    let place = prices(commands, text);
    for member in &group.members {
        if let Some(product) = products.get(*member) {
            let count = offers::stack(&product.offer.title).0;
            let before = if count > 1 {
                format!("{count}x  ")
            } else {
                String::new()
            };
            price(commands, skin, place, panel, &product.offer, &before, true);
        }
    }
}
fn details(
    commands: &mut Commands,
    skin: &Skins,
    root: Entity,
    key: Key,
    panel: &StorePanel,
    fields: &[String; FIELDS],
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
    let title = label(commands, skin, root, name);
    commands.entity(title).try_insert((
        sheet::text_color("store.details.title"),
        TextLayout::justify(Justify::Center),
        sheet::styled(
            "store.details.title",
            Node {
                width: percent(100.),
                flex_shrink: 0.,
                ..default()
            },
        ),
    ));
    let artwork = product.map(|product| product.artwork).unwrap_or_default();
    let part = |commands: &mut Commands, parent, grow, direction| {
        commands
            .spawn((
                sheet::styled(
                    "store.details.part",
                    Node {
                        flex_grow: grow,
                        min_width: px(0.),
                        flex_shrink: 0.,
                        flex_direction: direction,
                        ..default()
                    },
                ),
                ChildOf(parent),
            ))
            .id()
    };
    let body = part(commands, root, 0., FlexDirection::Row);
    art(commands, skin, body, offer, &artwork, [130., 128.]);
    let grid = part(commands, body, 1., FlexDirection::Column);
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
    fields: &[String; FIELDS],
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
            sheet::styled(
                "store.details.amount",
                Node {
                    flex_shrink: 0.,
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Stretch,
                    ..default()
                },
            ),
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
    price(commands, skin, cell, panel, offer, "", false);
}
/// What some products need besides the price.
fn extras(
    commands: &mut Commands,
    skin: &Skins,
    root: Entity,
    key: Key,
    panel: &StorePanel,
    fields: &[String; FIELDS],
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
