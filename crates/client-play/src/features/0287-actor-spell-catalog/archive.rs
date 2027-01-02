//! Archive bindings retain a display identity, never a cast index from an old session.
use crate::play::{
    PlayLink,
    mailbox::{SharedMailbox, lock},
};
use oteryn_client_runtime::spell_catalog::SpellCatalogEntry;
use serde::{Deserialize, Serialize};
use std::num::NonZeroU32;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArchivedSpell {
    name: String,
    words: String,
    rune_item: Option<u32>,
}
impl ArchivedSpell {
    fn matches(&self, spell: &SpellCatalogEntry) -> bool {
        if self.words != spell.words || self.rune_item != spell.rune_item {
            return false;
        }
        display_name_matches(&self.name, &spell.name, spell.rune_item)
    }
    fn valid(&self) -> bool {
        !self.name.is_empty()
            && self.name.len() <= 128
            && self.words.len() <= 128
            && !self
                .name
                .chars()
                .chain(self.words.chars())
                .any(char::is_control)
            && self.rune_item.is_none_or(|item| item > 0 && item < 1 << 28)
    }
}
fn display_name_matches(saved: &str, current: &str, rune_item: Option<u32>) -> bool {
    let Some(item) = rune_item else {
        return saved == current;
    };
    for (expected, legacy, canonical) in [
        (3149, "energybomb rune", "Energy Bomb Rune"),
        (3153, "antidote rune", "Cure Poison Rune"),
        (3192, "firebomb rune", "Fire Bomb Rune"),
        (3197, "desintegrate rune", "Disintegrate Rune"),
    ] {
        if saved.eq_ignore_ascii_case(legacy) || saved.eq_ignore_ascii_case(canonical) {
            return item == expected
                && (current.eq_ignore_ascii_case(legacy)
                    || current.eq_ignore_ascii_case(canonical));
        }
    }
    saved.eq_ignore_ascii_case(current)
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "spell", deny_unknown_fields)]
pub enum ArchiveSlot {
    /// Existing manual assignments remain available until this slot is managed by the archive.
    #[default]
    Unmanaged,
    Empty,
    Spell(ArchivedSpell),
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArchiveBindings {
    #[serde(deserialize_with = "read_slots", serialize_with = "write_slots")]
    pub slots: Box<[ArchiveSlot]>,
}
fn write_slots<S: serde::Serializer>(
    slots: &[ArchiveSlot],
    serializer: S,
) -> Result<S::Ok, S::Error> {
    slots.serialize(serializer)
}
fn read_slots<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Box<[ArchiveSlot]>, D::Error> {
    let mut slots = Vec::<ArchiveSlot>::deserialize(deserializer)?;
    if slots.len() > oteryn_client_runtime::spell::ACTION_BAR_SLOTS {
        return Err(serde::de::Error::custom("Too many action slots"));
    }
    slots.resize_with(
        oteryn_client_runtime::spell::ACTION_BAR_SLOTS,
        ArchiveSlot::default,
    );
    Ok(slots.into_boxed_slice())
}
impl Default for ArchiveBindings {
    fn default() -> Self {
        Self {
            slots: vec![ArchiveSlot::default(); oteryn_client_runtime::spell::ACTION_BAR_SLOTS]
                .into_boxed_slice(),
        }
    }
}
impl ArchiveBindings {
    /// Target-option actions persist name/words only. Resolve their existing identity
    /// conservatively against the current catalogue, before checking availability.
    pub(in crate::play) fn matching_spell<'a>(
        name: &str,
        words: &str,
        entries: &'a [SpellCatalogEntry],
    ) -> Option<&'a SpellCatalogEntry> {
        let mut matching = entries.iter().filter(|spell| {
            words == spell.words && display_name_matches(name, &spell.name, spell.rune_item)
        });
        let found = matching.next();
        if matching.next().is_some() {
            None
        } else {
            found
        }
    }
    pub fn valid(&self) -> bool {
        self.slots.len() == oteryn_client_runtime::spell::ACTION_BAR_SLOTS
            && self.slots.iter().all(|slot| match slot {
                ArchiveSlot::Spell(spell) => spell.valid(),
                _ => true,
            })
    }
    pub fn labels(&self) -> Vec<String> {
        self.slots
            .iter()
            .enumerate()
            .map(|(i, slot)| {
                format!(
                    "Slot {}: {}",
                    i + 1,
                    match slot {
                        ArchiveSlot::Spell(spell) => spell.name.as_str(),
                        ArchiveSlot::Empty => "Empty",
                        ArchiveSlot::Unmanaged => "Manual binding",
                    }
                )
            })
            .collect()
    }
}
pub(super) fn assign(mailbox: &SharedMailbox, row: usize, slot: usize) -> bool {
    let mut mailbox = lock(mailbox);
    let state = &mut mailbox.spellbook_details;
    if !state.selected
        || state.pending.is_some()
        || state.confirmed_filter.as_ref() != Some(&state.filter)
    {
        return false;
    }
    let Some(entry) = state.page.as_ref().and_then(|page| page.entries.get(row)) else {
        return false;
    };
    let Some(target) = state.archive.slots.get_mut(slot) else {
        return false;
    };
    *target = ArchiveSlot::Spell(ArchivedSpell {
        name: entry.spell.name.clone(),
        words: entry.spell.words.clone(),
        rune_item: entry.spell.rune_item,
    });
    state.archive_edit = crate::play::feature_0017_attack::view::next_edit();
    state.feedback = format!(
        "Assigned {} to slot {}. Unavailable spells stay inactive until the live catalog contains them.",
        entry.spell.name,
        slot + 1
    );
    crate::play::feature_local_spell_action_bar::view::clear_extra(&mut mailbox, slot);
    true
}
pub(super) fn clear(mailbox: &SharedMailbox, slot: usize) -> bool {
    let mut mailbox = lock(mailbox);
    let state = &mut mailbox.spellbook_details;
    let Some(target) = state.archive.slots.get_mut(slot) else {
        return false;
    };
    *target = ArchiveSlot::Empty;
    state.archive_edit = crate::play::feature_0017_attack::view::next_edit();
    state.feedback = format!("Cleared slot {}", slot + 1);
    crate::play::feature_local_spell_action_bar::view::clear_extra(&mut mailbox, slot);
    true
}
impl PlayLink {
    pub fn archive_assign(&self, row: usize, slot: usize) -> bool {
        assign(&self.mailbox, row, slot)
    }
    pub fn archive_clear(&self, slot: usize) -> bool {
        clear(&self.mailbox, slot)
    }
    /// Whether the session already has these saved bindings, so that nothing is copied.
    pub(in crate::play) fn has_archive_bindings(
        &self,
        bindings: &ArchiveBindings,
        edit: u64,
    ) -> bool {
        let mut mailbox = lock(&self.mailbox);
        let state = &mailbox.spellbook_details;
        if state.archive_edit != edit || state.archive != *bindings {
            return false;
        }
        resolve(&mut mailbox);
        true
    }
    pub fn sync_archive_bindings(&self, bindings: &mut ArchiveBindings, edit: u64) -> Option<u64> {
        let mut mailbox = lock(&self.mailbox);
        let state = &mut mailbox.spellbook_details;
        let result = if state.archive_edit > edit {
            *bindings = state.archive.clone();
            Some(state.archive_edit)
        } else {
            let previous = state.archive.clone();
            state.archive = bindings.clone();
            for (slot, (old, new)) in previous.slots.iter().zip(&bindings.slots).enumerate() {
                if !matches!(old, ArchiveSlot::Unmanaged) && matches!(new, ArchiveSlot::Unmanaged) {
                    let default = (slot < 4)
                        .then_some(slot as u32 + 1)
                        .and_then(NonZeroU32::new);
                    mailbox.spell_bar.bar.bind(slot, default);
                }
            }
            mailbox.spellbook_details.archive_edit = edit;
            None
        };
        resolve(&mut mailbox);
        result
    }
}

