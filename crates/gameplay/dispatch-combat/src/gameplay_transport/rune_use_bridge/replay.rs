//! Legacy USE replay binding composed with the existing native retained-batch owner.

use oteryn_gameplay_dispatch_core::gameplay_transport::rune_use_bridge::LegacyRuneUse;
use oteryn_protocol_oteryn::actor_spell::SpellCastDisposition;
use serde_json::Value;

/// Bind the decoded USE before the existing presentation owner seals the native batch.
pub fn bind_batch(
    batch: &mut crate::spell::combat_batch::OwnerCombatBatch,
    legacy: &LegacyRuneUse,
    rune: &oteryn_protocol_oteryn::actor_spell_item_v2::ItemSpellCastIntent,
) -> Result<(), SpellCastDisposition> {
    let mut capture: Value =
        serde_json::from_slice(&batch.binding).map_err(|_| SpellCastDisposition::Rejected)?;
    capture["legacy_rune_use"] = serde_json::json!(
        legacy
            .binding()
            .map_err(|_| SpellCastDisposition::Rejected)?
    );
    capture["legacy_rune_cast"] = serde_json::json!(
        oteryn_protocol_oteryn::actor_spell_item_v2::encode_item_spell_cast_intent(rune)
            .map_err(|_| SpellCastDisposition::Rejected)?
    );
    batch.binding = serde_json::to_vec(&capture).map_err(|_| SpellCastDisposition::Rejected)?;
    Ok(())
}
