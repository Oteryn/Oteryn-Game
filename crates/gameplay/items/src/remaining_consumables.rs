//! Keg filling rules from Crystal 201189f871d23597b82caf88fd611454a2ddefb8,
//! `data/scripts/actions/objects/cask_and_kegs.lua:2-23,33-54`.

oteryn_gameplay_domain::content_profile!(include_str!("../../../../content/items/dispensers.json"),
    dispensers: [(u32,u32,u32,u32);11],
);

#[test]
fn loads_dispensers() -> Result<(), serde_json::Error> {
    let json: serde_json::Value =
        serde_json::from_str(include_str!("../../../../content/items/dispensers.json"))?;
    assert_eq!(
        json,
        serde_json::json!({
            "dispensers": PROFILE.dispensers,
        })
    );
    Ok(())
}

/// The atomic inventory changes required by one flask-on-keg interaction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KegFill {
    pub potion_id: u32,
    pub filled: u16,
    pub empty_flasks_remaining: u16,
    pub charges_remaining: u16,
}

impl KegFill {
    /// Crystal removes the target when its final charge is spent (lines 52-54).
    pub const fn removes_keg(self) -> bool {
        self.charges_remaining == 0
    }
}

/// Dispensers spend charges only through flask filling, never through plain use.
pub fn is_dispenser(item: u32) -> bool {
    contents(item).is_some()
}

// Each row pairs a cask and keg with their empty flask and potion.
const fn contents(keg: u32) -> Option<(u32, u32)> {
    let mut index = 0;
    while index < PROFILE.dispensers.len() {
        let (cask, barrel, flask, potion) = PROFILE.dispensers[index];
        if keg == cask || keg == barrel {
            return Some((flask, potion));
        }
        index += 1;
    }
    None
}

/// The potion a cask or keg fills into a flask, if `keg` is one.
pub const fn dispensed_potion(keg: u32) -> Option<u32> {
    match contents(keg) {
        Some((_, potion)) => Some(potion),
        None => None,
    }
}

/// Match the flask to the dispenser, then fill at most the available charges.
/// The caller must commit both inventory changes together; this plan grants no custody.
pub fn keg_fill(keg: u32, flask: u32, count: u16, charges: u16) -> Option<KegFill> {
    let (required, potion_id) = contents(keg)?;
    if flask != required || count == 0 || charges == 0 {
        return None;
    }
    let filled = count.min(charges);
    Some(KegFill {
        potion_id,
        filled,
        empty_flasks_remaining: count - filled,
        charges_remaining: charges - filled,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reaudit_consumable_variants() {
        for (cask, keg, flask, potion) in [
            (25879, 25903, 285, 266),
            (25880, 25904, 283, 236),
            (25881, 25905, 284, 239),
            (25882, 25906, 284, 7643),
            (25883, 25907, 284, 23375),
            (25889, 25908, 285, 268),
            (25890, 25909, 283, 237),
            (25891, 25910, 284, 238),
            (25892, 25911, 284, 23373),
            (25899, 25913, 284, 7642),
            (25900, 25914, 284, 23374),
        ] {
            for dispenser in [cask, keg] {
                assert!(is_dispenser(dispenser));
                let last = keg_fill(dispenser, flask, 10, 3);
                assert_eq!(
                    last,
                    Some(KegFill {
                        potion_id: potion,
                        filled: 3,
                        empty_flasks_remaining: 7,
                        charges_remaining: 0,
                    })
                );
                assert!(last.is_some_and(KegFill::removes_keg));
                assert_eq!(
                    keg_fill(dispenser, flask, 3, 10),
                    Some(KegFill {
                        potion_id: potion,
                        filled: 3,
                        empty_flasks_remaining: 0,
                        charges_remaining: 7,
                    })
                );
                assert_eq!(keg_fill(dispenser, 999, 1, 1), None);
                assert_eq!(keg_fill(dispenser, flask, 1, 0), None);
                assert_eq!(keg_fill(dispenser, flask, 0, 1), None);
            }
        }
        assert!(!is_dispenser(0));
        assert_eq!(keg_fill(0, 285, 1, 1), None);
    }
}
