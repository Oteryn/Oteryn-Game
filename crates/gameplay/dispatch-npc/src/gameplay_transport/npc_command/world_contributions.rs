//! Shared World contribution dialogue uses the existing carried-item transaction.
use super::host::{NpcHost, NpcOwner, UseCommand};
use super::*;
use crate::durability::consume_transform::{
    CakeBakerContext, ConsumeTransformRequest, WorldContributionContext,
};
use crate::foundation::{CommandId, CommandRef};
use oteryn_gameplay_world_change::owner::{ContributionBinding, contribution_for_npc};
use oteryn_protocol_oteryn::world_object::UseDisposition;

use oteryn_gameplay_dispatch_core::gameplay_transport::npc_command::world_contributions::Delivery;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::npc_command::world_contributions::Pending;

/// The settlement of a World contribution, which reaches the NPC owner.
trait DeliverySettlement {
    #[allow(
        clippy::too_many_arguments,
        reason = "both contribution owners use the same authority inputs"
    )]
    async fn settle<H: NpcHost>(
        &self,
        admission: &NpcOwner<'_, '_, '_, '_, H>,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
        fence: crate::durability::item_transfer::CurrentCharacterItemFence,
        request: ConsumeTransformRequest,
        native: &crate::content::native_gameplay::NativeGameplayState,
        probe: bool,
    ) -> Result<
        Option<crate::durability::consume_transform::ConsumeTransformResult>,
        crate::durability::DurabilityError,
    >;
}

impl DeliverySettlement for Delivery {
    #[allow(
        clippy::too_many_arguments,
        reason = "both contribution owners use the same authority inputs"
    )]
    async fn settle<H: NpcHost>(
        &self,
        admission: &NpcOwner<'_, '_, '_, '_, H>,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
        fence: crate::durability::item_transfer::CurrentCharacterItemFence,
        request: ConsumeTransformRequest,
        native: &crate::content::native_gameplay::NativeGameplayState,
        probe: bool,
    ) -> Result<
        Option<crate::durability::consume_transform::ConsumeTransformResult>,
        crate::durability::DurabilityError,
    > {
        let root = admission.root;
        let (authority, node) = (admission.character, admission.holder);
        let content = super::host::NativeItemWeights(native).for_admission(&admission.0);
        match self {
            Self::Cake(context) if probe => {
                root.reconcile_cake_substances(
                    permit, authority, node, fence, request, native, &content, context,
                )
                .await
            }
            Self::Cake(context) => {
                root.consume_cake_substances(
                    permit, authority, node, fence, request, native, &content, context,
                )
                .await
            }
            Self::World(context) => {
                root.consume_world_contribution(
                    permit, authority, node, fence, request, native, &content, context, probe,
                )
                .await
            }
        }
    }
}

fn clear<H: NpcHost>(admission: &NpcOwner<'_, '_, '_, '_, H>, session: GameSessionId) {
    if let Ok(mut sessions) = admission.host.npc_conversations().sessions.lock()
        && let Some(state) = sessions.get_mut(&session)
    {
        state.world_contribution = None;
    }
}
async fn committed_reply<H: NpcHost>(
    admission: &NpcOwner<'_, '_, '_, '_, H>,
    actor: ExactActorRef,
    session: GameSessionId,
    intent: &NpcTalkIntent,
    context: &(u64, u64, String),
    result: &crate::durability::consume_transform::ConsumeTransformResult,
) -> NpcTalkOutcome {
    let (Some(accepted), Some(after)) = (
        result
            .effects
            .get("accepted")
            .and_then(serde_json::Value::as_u64),
        result
            .effects
            .get("after")
            .and_then(serde_json::Value::as_u64),
    ) else {
        return NpcTalkOutcome {
            unknown: true,
            ..NpcTalkOutcome::only(NpcIntentDisposition::Rejected)
        };
    };
    let runtime = admission.runtime.lock().await;
    let current = admission.host.npc_conversations().current_npc(
        admission.host.chat(),
        &runtime,
        actor,
        session,
        intent,
    ) == Some(context.clone());
    let line = if let Some(binding) = contribution_for_npc(&context.2) {
        let funding = result
            .effects
            .get("funding")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(after);
        format!(
            "Thank you! You delivered {accepted} {}. ({funding}/{} total delivered)",
            binding.keyword, binding.goal
        )
    } else {
        format!(
            "Wonderful, thank you! You delivered {accepted} substance(s). ({after}/200 total delivered)"
        )
    };
    let mut outcome = NpcConversations::bank_reply(intent, line);
    outcome.inventory_changed = true;
    if !current && let Some(conversation) = outcome.conversation.as_mut() {
        conversation.open = None;
    }
    clear(admission, session);
    outcome
}