pub(in crate::play) fn resolve(mailbox: &mut crate::play::mailbox::Mailbox) {
    for (slot, binding) in mailbox.spellbook_details.archive.slots.iter().enumerate() {
        let spell = match binding {
            ArchiveSlot::Unmanaged => continue,
            ArchiveSlot::Empty => None,
            ArchiveSlot::Spell(identity) => {
                let mut matching = mailbox
                    .spell_catalog
                    .catalog
                    .entries()
                    .iter()
                    .filter(|spell| identity.matches(spell));
                let found = matching.next();
                if matching.next().is_some() {
                    None
                } else {
                    found.and_then(|spell| NonZeroU32::new(spell.cast_index))
                }
            }
        };
        mailbox.spell_bar.bar.bind(slot, spell);
    }
}

pub(in crate::play) fn manual(mailbox: &mut crate::play::mailbox::Mailbox) {
    if mailbox.spellbook_details.archive != ArchiveBindings::default() {
        mailbox.spellbook_details.archive = ArchiveBindings::default();
        mailbox.spellbook_details.archive_edit =
            crate::play::feature_0017_attack::view::next_edit();
    }
}

/// A slot about to move must carry its spell identity: an unmanaged one holds only the live
/// session's cast index, which is not saved. An index the catalog cannot name stays unmanaged.
pub(in crate::play) fn manage(mailbox: &mut crate::play::mailbox::Mailbox, slot: usize) {
    if !matches!(
        mailbox.spellbook_details.archive.slots.get(slot),
        Some(ArchiveSlot::Unmanaged)
    ) {
        return;
    }
    let index = u32::try_from(slot + 1)
        .ok()
        .and_then(NonZeroU32::new)
        .and_then(|slot| mailbox.spell_bar.bar.spell(slot));
    let binding = match index {
        None => ArchiveSlot::Empty,
        Some(index) => {
            let Some(spell) = mailbox
                .spell_catalog
                .catalog
                .entries()
                .iter()
                .find(|entry| entry.cast_index == index.get())
            else {
                return;
            };
            ArchiveSlot::Spell(ArchivedSpell {
                name: spell.name.clone(),
                words: spell.words.clone(),
                rune_item: spell.rune_item,
            })
        }
    };
    mailbox.spellbook_details.archive.slots[slot] = binding;
}

