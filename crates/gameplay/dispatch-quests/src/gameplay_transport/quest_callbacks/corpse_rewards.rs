//! Plain corpse USE bindings and admission for personal quest materials.

use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::reward_claim_mint::corpse_use::CorpseUseSource;
use crate::durability::reward_claim_mint::{
    RewardClaimMintError, RewardClaimMintOutcome, RewardClaimMintRequest,
};
use crate::foundation::{CommandId, CommandRef, ExactActorRef};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::gameplay_transport::quest_callbacks::hex;
use crate::interaction_chest_use::{ChestUseError, chest_use_disposition, entry_chest};
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{UseCommand, UseOutcome};
use oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::{
    NativeItemWeights, pinned_index,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::item_view::ItemKey;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::matches;
use oteryn_gameplay_items::item_ref_admission::generation_item_facts;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use std::sync::OnceLock;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CorpseReward {
    pub creature: String,
    pub claim: String,
    pub item: String,
    pub message: String,
}

pub fn corpse_reward(key: &str) -> Option<&'static CorpseReward> {
    static REWARDS: OnceLock<Option<std::collections::BTreeMap<String, CorpseReward>>> =
        OnceLock::new();
    REWARDS
        .get_or_init(|| {
            serde_json::from_str(include_str!(
                "../../../../../../content/quests/fathers-burden-corpse-rewards.json"
            ))
            .ok()
        })
        .as_ref()?
        .get(key)
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    #[allow(clippy::result_unit_err)]
    pub async fn use_quest_corpse_reward(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        target: ItemKey,
    ) -> Result<Option<UseOutcome>, ()> {
        let (Some(fence), Some(native)) = (
            command.item_fence,
            self.active_generation.and_then(|g| g.native_gameplay()),
        ) else {
            return Ok(None);
        };
        let (item_id, definition, corpse_position) = match target {
            ItemKey::Instance(item) => {
                let Some((definition, position)) = self
                    .root
                    .read_plain_corpse_use_source(self.character, fence, item)
                    .await
                    .map_err(|_| ())?
                else {
                    return Ok(None);
                };
                (item, definition, position)
            }
            ItemKey::Entity(identity) => {
                let Some(corpse) = self.runtime.lock().await.bound_corpse(identity) else {
                    return Ok(None);
                };
                let definition = TypedDefinitionRef {
                    family: corpse.item.family,
                    production_key: corpse.item.production_key,
                    revision_ref: corpse.item.revision_ref,
                };
                (corpse.item.item_instance_id, definition, corpse.position)
            }
            _ => return Ok(None),
        };
        let Some(reward) = corpse_reward(&definition.production_key) else {
            return Ok(None);
        };
        // The reward is proven by the rows of the corpse. While their save is slow the use is tried
        // again inside its command time.
        if !self.states.corpse_is_stored(item_id).await {
            oteryn_gameplay_dispatch_core::gameplay_transport::command_write::park_unsaved_corpse();
            return Ok(Some(self.host.outcome(UseDisposition::Rejected)));
        }
        let Some(permit) = self.host.optional_spell_lane_permit().await else {
            return Ok(Some(self.host.outcome(UseDisposition::Rejected)));
        };
        permit.check_scope(fence.runtime_scope).map_err(|_| ())?;
        let position = {
            let runtime = self.runtime.lock().await;
            let states = self.states.spell_states.lock().await;
            if matches!(target, ItemKey::Entity(identity)
            if !runtime.bound_corpse(identity).is_some_and(|corpse| {
                corpse.item.item_instance_id == item_id && corpse.position == corpse_position
                    && corpse.item.production_key == definition.production_key
                    && corpse.item.revision_ref == definition.revision_ref
            })) || !runtime
                .bound_attacker_lease(actor, command.game_session_id)
                .is_ok_and(|lease| {
                    lease.character_id().as_bytes() == fence.character_id.as_bytes()
                        && lease.generation() == fence.character_lease_generation
                })
                || pinned_index(&runtime, self.active_generation).is_none()
                || !runtime
                    .player_control_facts(actor, command.game_session_id)
                    .is_ok_and(|facts| facts.control_loss.is_none())
                || states.is_dead(actor)
                || !states.spell_idle(&runtime, actor, command.game_session_id)
            {
                return Ok(Some(self.host.outcome(UseDisposition::Rejected)));
            }
            let position = runtime
                .read_actor_position(actor)
                .map_err(|_| ())?
                .position();
            if position.floor != corpse_position.floor
                || position.x.abs_diff(corpse_position.x) > 1
                || position.y.abs_diff(corpse_position.y) > 1
            {
                return Ok(Some(self.host.outcome(UseDisposition::TooFar)));
            }
            position
        };

        let Some(bag) = self
            .root
            .read_character_backpack(self.character, fence.character_id)
            .await
            .map_err(|_| ())?
        else {
            return Ok(Some(self.host.outcome(UseDisposition::Rejected)));
        };
        let item = generation_item_facts(
            native,
            &TypedDefinitionRef {
                family: "Item".into(),
                production_key: reward.item.clone(),
                revision_ref: "definition-r1".into(),
            },
        )
        .map_err(|_| ())?;
        let backpack = generation_item_facts(native, &bag.backpack.definition).map_err(|_| ())?;
        let id = CommandId::new(command.command_id).map_err(|_| ())?;
        let request = RewardClaimMintRequest {
            command: CommandRef::new(command.game_session_id, id),
            claim: TypedDefinitionRef {
                family: "RewardClaim".into(),
                production_key: reward.claim.clone(),
                revision_ref: "oteryn:corpse-use.v1".into(),
            },
            source_placement: format!("oteryn:corpse/{}", hex(&item_id)),
            item,
            quantity: 1,
            contents: Vec::new(),
            backpack_outputs: false,
            additional_items: Vec::new(),
            root_text: None,
            root_fluid_subtype: None,
            root_charges_remaining: None,
            backpack,
            content_revision: format!("sha256:{}", hex(&native.source_digest())),
            ruleset_revision: entry_chest::RULESET_REVISION.into(),
            sim_revision: entry_chest::SIM_REVISION.into(),
            achievement: None,
            quest_transition: None,
            key_number: None,
            cooldown_hours: None,
        };
        let weights = NativeItemWeights(native).with_wheel(self.premium_coordinator);
        match self
            .root
            .claim_corpse_use_reward(
                self.character,
                self.holder,
                fence,
                CorpseUseSource {
                    item: item_id,
                    definition: &definition,
                    creature: &reward.creature,
                    actor_position: position,
                },
                request,
                &weights,
            )
            .await
        {
            Ok(mint) => {
                if matches!(mint, RewardClaimMintOutcome::Committed(_)) {
                    self.states
                        .chat
                        .push_quest_feedback(command.game_session_id, &reward.message);
                }
                Ok(Some(UseOutcome {
                    reward_granted: Some(self.host.reward_occurrence(mint)),
                    ..self.host.outcome(UseDisposition::Committed)
                }))
            }
            Err(
                error
                @ (RewardClaimMintError::Refused(_) | RewardClaimMintError::AuthorityRejected),
            ) => Ok(Some(
                self.host
                    .outcome(chest_use_disposition(&ChestUseError::Mint(error))),
            )),
            Err(_) => Err(()),
        }
    }
}