#[derive(Clone, Copy)]
enum Topic {
    Mass,
    Base,
    Deliver,
    WorldContribution(&'static ContributionBinding),
}
pub(super) struct Step {
    context: (u64, u64, String),
    topic: Topic,
}

// Crystal data/npclib/npc.lua:13-19 has a left boundary and no right boundary.
fn keyword(text: &str, needle: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains(needle)
        && !lower
            .match_indices(needle)
            .any(|(index, _)| index != 0 && lower.as_bytes()[index - 1].is_ascii_alphanumeric())
}
fn city(key: &str) -> Option<&'static str> {
    // Crystal data-global/scripts/lib/a_piece_of_cake_config.lua:489-495.
    Some(match key {
        "oteryn:npc.benny_the_baker" => "Carlin",
        "oteryn:npc.biff_the_baker" => "Thais",
        "oteryn:npc.brian_the_baker" => "Edron",
        "oteryn:npc.balduin_the_baker" => "Darashia",
        "oteryn:npc.billy_the_baker" => "Liberty Bay",
        _ => return None,
    })
}
pub(super) fn prepare<H: NpcHost>(
    admission: &NpcOwner<'_, '_, '_, '_, H>,
    actor: ExactActorRef,
    command: UseCommand,
    intent: &NpcTalkIntent,
    runtime: &ChannelRuntimeV1,
) -> Option<Step> {
    let context = admission.host.npc_conversations().current_npc(
        admission.host.chat(),
        runtime,
        actor,
        command.game_session_id,
        intent,
    )?;
    if let Some(binding) = contribution_for_npc(&context.2) {
        return intent
            .text
            .trim()
            .eq_ignore_ascii_case(&binding.keyword)
            .then_some(Step {
                context,
                topic: Topic::WorldContribution(binding),
            });
    }
    city(&context.2)?;
    // Crystal data-global/npc/biff_the_baker.lua:63-69 preserves branch order.
    let topic = if keyword(&intent.text, "mass") {
        Topic::Mass
    } else if keyword(&intent.text, "base") {
        Topic::Base
    } else if keyword(&intent.text, "substance") || keyword(&intent.text, "deliver") {
        Topic::Deliver
    } else {
        return None;
    };
    Some(Step { context, topic })
}

