use super::SwingWeapon;
use crate::content::ProjectV2RangedElement;

/// Crystal 201189f8 weapons.cpp:348-370 applies cleave to each truncated weapon component.
pub(super) fn split(
    weapon: SwingWeapon,
    damage: i64,
    cleave_bps: Option<u64>,
) -> Option<(i64, i64, ProjectV2RangedElement)> {
    let (physical, secondary, element) = weapon.split_damage(damage)?;
    let Some(cleave) = cleave_bps else {
        return Some((physical, secondary, element));
    };
    let scale = |component| {
        i64::try_from(i128::from(component) * i128::from(cleave) / 10_000).unwrap_or(i64::MAX)
    };
    Some((scale(physical), scale(secondary), element))
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;
    use oteryn_gameplay_combat_rules::resolution::MeleeSkill;

    #[test]
    fn cleave_scales_each_intrinsic_melee_component() {
        // Eldritch Claymore: 6 physical + 50 fire attack, 3% cleave.
        let fire = ProjectV2RangedElement::Fire;
        let weapon = SwingWeapon::Melee {
            attack: 6,
            elemental: Some((50, fire)),
            skill: MeleeSkill::Sword,
        };
        assert_eq!(split(weapon, 112, None), Some((12, 100, fire)));
        assert_eq!(split(weapon, 112, Some(300)), Some((0, 3, fire)));
    }
}