/// Store display identity from the current session catalog, never a stale numeric index.
pub(in crate::play) fn assign_cast_index(
    mailbox: &mut crate::play::mailbox::Mailbox,
    slot: usize,
    index: Option<u32>,
) -> bool {
    use crate::play::{
        BarAction, SpellAim,
        feature_local_spell_action_bar::view::{clear_extra, set_extra},
    };
    let Some(target) = mailbox.spellbook_details.archive.slots.get_mut(slot) else {
        return false;
    };
    let (binding, preserve_aim, facing) = match index {
        None => (ArchiveSlot::Empty, false, None),
        Some(index) => {
            let Some(spell) = mailbox
                .spell_catalog
                .catalog
                .entries()
                .iter()
                .find(|entry| entry.cast_index == index)
            else {
                return false;
            };
            let extra = mailbox.bar_actions.saved.0.get(&slot);
            let preserve_aim = matches!(
                extra,
                Some(BarAction::Spell { name, words, .. })
                    if words == &spell.words && display_name_matches(name, &spell.name, spell.rune_item)
            );
            let existing =
                extra.is_none() && matches!(target, ArchiveSlot::Spell(old) if old.matches(spell));
            // The server supplies this classification only with spell aim mode selected.
            let facing =
                (spell.needs_direction == Some(true) && !existing && !preserve_aim).then(|| {
                    BarAction::Spell {
                        name: spell.name.clone(),
                        words: spell.words.clone(),
                        aim: SpellAim::Facing,
                    }
                });
            let identity = ArchivedSpell {
                name: spell.name.clone(),
                words: spell.words.clone(),
                rune_item: spell.rune_item,
            };
            (ArchiveSlot::Spell(identity), preserve_aim, facing)
        }
    };
    *target = binding;
    mailbox.spellbook_details.archive_edit = crate::play::feature_0017_attack::view::next_edit();
    if !preserve_aim && !facing.is_some_and(|action| set_extra(mailbox, slot, action)) {
        clear_extra(mailbox, slot);
    }
    resolve(mailbox);
    true
}
