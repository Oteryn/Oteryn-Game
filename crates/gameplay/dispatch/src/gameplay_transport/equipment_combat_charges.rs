//! Charge-only resistance for the direct swing owner. Timed item expiry owns custody.
#[cfg(test)]
#[allow(unused_imports)]
use crate::content::{ReferenceRationalPercent, ReferenceResistanceKind as Kind};
#[cfg(test)]
#[allow(unused_imports)]
use crate::player_lethal::PlayerHitKind;
#[cfg(test)]
#[allow(unused_imports)]
use std::collections::{BTreeMap, BTreeSet};

#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::equipment_move::equipment_effects_owner::combat_charges::CombatCharges;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;

    #[test]
    fn charged_physical_protection_rounds_for_each_item() {
        let amulet = [1; 16];
        let ring = [2; 16];
        let charges = CombatCharges {
            items: BTreeMap::new(),
            protections: [(amulet, 6), (ring, 20)]
                .into_iter()
                .map(|(item, numerator)| {
                    (
                        item,
                        BTreeMap::from([(
                            Kind::Physical,
                            ReferenceRationalPercent {
                                numerator,
                                denominator: 1,
                            },
                        )]),
                    )
                })
                .collect(),
        };
        let mut spends = BTreeSet::new();
        assert_eq!(
            charges.mitigate(&mut spends, 2, PlayerHitKind::Physical),
            Some(0)
        );
        assert_eq!(spends, BTreeSet::from([amulet, ring]));
        spends.clear();
        assert_eq!(
            charges.mitigate(&mut spends, 1, PlayerHitKind::Physical),
            Some(0)
        );
        assert_eq!(spends, BTreeSet::from([amulet, ring]));
    }

    #[test]
    fn charged_weakness_only_amplifies_the_matching_element() {
        let amulet = [1; 16];
        let charges = CombatCharges {
            items: BTreeMap::new(),
            protections: vec![(
                amulet,
                BTreeMap::from([(
                    Kind::Fire,
                    ReferenceRationalPercent {
                        numerator: -10,
                        denominator: 1,
                    },
                )]),
            )],
        };
        let mut spends = BTreeSet::new();
        assert_eq!(
            charges.mitigate(&mut spends, 10, PlayerHitKind::Physical),
            Some(10)
        );
        assert!(spends.is_empty());
        assert_eq!(
            charges.mitigate(&mut spends, 10, PlayerHitKind::Fire),
            Some(11)
        );
        assert_eq!(spends, BTreeSet::from([amulet]));
    }
}