pub(super) async fn apply<H: NpcHost>(
    admission: &NpcOwner<'_, '_, '_, '_, H>,
    actor: ExactActorRef,
    command: UseCommand,
    intent: NpcTalkIntent,
    step: Step,
) -> NpcTalkOutcome {
    let rejected = || NpcTalkOutcome::only(NpcIntentDisposition::Rejected);
    let unknown = || NpcTalkOutcome {
        unknown: true,
        ..rejected()
    };
    let (Some(fence), Ok(id), Some(native)) = (
        command.item_fence,
        CommandId::new(command.command_id),
        admission
            .active_generation
            .and_then(crate::content::ActiveGeneration::native_gameplay),
    ) else {
        return rejected();
    };
    let Some(permit) = admission.host.optional_spell_lane_permit().await else {
        return rejected();
    };
    if !admission
        .host
        .trade_physical_service(command.game_session_id)
    {
        return rejected();
    }
    let _revision = admission
        .revision_sequencer
        .acquire(fence.character_id)
        .await;
    let budget = super::host::AdmissionRetryBudget::for_command(admission.root);
    let current = match super::read_npc_quest_fence(admission, command, &budget).await {
        Ok(current) => current,
        Err(error) => return error.reply(&intent, command, "world_contribution_fence"),
    };
    if current.item_fence() != fence {
        return rejected();
    }
    let current_context = || async {
        let runtime = admission.runtime.lock().await;
        let states = admission.host.spell_states().lock().await;
        !states.is_dead(actor)
            && states.spell_idle(&runtime, actor, command.game_session_id)
            && admission.host.npc_conversations().current_npc(
                admission.host.chat(),
                &runtime,
                actor,
                command.game_session_id,
                &intent,
            ) == Some(step.context.clone())
            && runtime
                .bound_attacker_lease(actor, command.game_session_id)
                .is_ok_and(|lease| {
                    lease.character_id().as_bytes() == fence.character_id.as_bytes()
                        && lease.generation() == fence.character_lease_generation
                })
    };
    if !current_context().await {
        return rejected();
    }
    let contribution = match step.topic {
        Topic::WorldContribution(binding) => Some(binding),
        _ => None,
    };
    if matches!(step.topic, Topic::Mass | Topic::Base) {
        let progress = match admission
            .root
            .cake_world_progress(admission.world_id, admission.reset_epoch)
            .await
        {
            Ok(progress) => progress,
            Err(error) if error.is_holder_unavailable() => {
                return super::busy(
                    admission,
                    command,
                    &intent,
                    error,
                    "world_contribution_progress",
                    |_| {},
                );
            }
            Err(_) => return rejected(),
        };
        let (substances, golems) =
            progress.map_or((0, 0), |progress| (progress.substances, progress.golems));
        let line = match step.topic {
            Topic::Mass => format!(
                "So far, {substances} of the 200 Sweet and Sugary Substances have been delivered here in {}.",
                city(&step.context.2).unwrap_or("")
            ),
            Topic::Base => {
                format!("So far, {golems} of the 200 Cake Golems have been lured to the machines.")
            }
            _ => return rejected(),
        };
        return NpcConversations::bank_reply(&intent, line);
    }
    let inventory = match admission
        .root
        .read_item_use_inventory(admission.character, admission.holder, fence)
        .await
    {
        Ok(inventory) => inventory,
        Err(crate::durability::item_use::ItemUseError::Unavailable(error))
            if error.is_holder_unavailable() =>
        {
            return super::busy(
                admission,
                command,
                &intent,
                error,
                "world_contribution_items",
                |_| {},
            );
        }
        Err(_) => return rejected(),
    };
    let (item_key, equipment) = match contribution {
        Some(binding) => (binding.item.as_str(), &[][..]),
        None => ("oteryn:item.tibia.i12143", inventory.equipment.as_slice()),
    };
    let source = equipment
        .iter()
        .chain(
            inventory
                .backpack
                .iter()
                .flat_map(|backpack| backpack.entries.iter().map(|entry| &entry.item)),
        )
        .chain(inventory.nested.iter().map(|(_, entry)| &entry.item))
        .find(|item| {
            item.definition.family == "Item"
                && item.definition.production_key == item_key
                && (contribution.is_some() || item.definition.revision_ref == "definition-r1")
        })
        .map(|item| item.item_instance_id);
    if contribution.is_some() && !current_context().await {
        return rejected();
    }
    let Ok(bytes) = oteryn_protocol_oteryn::npc_service::encode_npc_talk_intent(&intent) else {
        return rejected();
    };
    // An absent source still reaches the existing receipt lookup, so a replay
    // after all carried stacks were consumed returns the original native reply.
    let request = ConsumeTransformRequest {
        command: CommandRef::new(command.game_session_id, id),
        source: source.unwrap_or([0; 16]),
        target: None,
        intent: bytes,
    };
    let delivery = if contribution.is_some() {
        Delivery::World(WorldContributionContext {
            npc_key: step.context.2.clone(),
            expected_epoch: admission.reset_epoch,
        })
    } else {
        Delivery::Cake(CakeBakerContext {
            npc_key: step.context.2.clone(),
            expected_epoch: admission.reset_epoch,
        })
    };
    {
        let Ok(mut sessions) = admission.host.npc_conversations().sessions.lock() else {
            return rejected();
        };
        let state = sessions.entry(command.game_session_id).or_default();
        if state.world_contribution.is_some() || state.seasonal.is_some() {
            return unknown();
        }
        state.world_contribution = Some(Pending {
            character: fence.character_id,
            request: request.clone(),
            intent: intent.clone(),
            context: step.context.clone(),
            delivery: delivery.clone(),
        });
    }
    let result = delivery
        .settle(admission, &permit, fence, request, native, false)
        .await;
    match result {
        Ok(Some(result)) if result.disposition == UseDisposition::Committed => {
            committed_reply(
                admission,
                actor,
                command.game_session_id,
                &intent,
                &step.context,
                &result,
            )
            .await
        }
        Err(error) if error.is_holder_unavailable() => super::busy(
            admission,
            command,
            &intent,
            error,
            "world_contribution",
            |state| state.world_contribution = None,
        ),
        Err(_) => unknown(),
        _ => {
            clear(admission, command.game_session_id);
            if let Some(binding) = contribution {
                let line = if source.is_none() {
                    format!("You don't have any {} in your backpack.", binding.keyword)
                } else {
                    format!("I can't take any more {} right now.", binding.keyword)
                };
                return NpcConversations::bank_reply(&intent, line);
            }
            let progress = match admission
                .root
                .cake_world_progress(admission.world_id, admission.reset_epoch)
                .await
            {
                Ok(progress) => progress,
                Err(error) if error.is_holder_unavailable() => {
                    return super::busy(
                        admission,
                        command,
                        &intent,
                        error,
                        "world_contribution_stage",
                        |_| {},
                    );
                }
                Err(_) => return rejected(),
            };
            // Crystal biff_the_baker.lua:70-89: stage, carried count, then goal.
            let line = if progress.is_none_or(|progress| !progress.phase_one_active()) {
                "I'm not collecting anything right now, but thanks for asking!"
            } else if source.is_none() {
                "You don't have any Sweet and Sugary Substances on you. Go defeat some Cake Golems!"
            } else if progress.is_some_and(|progress| progress.substances >= 200) {
                "We already have all the substances we need, thank you though!"
            } else {
                return rejected();
            };
            NpcConversations::bank_reply(&intent, line.into())
        }
    }
}

