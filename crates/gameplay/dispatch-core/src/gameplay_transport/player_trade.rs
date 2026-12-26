//! Core part of `gameplay_transport::player_trade`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::item_ref_admission::NativeItemWeights;
use crate::durability::player_trade::PlayerTradeContent;
use oteryn_gameplay_economy::player_trade::TradeFlag;

impl PlayerTradeContent for NativeItemWeights<'_> {
    fn player_trade_flags(
        &self,
        definition: &crate::durability::item_mint::TypedDefinitionRef,
    ) -> Option<(TradeFlag, bool)> {
        use crate::content::ReferenceItemField as F;
        let s = &self
            .0
            .item_policy(&definition.production_key, &definition.revision_ref)?
            .record()
            .semantics;
        let flag = match &s.trade_restrictions {
            F::Unknown => TradeFlag::Unknown,
            F::Known(r) => match r.tradeable {
                F::Unknown => TradeFlag::Unknown,
                F::Known(v) => TradeFlag::Known(v),
                _ => TradeFlag::Ambiguous,
            },
            _ => TradeFlag::Ambiguous,
        };
        let pickupable = matches!(&s.physical, F::Known(p) if p.pickupable == F::Known(true));
        Some((flag, pickupable))
    }
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    /// Parks the resolver of an open exchange that finds the holder busy.
    pub static STEP_TRADE_CHECKOUT_BARRIER:
        std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}
