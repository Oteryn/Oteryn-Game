//! Core part of `gameplay_transport::imbuement`, moved unchanged from `oteryn-gameplay-dispatch-progression`.

use crate::content::{ReferenceItemField, ReferenceItemImbuement};
use oteryn_gameplay_items::imbuement::IMBUEMENT_TIER_RULES;
use oteryn_protocol_oteryn::imbuement as wire;

/// The slots and the applicable offers of one item definition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Allowance {
    pub slot_count: u8,
    pub offers: Vec<wire::ImbuementOffer>,
}

/// `None` unless the content declares 1-3 slots. Offers need both the allowed families and
/// the excluded families to be known; D1163 admits every tier on an admitted family.
pub fn allowance(imbuement: &ReferenceItemField<ReferenceItemImbuement>) -> Option<Allowance> {
    let ReferenceItemField::Known(imbuement) = imbuement else {
        return None;
    };
    let ReferenceItemField::Known(slot_count) = imbuement.slot_count else {
        return None;
    };
    if !(1..=wire::MAX_SLOTS).contains(&slot_count) {
        return None;
    }
    let excluded = match &imbuement.excluded_families {
        ReferenceItemField::Known(excluded) => Some(excluded.as_slice()),
        ReferenceItemField::NotApplicable => Some(&[][..]),
        _ => None,
    };
    let mut families: Vec<u8> = match (&imbuement.allowed_family_tiers, excluded) {
        (ReferenceItemField::Known(allowed), Some(excluded)) => allowed
            .iter()
            .filter(|allowance| !excluded.contains(&allowance.family))
            .map(|allowance| allowance.family.wire())
            .collect(),
        _ => Vec::new(),
    };
    families = families
        .into_iter()
        .flat_map(|family| match family {
            2 => vec![21, 22, 23, 24, 25],
            13 => vec![26],
            other => vec![other],
        })
        .collect();
    families.sort_unstable();
    families.dedup();
    let offers = families
        .into_iter()
        .flat_map(|family| {
            IMBUEMENT_TIER_RULES
                .iter()
                .map(move |rules| wire::ImbuementOffer {
                    family,
                    tier: rules.tier as u8,
                    gold: u32::try_from(rules.apply_gold).unwrap_or(u32::MAX),
                    requires_premium: rules.requires_premium,
                })
        })
        .collect();
    Some(Allowance { slot_count, offers })
}
