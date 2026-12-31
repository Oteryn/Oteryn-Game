//! The list of goods as `npc_trader.lua` keeps it: the order, the chosen line and what each
//! line says.
use super::*;

/// The text of a line that follows the money, the stock and the known weights.
#[derive(Component, Clone, Copy)]
pub(super) struct Line {
    pub quote: Quote,
    pub price: bool,
}

/// What the texts of all lines depend on besides the listed goods.
pub(super) type Shown = (Option<u64>, usize);

pub(super) fn funds(shop: &LiveShop) -> Option<u64> {
    shop.balances
        .map(|balance| balance.carried_gold.saturating_add(balance.bank_gold))
}

pub(super) fn shown(shop: &LiveShop) -> Shown {
    (funds(shop), shop.weights.len())
}

/// `filterTradeList`: goods for sale stand first by the count the character can sell, then by
/// the chosen order, the dearest and heaviest first; goods to buy the other way round.
pub(super) fn sort(shop: &LiveShop, side: Option<NpcTradeSide>, order: Sort, rows: &mut [Quote]) {
    use std::cmp::Reverse;
    let weight = |quote: &Quote| shop.total_weight(*quote, 1);
    let selling = side == Some(NpcTradeSide::Sell);
    match (order, selling) {
        (Sort::Name, _) => rows.sort_by_cached_key(|quote| {
            shop.quote_name(*quote)
                .map_or_else(|| format!("item #{}", quote.item), str::to_lowercase)
        }),
        (Sort::Price, false) => rows.sort_by_key(|quote| quote.price),
        (Sort::Price, true) => rows.sort_by_key(|quote| Reverse(quote.price)),
        (Sort::Weight, false) => {
            rows.sort_by_key(|quote| weight(quote).unwrap_or(u128::MAX));
        }
        (Sort::Weight, true) => rows.sort_by_key(|quote| Reverse(weight(quote))),
    }
    if selling {
        rows.sort_by_cached_key(|quote| Reverse(shop.sale_owned(quote.item)));
    }
}

/// The goods chosen after the list changed: the same goods while they are listed and can be
/// sold, else the first line. A line to be kept stays chosen without anything to sell.
pub(super) fn pick(
    shop: &LiveShop,
    chosen: Option<Quote>,
    keep: bool,
    rows: &[Quote],
) -> Option<Quote> {
    chosen
        .and_then(|old| {
            rows.iter()
                .find(|row| **row == old)
                .or_else(|| rows.iter().find(|row| same_goods(old, **row)))
                .copied()
        })
        .filter(|quote| {
            keep || quote.side == NpcTradeSide::Buy
                || shop.inventory.is_none()
                || shop.backpack_owned(quote.item) > 0
        })
        .or_else(|| rows.first().copied())
}

/// The same goods under a new revision of the server's list.
pub(super) fn same_goods(old: Quote, new: Quote) -> bool {
    (old.npc, old.item, old.side, old.count) == (new.npc, new.item, new.side, new.count)
}

pub(super) fn price(shop: &LiveShop, quote: Quote) -> String {
    let mut text = format!("{} {}", context_caption("Price", "Cena"), quote.price);
    if quote.count > 1 {
        text.push_str(&format!(
            " {} {}",
            context_caption("for", "za"),
            quote.count
        ));
    }
    if let Some(weight) = shop.total_weight(quote, 1) {
        text.push_str(&format!(", {}.{:02} oz", weight / 100, weight % 100));
    }
    text
}

/// `canTradeItem`: a line is grey while the money or the stock does not allow one trade.
pub(super) fn color(shop: &LiveShop, quote: Quote) -> Color {
    let possible = match quote.side {
        NpcTradeSide::Buy => funds(shop).is_none_or(|funds| funds >= u64::from(quote.price)),
        NpcTradeSide::Sell => shop.inventory.is_none() || shop.sale_owned(quote.item) > 0,
    };
    if possible {
        Color::srgb_u8(0xc0, 0xc0, 0xc0)
    } else {
        Color::srgb_u8(0x70, 0x70, 0x70)
    }
}

pub(super) fn relabel(shop: &LiveShop, lines: &mut Query<(&Line, &mut Text, &mut TextColor)>) {
    for (line, mut text, mut tint) in lines {
        if line.price {
            text.0 = price(shop, line.quote);
        }
        tint.0 = color(shop, line.quote);
    }
}

/// The pictures of the goods: by definition, and as carried or as the market shows them.
pub(super) fn pictures(
    shop: &LiveShop,
    link: &crate::play::PlayLink,
    rows: &[Quote],
) -> std::collections::BTreeMap<u32, u16> {
    let carried = shop
        .inventory
        .iter()
        .flat_map(|inventory| {
            inventory
                .entries
                .iter()
                .chain(&inventory.main_backpack)
                .chain(inventory.equipment.iter().map(|worn| &worn.item))
        })
        .chain(shop.containers.views.iter().flat_map(|view| &view.entries))
        .map(|entry| (entry.item_definition_ref.get(), entry.appearance_id));
    let market = link.market_panel();
    let wares = market.details.items.iter().filter_map(|ware| {
        let art = ware
            .appearance
            .as_ref()
            .filter(|art| art.catalogue_digest != [0; 32])?;
        Some((ware.definition, art.object_appearance_id.get()))
    });
    rows.iter()
        .filter_map(|quote| {
            let appearance = crate::play::PlayLink::definition_appearance(quote.item)?;
            Some((quote.item, appearance))
        })
        .chain(wares)
        .chain(carried)
        .filter(|(_, appearance)| *appearance != 0)
        .collect()
}