pub async fn resume<H: NpcHost>(
    admission: &NpcOwner<'_, '_, '_, '_, H>,
    actor: ExactActorRef,
    command: UseCommand,
) -> Option<NpcTalkOutcome> {
    let pending = admission
        .host
        .npc_conversations()
        .sessions
        .lock()
        .ok()?
        .get(&command.game_session_id)?
        .world_contribution
        .clone()?;
    if pending.request.command.command_id().get() != command.command_id {
        return None;
    }
    let unknown = || NpcTalkOutcome {
        unknown: true,
        ..NpcTalkOutcome::only(NpcIntentDisposition::Rejected)
    };
    let Some(permit) = admission.host.optional_spell_lane_permit().await else {
        return Some(unknown());
    };
    let Ok(Some(current)) = admission.current_quest_fence(command.game_session_id).await else {
        return Some(unknown());
    };
    if current.character_id != pending.character {
        return Some(NpcTalkOutcome::only(NpcIntentDisposition::Rejected));
    }
    let Some(native) = admission
        .active_generation
        .and_then(crate::content::ActiveGeneration::native_gameplay)
    else {
        return Some(unknown());
    };
    let result = pending
        .delivery
        .settle(
            admission,
            &permit,
            current.item_fence(),
            pending.request,
            native,
            true,
        )
        .await;
    match result {
        Ok(Some(result)) if result.disposition == UseDisposition::Committed => Some(
            committed_reply(
                admission,
                actor,
                command.game_session_id,
                &pending.intent,
                &pending.context,
                &result,
            )
            .await,
        ),
        Ok(_) => {
            clear(admission, command.game_session_id);
            Some(NpcTalkOutcome::only(NpcIntentDisposition::Rejected))
        }
        Err(_) => Some(unknown()),
    }
}
