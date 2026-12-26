//! S-SPELLBOOK: read-only projection of the exact cast book and Character knowledge.

use crate::spell::cast::PlayerSpellState;
use crate::spell::{Carrier, ManaCost, SpellBook};
use oteryn_protocol_oteryn::actor_spell_catalog as wire;
use oteryn_protocol_oteryn::actor_spell_catalog::SpellCatalogEntry;

// Keep source identities intact while displaying the agreed conjuration label.
// A conflicting source alias is conservative even when that alias is inactive.
pub fn display_name<'a>(book: &'a SpellBook, spell: &'a crate::spell::SpellDefinition) -> &'a str {
    let Carrier::Rune { item, .. } = spell.carrier else {
        return &spell.name;
    };
    let mut label = None;
    for creator in &book.spells {
        if !matches!(creator.carrier, Carrier::Instant { .. })
            || !matches!(creator.execution, crate::spell::Execution::Conjure { result, .. } if result == item)
        {
            continue;
        }
        match label {
            Some(previous) if previous != creator.name => return &spell.name,
            None => label = Some(creator.name.as_str()),
            _ => {}
        }
    }
    label
        .filter(|name| name.len() <= wire::MAX_TEXT_BYTES)
        .unwrap_or(&spell.name)
}

pub fn catalog(
    book: &SpellBook,
    state: &PlayerSpellState,
    now_micros: u64,
) -> Option<Vec<SpellCatalogEntry>> {
    catalog_with_visibility(book, state, now_micros, false)
}

pub fn catalog_with_visibility(
    book: &SpellBook,
    state: &PlayerSpellState,
    now_micros: u64,
    include_other_vocations: bool,
) -> Option<Vec<SpellCatalogEntry>> {
    let groups: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../tools/content-schema/spell-authoring/cooldown-groups.json"
    ))
    .ok()?;
    let groups = groups.get("groups")?.as_array()?;
    let facts = state.character_facts();
    let mut entries = Vec::new();
    for (index, spell) in book.spells.iter().enumerate() {
        let learned = state.learned_spells().contains(&spell.key);
        let vocation = spell.vocations.contains(&facts.vocation);
        if book.inactive_aliases.contains(&index)
            || (!include_other_vocations && !vocation && !learned)
        {
            continue;
        }
        let (words, rune_item, magic_level) = match &spell.carrier {
            Carrier::Instant { words, .. } => (words.clone(), None, 0),
            Carrier::Rune {
                item, magic_level, ..
            } => (String::new(), Some(*item), *magic_level),
        };
        let (mana, mana_percent) = match spell.mana {
            ManaCost::Fixed(mana) => (mana, false),
            ManaCost::PercentOfMaximum(mana) => (mana, true),
        };
        let mut cooldown_groups = Vec::new();
        for group in &spell.groups {
            let ordinal = groups.iter().position(|known| {
                known.get("key").and_then(|key| key.as_str()) == Some(&group.key)
            })?;
            cooldown_groups.push(u32::try_from(ordinal + 1).ok()?);
        }
        cooldown_groups.sort_unstable();
        cooldown_groups.dedup();
        entries.push(SpellCatalogEntry {
            cast_index: u32::try_from(index.checked_add(1)?).ok()?,
            name: display_name(book, spell).to_owned(),
            words,
            level: spell.level,
            mana,
            mana_percent,
            soul: spell.soul,
            learned,
            available: (if spell.learning_required {
                learned
            } else {
                vocation
            }) && facts.level >= spell.level
                && facts.magic_level >= magic_level
                && (!spell.premium || state.hunting_premium_current(now_micros)),
            cooldown_groups,
            rune_item,
            needs_direction: if !include_other_vocations && rune_item.is_none() {
                spell
                    .authored
                    .as_ref()
                    .map(|profile| profile.header.targeting.needs_direction)
            } else {
                None
            },
            target_or_direction: (!include_other_vocations).then_some(spell.target_or_direction),
        });
    }
    Some(entries)
}
