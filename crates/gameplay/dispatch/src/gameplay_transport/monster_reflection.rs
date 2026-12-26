#[cfg(test)]
#[allow(unused_imports)]
use crate::player_lethal::PlayerHitKind;

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::monster_reflection::MonsterReflection;
#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::monster_reflection::damage;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::monster_reflection::species_percent;

#[cfg(test)]
mod tests {
    use super::{PlayerHitKind, damage, species_percent};
    fn percent(definition: &[u8], element: &str) -> u32 {
        species_percent(definition, PlayerHitKind::from_element(Some(element)))
    }

    #[test]
    fn menacing_carnivor_reflects_physical_only() {
        let carnivor = b"oteryn:creature.menacing_carnivor";
        assert_eq!(percent(carnivor, "physical"), 100);
        assert_eq!(percent(b"oteryn:creature.spiky_carnivor", "physical"), 50);
        assert_eq!(percent(carnivor, "fire"), 0);
        assert_eq!(percent(b"oteryn:creature.rat", "physical"), 0);
    }

    #[test]
    fn reflected_damage_is_capped_at_one_percent_of_max_health_rounded_up() {
        assert_eq!(damage(50, 100, 10_000), Some(50));
        assert_eq!(damage(500, 100, 10_000), Some(100));
        assert_eq!(damage(500, 100, 1_001), Some(11));
        assert_eq!(damage(0, 100, 1_000), Some(0));
    }
}
