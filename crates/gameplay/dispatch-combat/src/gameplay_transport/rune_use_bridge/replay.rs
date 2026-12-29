//! Legacy USE replay binding composed with the existing native retained-batch owner.

use crate::foundation::{CharacterId, CommandRef, ExactActorRef};
use crate::gameplay_transport::actor_spell::native_combat_cast::{
    NativeCastDispatch, replay_with_rune,
};
use crate::gameplay_transport::host::{CombatHost, CombatOwner};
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

/// [`bind_batch`] for the rune families that prepare their own batch. A later pass of the same USE
/// finds its result only by this binding.
pub fn bind_original_use(
    batch: &mut crate::spell::combat_batch::OwnerCombatBatch,
    legacy: Option<&LegacyRuneUse>,
    rune: Option<&oteryn_protocol_oteryn::actor_spell_item_v2::ItemSpellCastIntent>,
) -> Result<(), SpellCastDisposition> {
    match (legacy, rune) {
        (Some(legacy), Some(rune)) => bind_batch(batch, legacy, rune),
        _ => Ok(()),
    }
}

impl<H: CombatHost> CombatOwner<'_, '_, '_, '_, H> {
    /// Use the native retained batch before resolving a new source revision or handle.
    pub async fn replay_legacy_rune(
        &self,
        actor: ExactActorRef,
        command: oteryn_gameplay_dispatch_core::gameplay_transport::connection::UseCommand,
        original: &oteryn_protocol_oteryn::world_object::UseIntent,
    ) -> NativeCastDispatch {
        use oteryn_protocol_oteryn::actor_spell_item_v2::decode_item_spell_cast_intent;
        let _lane = match self.spell_lane_permit().await {
            Ok(lane) => lane,
            Err(error) => {
                return self
                    .settle_unreached_rune(
                        "rune_replay",
                        &error.into(),
                        actor,
                        command.game_session_id,
                        command.command_id,
                    )
                    .await;
            }
        };
        let Some(fence) = command.item_fence else {
            return NativeCastDispatch::Outcome(
                oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::SpellCastOutcome::rejected(),
            );
        };
        let Ok(character) = CharacterId::decode(fence.character_id.as_bytes()) else {
            return NativeCastDispatch::Outcome(
                oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::SpellCastOutcome::rejected(),
            );
        };
        let Ok(id) = crate::foundation::CommandId::new(command.command_id) else {
            return NativeCastDispatch::Outcome(
                oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::SpellCastOutcome::rejected(),
            );
        };
        let command_ref = CommandRef::new(command.game_session_id, id);
        let mut runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        let rejected = || {
            NativeCastDispatch::Outcome(oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::SpellCastOutcome::rejected())
        };
        if runtime
            .player_control_facts(actor, command.game_session_id)
            .is_err()
        {
            return rejected();
        }
        let batch = match runtime.retained_spell_batch(
            actor,
            character,
            fence.character_lease_generation,
            command_ref,
        ) {
            Ok(Some(batch)) => batch,
            Ok(None) => return NativeCastDispatch::NotApplicable,
            Err(_) => return rejected(),
        };
        let Ok(saved) = serde_json::from_slice::<Value>(&batch.binding) else {
            return rejected();
        };
        let Ok(bytes) = serde_json::from_value::<Vec<u8>>(saved["legacy_rune_cast"].clone()) else {
            return rejected();
        };
        let Ok(rune) = decode_item_spell_cast_intent(&bytes) else {
            return rejected();
        };
        let legacy = LegacyRuneUse {
            original: original.clone(),
            creature: None,
            fence,
        };
        match replay_with_rune(
            &mut runtime,
            &mut states,
            actor,
            character,
            fence.character_lease_generation,
            command_ref,
            &rune.intent,
            Some(&rune),
            Some(&legacy),
            None,
            &mut None,
        ) {
            Ok(Some(receipt)) => {
                self.host
                    .record_spell_kills(&mut runtime, &states, &[&receipt])
                    .await;
                NativeCastDispatch::Outcome(oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::SpellCastOutcome {
                    refusal_detail: None,
                    disposition: SpellCastDisposition::Cast,
                    vitals: crate::gameplay_transport::actor_spell::observe_vitals(
                        &runtime,
                        &states,
                        actor,
                        command.game_session_id,
                    ),
                })
            }
            _ => rejected(),
        }
    }
}
