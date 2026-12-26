//! Source critical owner: Global 1% monster auto-attack floor and closed source overrides.
//! Global monster extra damage and dynamic SoulPit boosts remain unqualified.
#![allow(
    dead_code,
    reason = "Private source-qualified monster owner ABI is native-tested; shipping gameplay loop activation remains a separate integration gate"
)]
use oteryn_simulation_determinism::{
    DecisionOccurrenceId, GameplayDecisionRoot, deterministic_decision_u64,
};
pub const CRITICAL_BASELINE_QUALIFICATION: &str =
    "PROJECT_SOURCE_CRITICAL_BONUS_ZERO(GlobalAutoAttackChanceQualifiedDynamicCriticalUnverified)";
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceCriticalBaseline {
    chance_ppm: u32,
    bonus_basis_points: u32,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceCriticalEvent {
    pub critical: bool,
    pub bonus_basis_points: u32,
    pub qualification: &'static str,
}
impl SourceCriticalEvent {
    pub fn apply_damage(self, amount: u32) -> u64 {
        let amount = u64::from(amount);
        if !self.critical {
            return amount;
        }
        amount + (amount * u64::from(self.bonus_basis_points) + 5_000) / 10_000
    }
}
// This leaf crate has no serde dependency. Only accept an object of unique
// creature keys with [chance in ppm, spell damage bonus in basis points].
type Override = (&'static str, u32, u32);
fn overrides(source: &'static str) -> Option<[Override; 5]> {
    fn decimal(text: &str) -> Option<u32> {
        let text = text.trim();
        if (text.len() > 1 && text.starts_with('0')) || !text.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        text.parse().ok()
    }
    let mut rest = source.trim().strip_prefix('{')?;
    let mut rows = [("", 0, 0); 5];
    for index in 0..rows.len() {
        if index != 0 {
            rest = rest.trim_start().strip_prefix(',')?;
        }
        let (key, fields) = rest.trim_start().strip_prefix('"')?.split_once('"')?;
        let slug = key.strip_prefix("oteryn:creature.")?;
        if slug.is_empty()
            || !slug.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
            || rows[..index].iter().any(|row| row.0 == key)
        {
            return None;
        }
        let (pair, next) = fields
            .trim_start()
            .strip_prefix(':')?
            .trim_start()
            .strip_prefix('[')?
            .split_once(']')?;
        let (ppm, bonus) = pair.split_once(',')?;
        let chance = decimal(ppm)?;
        let bonus = decimal(bonus)?;
        if !(1..=1_000_000).contains(&chance) || bonus > 10_000 {
            return None;
        }
        rows[index] = (key, chance, bonus);
        rest = next;
    }
    (rest.trim() == "}").then_some(rows)
}

#[allow(clippy::expect_used)]
static OVERRIDES: std::sync::LazyLock<[Override; 5]> = std::sync::LazyLock::new(|| {
    overrides(include_str!(
        "../../../../content/combat/critical-overrides.json"
    ))
    .expect("invalid source critical overrides")
});

#[test]
fn loads_critical_overrides() {
    assert_eq!(OVERRIDES.iter().filter(|row| row.2 > 0).count(), 1);
}

impl SourceCriticalBaseline {
    /// Native source profiles must originate from the current owning artifact loader. Closed
    /// keys/chances qualify source overrides; a zero source chance gets the Global 1%
    /// default only for auto-attacks. Spell/callback source defaults remain unchanged.
    #[allow(
        clippy::result_unit_err,
        reason = "mechanical crate extraction preserves the existing unit-error API"
    )]
    pub fn qualify(key: &str, chance_ppm: u32, auto_attack: bool) -> Result<Option<Self>, ()> {
        if chance_ppm == 0 {
            return Ok(auto_attack.then_some(Self {
                chance_ppm: 10_000,
                bonus_basis_points: 0,
            }));
        }
        let &(_, _, bonus_basis_points) = OVERRIDES
            .iter()
            .find(|&&(creature, expected, _)| creature == key && chance_ppm == expected)
            .ok_or(())?;
        // A spell-only bonus leaves ordinary auto attacks at the global floor.
        if auto_attack && bonus_basis_points != 0 {
            return Ok(Some(Self {
                chance_ppm: 10_000,
                bonus_basis_points: 0,
            }));
        }
        Ok(Some(Self {
            chance_ppm,
            bonus_basis_points,
        }))
    }
    pub fn fingerprint_parts(self) -> (u32, &'static str) {
        (self.chance_ppm, self.qualification())
    }
    fn qualification(self) -> &'static str {
        if self.bonus_basis_points == 0 {
            CRITICAL_BASELINE_QUALIFICATION
        } else {
            "Oteryn.ARENA1.ScissorionPoisonCritical"
        }
    }
    /// Distinct deterministic decision-purpose keyed by the ORIGINAL owner-issued cast/swing
    /// occurrence. Native memoized outcomes suppress replay; no extra attack/target occurrence.
    /// Source uniform_random(1,10000)<=chance*100: exact source chance granularity retained.
    #[allow(
        clippy::result_unit_err,
        reason = "mechanical crate extraction preserves the existing unit-error API"
    )]
    pub fn draw(
        self,
        root: &GameplayDecisionRoot,
        occurrence: DecisionOccurrenceId,
        index: u64,
    ) -> Result<SourceCriticalEvent, ()> {
        let draw = deterministic_decision_u64(root, occurrence, "source_critical_draw", index)
            .map_err(|_| ())?;
        Ok(SourceCriticalEvent {
            critical: draw % 10_000 < u64::from(self.chance_ppm / 100),
            bonus_basis_points: self.bonus_basis_points,
            qualification: self.qualification(),
        })
    }
}
#[allow(clippy::expect_used)]
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn source_default_is_closed_and_deterministic_without_invented_damage_bonus() {
        let policy =
            SourceCriticalBaseline::qualify("oteryn:creature.doctor_marrow", 100_000, false)
                .expect("qualified fixture")
                .expect("qualified fixture");
        assert!(
            SourceCriticalBaseline::qualify("oteryn:creature.doctor_marrow", 500_000, false)
                .is_err()
        );
        assert!(SourceCriticalBaseline::qualify("oteryn:creature.cat", 100_000, false).is_err());
        assert_eq!(
            SourceCriticalBaseline::qualify("oteryn:creature.cat", 0, false)
                .expect("qualified fixture"),
            None
        );
        let root = GameplayDecisionRoot::from_bytes([1; 32]);
        let mut passed = 0;
        for sequence in 1u64..=1000 {
            let mut bytes = [0; 16];
            bytes[..8].copy_from_slice(&sequence.to_be_bytes());
            let id = DecisionOccurrenceId::from_bytes(bytes);
            let first = policy.draw(&root, id, 0).expect("qualified fixture");
            assert_eq!(first, policy.draw(&root, id, 0).expect("qualified fixture"));
            assert_eq!(first.bonus_basis_points, 0);
            assert_eq!(first.qualification, CRITICAL_BASELINE_QUALIFICATION);
            passed += usize::from(first.critical);
        }
        assert!((50..150).contains(&passed));
    }

    #[test]
    fn global_monster_auto_attack_has_one_percent_without_changing_source_overrides() {
        let base = SourceCriticalBaseline::qualify("oteryn:creature.cat", 0, true)
            .expect("global default")
            .expect("auto attack baseline");
        assert_eq!(base.fingerprint_parts().0, 10_000);
        let special = SourceCriticalBaseline::qualify("oteryn:creature.mitmah_scout", 30_000, true)
            .expect("source override")
            .expect("source critical");
        assert_eq!(special.fingerprint_parts().0, 30_000);
        let root = GameplayDecisionRoot::from_bytes([1; 32]);
        let mut hits = 0;
        for sequence in 1u64..=10_000 {
            let mut bytes = [0; 16];
            bytes[..8].copy_from_slice(&sequence.to_be_bytes());
            let id = DecisionOccurrenceId::from_bytes(bytes);
            let event = base.draw(&root, id, 0).expect("deterministic draw");
            assert_eq!(event, base.draw(&root, id, 0).expect("replay"));
            assert_eq!(event.bonus_basis_points, 0);
            hits += usize::from(event.critical);
        }
        assert!((50..150).contains(&hits));
    }

    #[test]
    fn scissorion_poison_critical_reaches_the_wave_zero_cap() {
        let policy = SourceCriticalBaseline::qualify("oteryn:creature.scissorion", 100_000, false)
            .expect("qualified fixture")
            .expect("poison critical policy");
        let root = GameplayDecisionRoot::from_bytes([1; 32]);
        let mut damage = std::collections::BTreeSet::new();
        for sequence in 1u64..=100 {
            let mut bytes = [0; 16];
            bytes[..8].copy_from_slice(&sequence.to_be_bytes());
            let event = policy
                .draw(&root, DecisionOccurrenceId::from_bytes(bytes), 0)
                .expect("poison critical decision");
            damage.insert(event.apply_damage(176));
        }
        assert_eq!(damage, [176, 220].into());
    }
}
