//! Plain corpse USE bindings and admission for personal quest materials.
use super::*;
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::reward_claim_mint::{
    RewardClaimMintError, RewardClaimMintOutcome, RewardClaimMintRequest,
    corpse_use::CorpseUseSource,
};
use crate::interaction_chest_use::{ChestUseError, chest_use_disposition, entry_chest};

use super::super::bundle_chest::{outcome, reward_occurrence};
use super::super::item_ref_admission::{NativeItemWeights, generation_item_facts, pinned_index};
use super::super::item_view::ItemKey;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct CorpseReward {
    creature: String,
    claim: String,
    item: String,
    message: String,
}

fn corpse_reward(key: &str) -> Option<&'static CorpseReward> {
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

pub(in crate::gameplay_transport) fn requires_corpse_provenance(
    creature: &str,
    corpse: &str,
) -> bool {
    use oteryn_gameplay_quests::quest::{isle_of_evil, reward_callbacks};
    static ISLE_CORPSES: OnceLock<std::collections::BTreeSet<String>> = OnceLock::new();
    corpse_reward(corpse).is_some_and(|reward| reward.creature == creature)
        || ISLE_CORPSES
            .get_or_init(|| {
                reward_callbacks::load()
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|callback| {
                        callback.quest == isle_of_evil::QUEST && callback.direct_corpse_use()
                    })
                    .filter_map(|callback| callback.creature_target)
                    .collect()
            })
            .contains(creature)
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn use_quest_corpse_reward(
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
        let Some(permit) = self.spell_lane_permit().await else {
            return Ok(Some(outcome(UseDisposition::Rejected)));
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
                return Ok(Some(outcome(UseDisposition::Rejected)));
            }
            let position = runtime
                .read_actor_position(actor)
                .map_err(|_| ())?
                .position();
            if position.floor != corpse_position.floor
                || position.x.abs_diff(corpse_position.x) > 1
                || position.y.abs_diff(corpse_position.y) > 1
            {
                return Ok(Some(outcome(UseDisposition::TooFar)));
            }
            position
        };

        let Some(bag) = self
            .root
            .read_character_backpack(self.character, fence.character_id)
            .await
            .map_err(|_| ())?
        else {
            return Ok(Some(outcome(UseDisposition::Rejected)));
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
            cooldown_hours: None,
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
        };
        let weights = NativeItemWeights(native).with_wheel(self.premium_coordinator);
        let binding = crate::durability::reward_claim_mint::corpse_use::corpse_use_receipt_binding(
            &request,
            fence.character_id,
        )
        .map_err(|_| ())?;
        self.mark_use_receipt(
            command,
            Some(crate::gameplay_transport::session_ingress::UseReceipt::CorpseReward(binding)),
        );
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
                    let runtime = self.runtime.lock().await;
                    if runtime
                        .player_control_facts(actor, command.game_session_id)
                        .is_ok()
                        && let Some(map) = self.bundle_map()
                        && let Some(position) = runtime
                            .read_actor_position(actor)
                            .ok()
                            .and_then(|at| super::native(at.position()))
                    {
                        map.facts
                            .emit_movement_speech(crate::map::facts::MovementSpeech {
                                speaker: actor,
                                position,
                                talk_type: 36,
                                text: reward.message.clone(),
                                captured_name: None,
                            });
                    }
                }
                Ok(Some(UseOutcome {
                    reward_granted: Some(reward_occurrence(mint)),
                    ..outcome(UseDisposition::Committed)
                }))
            }
            Err(
                error
                @ (RewardClaimMintError::Refused(_) | RewardClaimMintError::AuthorityRejected),
            ) => Ok(Some(outcome(chest_use_disposition(&ChestUseError::Mint(
                error,
            ))))),
            Err(_) => Err(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corpse_use_reward_routes_only_live_ground_handles() -> Result<(), String> {
        use crate::gameplay_transport::item_view::{ItemHandleTable, View};

        let carried = ItemKey::Instance([1; 16]);
        let body = ItemKey::Instance([2; 16]);
        let mut table = ItemHandleTable::default();
        table
            .replace(View::Inventory, &[carried])
            .map_err(|e| format!("{e:?}"))?;
        table
            .replace(View::Map, &[body])
            .map_err(|e| format!("{e:?}"))?;
        let carried_handle = table.handle(&carried).ok_or("carried handle")?;
        let body_handle = table.handle(&body).ok_or("body handle")?;
        assert_eq!(table.resolve_ground_use(carried_handle), None);
        assert_eq!(table.resolve_ground_use(body_handle), Some(body));
        table
            .replace(View::Map, &[])
            .map_err(|e| format!("{e:?}"))?;
        assert_eq!(table.resolve_ground_use(body_handle), None);
        Ok(())
    }

    #[test]
    fn corpse_use_reward_matches_both_donor_materials() -> Result<(), &'static str> {
        let scale = corpse_reward("oteryn:item.tibia.i11589").ok_or("Glitterscale corpse")?;
        let sinew = corpse_reward("oteryn:item.tibia.i11590").ok_or("Heoni corpse")?;
        assert_eq!(scale.item, "oteryn:item.tibia.i11550");
        assert_eq!(sinew.item, "oteryn:item.tibia.i11548");
        assert_ne!(scale.claim, sinew.claim);
        assert!(corpse_reward(&scale.item).is_none());
        assert!(corpse_reward(&sinew.item).is_none());
        Ok(())
    }
}
