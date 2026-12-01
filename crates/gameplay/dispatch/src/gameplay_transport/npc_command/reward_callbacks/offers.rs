//! Add dispatch-owned fixture overlays to the shared offer catalogue.
use super::*;
use std::borrow::Cow;

use oteryn_gameplay_dispatch_npccmd::reward_offers::offers as catalog;

pub(super) fn load(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
) -> Option<Cow<'static, [Offer]>> {
    let offers = catalog::embedded()?;
    #[cfg(not(test))]
    let _ = admission;
    #[cfg(test)]
    if let Some(rows) = admission.states.npc_conversations.fixture_offer_rows.get() {
        let mut combined = offers.offers.clone();
        combined.extend(rows.iter().cloned());
        return catalog::valid(&combined).then_some(Cow::Owned(combined));
    }
    Some(Cow::Borrowed(&offers.offers))
}
