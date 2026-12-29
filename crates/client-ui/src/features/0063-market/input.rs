use oteryn_input_actions::NormalizedInputEvent;
/// Ctrl+M opens the Market panel, ignoring repeats and releases.
pub fn open_key(events: &[NormalizedInputEvent]) -> bool {
    crate::registered_key::pressed("0063-market-open", events)
}

/// Parse the native form atomically so invalid input never submits stale details.
pub fn edit_details(
    panel: &mut super::MarketPanel,
    item: &str,
    amount: &str,
    price: &str,
    sell: bool,
    anonymous: bool,
) -> bool {
    let parsed = (
        item.trim().parse::<u32>(),
        amount.trim().parse::<u32>(),
        price.trim().parse::<u64>(),
    );
    if let (Ok(definition), Ok(amount), Ok(price)) = parsed
        && definition > 0
        && (1..=64_000).contains(&amount)
        && price > 0
        && u128::from(amount) * u128::from(price) <= 999_999_999_999
    {
        if panel.definition != definition {
            panel.page = 0;
            panel.selected_offer = None;
            panel.rows.clear();
            panel.details.statistics = None;
        }
        panel.definition = definition;
        panel.amount = amount;
        panel.price = price;
        panel.sell = sell;
        panel.anonymous = anonymous;
        true
    } else {
        panel.feedback = Some(tr!(
            "Enter a positive item ID, amount (1–64000) and valid unit price"
        ));
        false
    }
}

pub fn coin_open_key(events: &[oteryn_input_actions::NormalizedInputEvent]) -> bool {
    crate::registered_key::pressed("0063-coin-market-open", events)
}
