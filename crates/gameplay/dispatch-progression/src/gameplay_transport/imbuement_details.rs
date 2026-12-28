//! Material projection from the same admitted item window as IMBUE_V1.
use crate::gameplay_transport::host::OfferedCapability;
use oteryn_gameplay_items::imbuement::{IMBUEMENT_TIER_RULES, imbuement_recipe};
use oteryn_protocol_oteryn::{imbuement, imbuement_details as wire, item_view::ItemHandle};
pub fn offered(base: &[OfferedCapability], available: bool) -> Vec<OfferedCapability> {
    base.iter()
        .copied()
        .filter(|entry| {
            available
                || !matches!(
                    entry.id,
                    wire::CAPABILITY_IMBUEMENT_DETAILS_V1
                        | wire::CAPABILITY_IMBUEMENT_AFFORDABILITY_V1
                )
        })
        .collect()
}
pub fn project(item: ItemHandle, window: &imbuement::ImbuementWindow) -> Option<wire::Reply> {
    let mut quotes = Vec::with_capacity(window.offers.len());
    for offer in &window.offers {
        let rules = IMBUEMENT_TIER_RULES.get(usize::from(offer.tier.checked_sub(1)?))?;
        let recipe = imbuement_recipe(offer.family, offer.tier);
        quotes.push(wire::Quote {
            family: offer.family,
            tier: offer.tier,
            gold: offer.gold,
            requires_premium: offer.requires_premium,
            recipe_available: recipe.is_some(),
            success_percent: rules.success_percent,
            materials: recipe.map_or_else(Vec::new, |recipe| {
                recipe
                    .materials
                    .iter()
                    .map(|(key, quantity)| wire::Material {
                        definition_key: (*key).into(),
                        quantity: *quantity,
                    })
                    .collect()
            }),
        });
    }
    quotes.sort_by_key(|quote| (quote.family, quote.tier));
    Some(wire::Reply { item, quotes })
}
impl<H: crate::gameplay_transport::host::ProgressionHost>
    crate::gameplay_transport::host::ProgressionOwner<'_, '_, '_, '_, H>
{
    pub async fn observe_imbuement_funds(
        &self,
        admitted: crate::gameplay_transport::host::AdmittedSession,
    ) -> Option<u64> {
        use crate::domain::currency::Coin;
        let fence = admitted.item_fence?;
        if fence.connection_generation.get() != admitted.continuity.connection_generation
            || fence.game_session_id != admitted.game_session_id
        {
            return None;
        }
        let index = self.active_generation?.native_gameplay()?.item_index()?;
        let [gold, platinum, crystal] = Coin::ALL.map(|coin| index.revision(coin.production_key()));
        let revisions = [gold?.into(), platinum?.into(), crystal?.into()];
        self.root
            .read_imbuement_funds(self.character, self.holder, fence, revisions)
            .await
            .ok()?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn imbuement_details_projection_uses_admitted_offer_and_canonical_recipe() -> Result<(), String>
    {
        let item = ItemHandle::new(7).ok_or("handle")?;
        let window = imbuement::ImbuementWindow {
            slot_count: 2,
            applied: vec![],
            offers: vec![imbuement::ImbuementOffer {
                family: 1,
                tier: 1,
                gold: 7500,
                requires_premium: false,
            }],
            clear_gold: 15000,
        };
        let reply = project(item, &window).ok_or("projection")?;
        assert_eq!(reply.quotes[0].success_percent, 100);
        assert_eq!(reply.quotes[0].gold, window.offers[0].gold);
        let recipe = imbuement_recipe(1, 1).ok_or("recipe")?;
        assert_eq!(
            reply.quotes[0].materials[0].definition_key,
            recipe.materials[0].0
        );
        assert_eq!(reply.quotes[0].materials[0].quantity, recipe.materials[0].1);
        let encoded = wire::encode_reply(&reply).map_err(|e| format!("{e:?}"))?;
        assert_eq!(
            wire::decode_reply(&encoded).map_err(|e| format!("{e:?}"))?,
            reply
        );
        Ok(())
    }
}
