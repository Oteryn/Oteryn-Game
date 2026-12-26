//! The Store shows a character only the potions and kegs its vocation can drink
//! (tibia.fandom.com/wiki/Store, Consumables). A purchase of a hidden offer is not refused.
use super::{AdmittedSession, ComposedFreshAdmission, RuntimeCatalogue, TypedDefinitionRef, rules};
use crate::content::native_gameplay::NativeGameplayState;
use crate::spell::Vocation;
use oteryn_gameplay_items::remaining_consumables::dispensed_potion;

const ITEM_KEY: &str = "oteryn:item.tibia.i";

/// The reader's vocation, `None` while the actor has no live spell state.
pub(super) async fn reader(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> Option<Vocation> {
    let actor = admitted.runtime_actor?;
    let (runtime, states) = owner.runtime_with_spell_states().await;
    Some(
        states
            .get(&runtime, actor, admitted.game_session_id)?
            .character_facts()
            .vocation,
    )
}

/// The potion behind an offer: the potion itself, or what its keg fills into a flask.
fn potion(category: &str, item: &str) -> Option<String> {
    match category {
        "consumables.potions" => Some(item.to_owned()),
        "consumables.kegs" => {
            let keg = item.strip_prefix(ITEM_KEY)?.parse().ok()?;
            Some(format!("{ITEM_KEY}{}", dispensed_potion(keg)?))
        }
        _ => None,
    }
}

pub(super) fn offered(
    native: Option<&NativeGameplayState>,
    catalogue: &RuntimeCatalogue,
    offer: &rules::AdmittedOffer,
    reader: Option<Vocation>,
) -> bool {
    let (Some(native), Some(vocation), Some(unit)) =
        (native, reader, catalogue.item_units(&offer.key).first())
    else {
        return true;
    };
    potion(&offer.category, &unit.key).is_none_or(|production_key| {
        crate::gameplay_transport::item_use::usable_by_vocation(
            native,
            &TypedDefinitionRef {
                family: "Item".into(),
                production_key,
                revision_ref: unit.revision.clone(),
            },
            vocation,
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_potion_and_keg_of_the_store_names_its_potion() -> Result<(), &'static str> {
        let catalogue = super::super::CATALOGUE
            .as_ref()
            .ok_or("embedded catalogue")?;
        let mut kegs = 0;
        for offer in catalogue.entries() {
            let unit = catalogue.item_units(&offer.key).first();
            let named = unit.and_then(|unit| potion(&offer.category, &unit.key));
            let drink = matches!(
                offer.category.as_str(),
                "consumables.potions" | "consumables.kegs"
            );
            assert_eq!(named.is_some(), drink, "{}", offer.key);
            if offer.category == "consumables.kegs" {
                kegs += 1;
                assert_ne!(named, unit.map(|unit| unit.key.clone()), "{}", offer.key);
            }
        }
        assert_eq!(kegs, 11);
        assert_eq!(
            potion("consumables.kegs", "oteryn:item.tibia.i25911").as_deref(),
            Some("oteryn:item.tibia.i23373")
        );
        Ok(())
    }
}
