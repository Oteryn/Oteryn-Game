//! Furniture targets from the complete Crystal201189f native Item capture.
//! `items.hpp:168-170` / `game.cpp:2761-2767`: every buyable isWrappable target
//! is delivered as decoration kit23398 with its original unWrapId.
pub const DECORATION_KIT_ITEM_ID: u32 = super::PROFILE.decoration_kit;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Catalogue<'a> {
    #[serde(rename = "source")]
    _source: &'a str,
    wrapped_trade_item_ids: [u32; 18],
}

// An invalid generated catalogue is a build defect.
#[allow(clippy::expect_used)]
static CATALOGUE: std::sync::LazyLock<Catalogue<'static>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../../content/houses/hireling-wrapped-trade.json"
    ))
    .expect("invalid hireling furniture catalogue")
});
#[test]
fn embedded_catalogue_loads() {
    std::sync::LazyLock::force(&CATALOGUE);
}

/// Keep slice lookups and by-value iteration available to existing callers.
pub struct WrappedTradeItemIds;
pub const WRAPPED_TRADE_ITEM_IDS: WrappedTradeItemIds = WrappedTradeItemIds;

impl std::ops::Deref for WrappedTradeItemIds {
    type Target = [u32];

    fn deref(&self) -> &Self::Target {
        &CATALOGUE.wrapped_trade_item_ids
    }
}

impl IntoIterator for WrappedTradeItemIds {
    type Item = &'static u32;
    type IntoIter = std::slice::Iter<'static, u32>;

    fn into_iter(self) -> Self::IntoIter {
        CATALOGUE.wrapped_trade_item_ids.iter()
    }
}

pub fn wrapped_trade_item(item: u32) -> bool {
    WRAPPED_TRADE_ITEM_IDS.binary_search(&item).is_ok()
}

pub fn wrapped_buy(row: usize) -> Option<&'static super::TradeRow> {
    let row = super::ROWS.get(row)?;
    (row.buy > 0 && wrapped_trade_item(row.item_id)).then_some(row)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_complete_capture_has_eighteen_source_backed_buy_targets() {
        assert_eq!(WRAPPED_TRADE_ITEM_IDS.len(), 18);
        assert!(
            WRAPPED_TRADE_ITEM_IDS
                .windows(2)
                .all(|pair| pair[0] < pair[1])
        );
        assert_eq!(
            super::super::ROWS
                .iter()
                .enumerate()
                .filter(|(index, _)| wrapped_buy(*index).is_some())
                .count(),
            18
        );
        assert!(WRAPPED_TRADE_ITEM_IDS.iter().all(|id| {
            super::super::ROWS
                .iter()
                .any(|row| row.item_id == *id && row.buy > 0)
        }));
        // The three malformed source SELL rows are not furniture and cannot opt in.
        assert!(
            [3657, 5526, 25686, 23398]
                .into_iter()
                .all(|id| !wrapped_trade_item(id))
        );
    }
}
