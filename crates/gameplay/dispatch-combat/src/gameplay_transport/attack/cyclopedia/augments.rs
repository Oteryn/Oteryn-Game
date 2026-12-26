//! Read-only spell modifiers from the same owners used by a current cast.

use oteryn_gameplay_content::content::item_spell_augments::{
    ItemSpellAugment, ItemSpellAugmentKind as K,
};
use oteryn_protocol_oteryn::cyclopedia_character::offence::{
    Augment, Effect, MAX_ROWS, MAX_SOURCES, Snapshot, Source, SourceKind,
};
use std::collections::BTreeMap;

#[derive(Default)]
pub struct Capture {
    pub data: Snapshot,
    pub rows: BTreeMap<(u8, String, Effect), i64>,
}

impl Capture {
    #[allow(clippy::result_unit_err)]
    pub fn add(
        &mut self,
        kind: SourceKind,
        slot: u8,
        key: &str,
        spell: &str,
        effect: Effect,
        value: i64,
    ) -> Result<(), ()> {
        if value == 0 {
            return Ok(());
        }
        if value < 0 {
            return Err(());
        }
        let source = Source {
            kind,
            slot,
            key: key.into(),
        };
        let index = if let Some(i) = self.data.sources.iter().position(|s| s == &source) {
            i
        } else {
            if self.data.sources.len() >= MAX_SOURCES {
                return Err(());
            }
            self.data.sources.push(source);
            self.data.sources.len() - 1
        };
        let entry = self
            .rows
            .entry((index as u8, spell.into(), effect))
            .or_default();
        *entry = entry.checked_add(value).ok_or(())?;
        if self.rows.len() > MAX_ROWS {
            return Err(());
        }
        Ok(())
    }
    #[allow(clippy::result_unit_err)]
    pub fn native(
        &mut self,
        kind: SourceKind,
        slot: u8,
        key: &str,
        spell: &str,
        a: &ItemSpellAugment,
    ) -> Result<(), ()> {
        let effect = match a.kind {
            K::BaseDamage => Effect::BaseDamage,
            K::BaseHealing => Effect::BaseHealing,
            K::CriticalHitChance => Effect::CriticalChance,
            K::CriticalExtraDamage => Effect::CriticalDamage,
            K::ManaLeech => Effect::ManaLeech,
            K::LifeLeech => Effect::LifeLeech,
            K::Cooldown => Effect::Cooldown,
        };
        self.add(kind, slot, key, spell, effect, i64::from(a.value))
    }
    #[allow(clippy::result_unit_err)]
    pub fn finish(mut self) -> Result<Snapshot, ()> {
        self.data.rows = self
            .rows
            .into_iter()
            .map(|((source, spell, effect), value)| Augment {
                source,
                spell,
                effect,
                value,
            })
            .collect();
        self.data.encode().map_err(|_| ())?;
        Ok(self.data)
    }
}

// These conversions are the exact quantization the magnitude/cooldown owners consume.
#[allow(clippy::result_unit_err)]
pub fn gem(kind: &str, value: i64) -> Result<Option<(Effect, i64)>, ()> {
    let (effect, value) = match kind {
        "base_damage_bonus" => (Effect::BaseDamage, value / 10),
        "base_healing_bonus" => (
            Effect::BaseHealing,
            (value / 1000).checked_mul(100).ok_or(())?,
        ),
        "critical_extra_damage" => (Effect::CriticalDamage, value / 10),
        "cooldown_reduction" => (Effect::Cooldown, value),
        _ => return Ok(None),
    };
    if value < 0 {
        return Err(());
    }
    Ok(Some((effect, value)))
}
