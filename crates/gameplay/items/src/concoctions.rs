//! W09 concoction identities from Crystal 201189f8.
//!
//! `data/scripts/actions/items/drome_cube.lua:2-23` owns the twenty item identities.
//! Activation and online-time accounting belong to the existing item-use durable owner.

pub const CONCOCTION_COUNT: usize = 20;

const SOURCE: &str = include_str!("../../../../content/items/concoctions.json");

// The public key accessor is const. Read the ordered array of unescaped
// production keys at compile time and check it against Serde below.
const KEYS: [&str; 20] = {
    let mut rest = SOURCE;
    while rest.as_bytes()[0] != b'[' {
        rest = rest.split_at(1).1;
    }
    let mut keys = [""; 20];
    let mut i = 0;
    while i < keys.len() {
        while rest.as_bytes()[0] != b'"' {
            rest = rest.split_at(1).1;
        }
        rest = rest.split_at(1).1;
        let mut end = 0;
        while rest.as_bytes()[end] != b'"' {
            end += 1;
        }
        keys[i] = rest.split_at(end).0;
        rest = rest.split_at(end + 1).1;
        i += 1;
    }
    keys
};

#[cfg(test)]
#[test]
fn item_key_catalogue_invariants() -> Result<(), serde_json::Error> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Catalogue<'a> {
        #[serde(rename = "source")]
        _source: &'a str,
        keys: [&'a str; 20],
    }

    let parsed: Catalogue = serde_json::from_str(SOURCE)?;
    assert_eq!(KEYS, parsed.keys);
    assert_eq!(
        KEYS.into_iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        20
    );
    Ok(())
}

const fn source_id(index: usize) -> u32 {
    let (_, digits) = KEYS[index].split_at("oteryn:item.tibia.i".len());
    let Ok(value) = u32::from_str_radix(digits, 10) else {
        unreachable!()
    };
    value
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum Concoction {
    KooldownAid = source_id(0),
    StrikeEnhancement = source_id(1),
    StaminaExtension = source_id(2),
    CharmUpgrade = source_id(3),
    WealthDuplex = source_id(4),
    BestiaryBetterment = source_id(5),
    FireResilience = source_id(6),
    IceResilience = source_id(7),
    EarthResilience = source_id(8),
    EnergyResilience = source_id(9),
    HolyResilience = source_id(10),
    DeathResilience = source_id(11),
    PhysicalResilience = source_id(12),
    FireAmplification = source_id(13),
    IceAmplification = source_id(14),
    EarthAmplification = source_id(15),
    EnergyAmplification = source_id(16),
    HolyAmplification = source_id(17),
    DeathAmplification = source_id(18),
    PhysicalAmplification = source_id(19),
}

/// Donor pool order, not a bag overlay: every entry has the same probability and count one.
pub const ALL: [Concoction; CONCOCTION_COUNT] = [
    Concoction::KooldownAid,
    Concoction::StrikeEnhancement,
    Concoction::StaminaExtension,
    Concoction::CharmUpgrade,
    Concoction::WealthDuplex,
    Concoction::BestiaryBetterment,
    Concoction::FireResilience,
    Concoction::IceResilience,
    Concoction::EarthResilience,
    Concoction::EnergyResilience,
    Concoction::HolyResilience,
    Concoction::DeathResilience,
    Concoction::PhysicalResilience,
    Concoction::FireAmplification,
    Concoction::IceAmplification,
    Concoction::EarthAmplification,
    Concoction::EnergyAmplification,
    Concoction::HolyAmplification,
    Concoction::DeathAmplification,
    Concoction::PhysicalAmplification,
];

impl Concoction {
    pub fn from_item_id(id: u32) -> Option<Self> {
        let offset = id.checked_sub(Self::KooldownAid as u32)?;
        ALL.get(usize::try_from(offset).ok()?).copied()
    }

    pub fn from_production_key(key: &str) -> Option<Self> {
        let id = key.strip_prefix("oteryn:item.tibia.i")?.parse().ok()?;
        Self::from_item_id(id).filter(|kind| kind.production_key() == key)
    }

    pub const fn item_id(self) -> u32 {
        self as u32
    }

    pub const fn index(self) -> usize {
        (self as u32 - Self::KooldownAid as u32) as usize
    }

    pub const fn production_key(self) -> &'static str {
        KEYS[self.index()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cube_pool_and_every_identity_are_bijective() {
        for (index, kind) in ALL.into_iter().enumerate() {
            assert_eq!(kind.index(), index);
            assert_eq!(kind.item_id(), 36723 + index as u32);
            assert_eq!(Concoction::from_item_id(kind.item_id()), Some(kind));
            assert_eq!(
                Concoction::from_production_key(kind.production_key()),
                Some(kind)
            );
        }
        for id in [0, 36722, 36743, 36827, u32::MAX] {
            assert_eq!(Concoction::from_item_id(id), None);
        }
        for key in [
            "",
            "36727",
            crate::drome_cube::DROME_CUBE_KEY,
            "oteryn:item.tibia.i036727",
        ] {
            assert_eq!(Concoction::from_production_key(key), None);
        }
    }
}
