//! Continue the user's bulk sale only after a successful acknowledgement.
use super::*;
use std::time::{Duration, Instant};

/// Sell All takes at most this many stacks of one type; a full batch can have left more.
const BATCH_STACKS: u32 = 20;
/// The new count of the goods follows the answer. A sale from a closed bag changes no count
/// shown here, so the wait for it ends.
const COUNT_FOLLOWS: Duration = Duration::from_secs(1);

/// One sale of the running Sell All.
#[derive(Clone, Copy)]
pub struct Sale {
    quote: Quote,
    owned: u64,
    answered: Option<Instant>,
}
impl Sale {
    pub(super) fn new(quote: Quote, owned: u64) -> Self {
        Self {
            quote,
            owned,
            answered: None,
        }
    }
}

pub(super) fn eligible(
    panel: &oteryn_client_ui::npc_shop::NpcShopPanel,
) -> impl Iterator<Item = Quote> + '_ {
    panel.live.quotes().into_iter().filter(|q| {
        q.side == NpcTradeSide::Sell
            && q.count == 1
            && panel.live.sale_owned(q.item) > 0
            && !panel.sale_exclusions.contains(&q.item)
    })
}

/// `checkSellAllTooltip`: what Sell All sells, for how much, and the sum.
pub(super) fn summary(panel: &oteryn_client_ui::npc_shop::NpcShopPanel) -> String {
    let gold = context_caption("gold", "złota");
    let mut seen = std::collections::BTreeSet::new();
    let mut total = 0_u64;
    let mut text = String::new();
    for quote in eligible(panel).filter(|quote| seen.insert(quote.item)) {
        let owned = panel.live.sale_owned(quote.item);
        let worth = owned.saturating_mul(u64::from(quote.price));
        total = total.saturating_add(worth);
        let name = (panel.live.quote_name(quote))
            .map_or_else(|| format!("item #{}", quote.item), str::to_owned);
        text.push_str(&format!("{owned} {name} ({worth} {gold})\n"));
    }
    if !text.is_empty() {
        let sum = context_caption("Total:", "Razem:");
        text.push_str(&format!("{sum} {total} {gold}"));
    }
    text
}

pub(super) fn advance(
    state: &mut State,
    owner: &HostOwner,
    link: &crate::play::PlayLink,
    panel: &oteryn_client_ui::npc_shop::NpcShopPanel,
) {
    if state.sales.is_empty() && state.sale_inventory.is_none() {
        return;
    }
    if owner.input_locked() || !link.npc_shop_is_open() || state.side != Some(NpcTradeSide::Sell) {
        state.stop_sales();
        return;
    }
    if panel.pending {
        return;
    }
    let rejected = oteryn_session::NpcIntentDisposition::Rejected;
    let Some(result) = panel
        .result
        .as_ref()
        .filter(|r| panel.feedback.is_none() || r.disposition == rejected)
    else {
        state.stop_sales();
        return;
    };
    match result.disposition {
        oteryn_session::NpcIntentDisposition::Ok if result.sold_units > 0 => {
            if let Some(sale) = &mut state.sale_inventory {
                let answered = *sale.answered.get_or_insert_with(Instant::now);
                let left = panel.live.sale_owned(sale.quote.item);
                if left >= sale.owned && answered.elapsed() < COUNT_FOLLOWS {
                    return;
                }
                let quote = sale.quote;
                state.sale_inventory = None;
                if result.sold_units >= BATCH_STACKS && left > 0 {
                    state.sales.push_front(quote);
                }
            }
        }
        // The server refuses one type it will not take (an equipped tiered or imbued item,
        // shop_options.rs), which the inventory view cannot tell apart; sell the other types.
        oteryn_session::NpcIntentDisposition::Rejected => state.sale_inventory = None,
        _ => {
            state.stop_sales();
            return;
        }
    }
    while let Some(quote) = state.sales.pop_front() {
        if panel.sale_exclusions.contains(&quote.item) {
            continue;
        }
        if panel.live.look(quote).is_none() {
            state.stop_sales();
            return;
        }
        if panel.live.sale_owned(quote.item) > 0 {
            state.sale_inventory = Some(Sale::new(quote, panel.live.sale_owned(quote.item)));
            if !link.npc_sell_all_request(quote) {
                state.stop_sales();
            }
            return;
        }
    }
}
