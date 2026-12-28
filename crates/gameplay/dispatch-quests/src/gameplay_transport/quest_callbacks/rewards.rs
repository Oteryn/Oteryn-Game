//! Deliver an earned shrine item through the existing once-claim MINT owner.

use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::reward_claim_mint::{
    RewardClaimMintError, RewardClaimMintRequest, RewardClaimRefusal,
};
use crate::foundation::{CommandId, CommandRef, ExactActorRef};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::gameplay_transport::quest_callbacks::refusal::refused;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::UseCommand;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::{
    NativeItemWeights, pinned_index,
};
use oteryn_gameplay_items::item_ref_admission::generation_item_facts;
use oteryn_gameplay_quests::quest::world_callbacks::Callback;
use oteryn_protocol_oteryn::world_object::UseDisposition;

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    pub async fn deliver_monk_reward(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        callback: &Callback,
        fence: CurrentCharacterGameplayFence,
    ) -> Option<UseDisposition> {
        callback.monk_reward.as_ref()?.item_source_id?;
        let pending = match self
            .root
            .pending_monk_reward(self.character, fence.character_id, &callback.key)
            .await
        {
            Ok(Some(pending)) => pending,
            Ok(None) => return None,
            Err(_) => return Some(refused()),
        };
        let native = self.active_generation?.native_gameplay()?;
        let item = {
            let runtime = self.runtime.lock().await;
            let states = self.states.spell_states.lock().await;
            if !runtime
                .player_control_facts(actor, command.game_session_id)
                .is_ok_and(|facts| facts.control_loss.is_none())
                || states.is_dead(actor)
                || !states.spell_idle(&runtime, actor, command.game_session_id)
                || !self
                    .states
                    .player_trades
                    .physical(command.game_session_id, None)
            {
                return Some(refused());
            }
            let index = pinned_index(&runtime, self.active_generation)?;
            let key = format!("oteryn:item.tibia.i{}", pending.item_source_id);
            let revision = index.revision(&key)?;
            generation_item_facts(
                native,
                &TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: key,
                    revision_ref: revision.into(),
                },
            )
            .ok()?
        };
        let bag = match self
            .root
            .read_character_backpack(self.character, fence.character_id)
            .await
        {
            Ok(Some(bag)) => bag,
            Ok(None) => return Some(UseDisposition::NoRoom),
            Err(_) => return Some(refused()),
        };
        let backpack = generation_item_facts(native, &bag.backpack.definition).ok()?;
        let id = CommandId::new(command.command_id).ok()?;
        let request = RewardClaimMintRequest {
            cooldown_hours: None,
            backpack_outputs: false,
            additional_items: Vec::new(),
            command: CommandRef::new(command.game_session_id, id),
            claim: TypedDefinitionRef {
                family: "RewardClaim".into(),
                production_key: pending.claim_key,
                revision_ref: "monk-pilgrimage-r1".into(),
            },
            source_placement: callback.key.clone(),
            item,
            quantity: 1,
            contents: Vec::new(),
            root_text: None,
            root_fluid_subtype: None,
            root_charges_remaining: None,
            backpack,
            // The entitlement retains the earning generation as evidence. Delivery
            // resolves the exact stable Item identity in the current pinned generation,
            // so a later deployment cannot strand a previously full backpack.
            content_revision: format!(
                "sha256:{}",
                native
                    .source_digest()
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect::<String>()
            ),
            ruleset_revision: crate::interaction_chest_use::entry_chest::RULESET_REVISION.into(),
            sim_revision: crate::interaction_chest_use::entry_chest::SIM_REVISION.into(),
            achievement: None,
            quest_transition: None,
            key_number: None,
        };
        Some(
            match self
                .root
                .claim_pending_monk_reward(
                    self.character,
                    self.holder,
                    fence.item_fence(),
                    &callback.key,
                    request,
                    &NativeItemWeights(native).for_admission(&self.0),
                )
                .await
            {
                Ok(_) => {
                    self.states.loop_ground.invalidate();
                    UseDisposition::Committed
                }
                Err(RewardClaimMintError::Refused(
                    RewardClaimRefusal::MainBackpackFull
                    | RewardClaimRefusal::CarryingCapacity
                    | RewardClaimRefusal::NoMainBackpack,
                )) => UseDisposition::NoRoom,
                Err(_) => refused(),
            },
        )
    }
}
