//! Read-only spell modifiers from the same owners used by a current cast.
use crate::gameplay_transport::ComposedFreshAdmission;
#[cfg(test)]
use oteryn_gameplay_content::content::item_spell_augments::{
    ItemSpellAugment, ItemSpellAugmentKind as K,
};
#[cfg(test)]
use oteryn_gameplay_dispatch_combat::gameplay_transport::attack::cyclopedia::augments::{
    Capture, gem,
};
#[cfg(test)]
use oteryn_protocol_oteryn::cyclopedia_character::offence::{Effect, SourceKind};
impl ComposedFreshAdmission<'_, '_, '_> {}
#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "cyclopedia_augments_tests.rs"]
mod tests;
