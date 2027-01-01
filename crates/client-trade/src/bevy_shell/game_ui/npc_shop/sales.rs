//! Continue the user's bulk sale only after a successful acknowledgement.
use super::*;
use std::time::{Duration, Instant};

/// Sell All takes at most this many stacks of one type; a full batch can have left more.
const BATCH_STACKS: u32 = 20;
/// The new count of the goods follows the answer. A sale from a closed bag changes no count
/// shown here, so the wait for it ends.
const COUNT_FOLLOWS: Duration = Duration::from_secs(1);

/// One sale of the running Sell All.
pub struct Sale {
    quote: Quote,
    owned: u64,
    answered: Option<Instant>,
    /// Asked only for what a closed bag may still hold: how the sale before it went.
    before: Option<String>,
}
impl Sale {
    pub(super) fn new(quote: Quote, owned: u64) -> Self {
        Self {
            quote,
            owned,
            answered: None,
            before: None,
        }
    }
}

pub(super) fn eligible(
    panel: &oteryn_client_ui::npc_shop::NpcShopPanel,
) -> impl Iterator<Item = Quote> + '_ {
    panel.live.quotes().into_iter().filter(|q| {
        q.side == NpcTradeSide::Sell
            && q.count == 1
            && panel.live.quote_sale_owned(*q) > 0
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
        let owned = panel.live.quote_sale_owned(quote);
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
    let mut follow_up = None;
    let mut said = None;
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
                let left = panel.live.quote_sale_owned(sale.quote);
                if left >= sale.owned && answered.elapsed() < COUNT_FOLLOWS {
                    return;
                }
                let quote = sale.quote;
                state.sale_inventory = None;
                // The server sells out of closed bags too, whose stacks no count here shows.
                if result.sold_units >= BATCH_STACKS
                    && (left > 0 || amount::hides_stock(owner, &panel.live))
                {
                    state.sales.push_front(quote);
                    follow_up = Some((quote, oteryn_client_ui::npc_shop::panel_text(panel)));
                }
            }
        }
        // The server refuses one type it will not take (an equipped tiered or imbued item,
        // shop_options.rs), which the inventory view cannot tell apart; sell the other types.
        // A closed bag without more of the goods is refused with the same answer.
        oteryn_session::NpcIntentDisposition::Rejected => {
            said = state
                .sale_inventory
                .take()
                .and_then(|sale| sale.before)
                .map(|before| {
                    let end = context_caption("No more was sold.", "Więcej nie sprzedano.");
                    format!("{before} {end}")
                });
        }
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
        let owned = panel.live.quote_sale_owned(quote);
        let before = follow_up
            .take()
            .filter(|(again, _)| owned == 0 && *again == quote)
            .map(|(_, before)| before);
        if owned > 0 || before.is_some() {
            state.sale_inventory = Some(Sale {
                before,
                ..Sale::new(quote, owned)
            });
            if !link.npc_sell_all_request(quote) {
                state.stop_sales();
            }
            return;
        }
    }
    if let Some(said) = said {
        state.feedback = said;
    }
}
