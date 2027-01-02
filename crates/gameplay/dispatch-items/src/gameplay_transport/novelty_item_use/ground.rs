//! Ground actions share the carried action receipt and pending effect owner.

use crate::durability::consume_transform::{ConsumeTransformRequest, GroundActionContext};
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::ExactActorRef;
use crate::gameplay_transport::host::{ItemsHost, ItemsOwner};
use crate::gameplay_transport::novelty_item_use::outcome;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::novelty_item_owner::NoveltyEffectRequest;
use oteryn_gameplay_dispatch_core::gameplay_transport::bundle_map_position::bundle_map_position;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{UseCommand, UseOutcome};
use oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::NativeItemWeights;
use oteryn_gameplay_dispatch_core::gameplay_transport::novelty_item_use::{
    NOVELTY_SOURCES, carries_lantern_key, is_watch,
};
use oteryn_gameplay_items::novelty_items;
use oteryn_gameplay_items::novelty_items::{NoveltyEffects, NoveltyKind};
use oteryn_protocol_oteryn::world_object::{UseDisposition, UseIntent};
use oteryn_protocol_oteryn::world_spatial::ActorPosition;

impl<H: ItemsHost> ItemsOwner<'_, '_, '_, '_, H> {
    #[allow(clippy::result_unit_err)]
    pub async fn use_ground_event_item(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        request: &ConsumeTransformRequest,
        permit: &SpellLanePermit,
    ) -> Result<Option<UseOutcome>, ()> {
        self.use_ground_event_item_at(actor, command, intent, request, permit, None)
            .await
    }

    #[allow(clippy::result_unit_err)]
    pub async fn use_ground_event_item_at(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        request: &ConsumeTransformRequest,
        permit: &SpellLanePermit,
        origin: Option<crate::map::overlay::TilePos>,
    ) -> Result<Option<UseOutcome>, ()> {
        let Some(native) = self
            .active_generation
            .and_then(|active| active.native_gameplay())
        else {
            return Ok(None);
        };
        let Some(fence) = command.item_fence else {
            return Ok(None);
        };
        let Some(source) = self
            .root
            .read_ground_action_source(self.character, fence, request.source)
            .await
            .map_err(|_| ())?
        else {
            return Ok(None);
        };
        if let Some(pos) = origin {
            let at = source.position();
            if (at.x, at.y, at.floor) != (i32::from(pos.x), i32::from(pos.y), -i16::from(pos.floor))
            {
                return Ok(Some(outcome(UseDisposition::StaleState)));
            }
        }
        let crystal = source.definition().production_key
            == crate::durability::consume_transform::CRYSTAL_PACKAGE;
        let watch = is_watch(&source.definition().production_key);
        let food = novelty_items::ground_food(native, source.definition()).is_some();
        if !food
            && !watch
            && !crystal
            && !novelty_items::is_ground_action(&source.definition().production_key)
        {
            return Ok(None);
        }
        if !watch
            && !self
                .states
                .player_trades
                .physical(command.game_session_id, Some(request.source))
        {
            return Ok(Some(outcome(UseDisposition::Rejected)));
        }
        let Some(room) = self.rooms().gate_ground_item_action() else {
            return Ok(Some(outcome(UseDisposition::NotPossible)));
        };
        let lantern_key = if source.definition().production_key == NOVELTY_SOURCES.lantern {
            let carried = self.use_inventory(fence).await.map_err(|_| ())?;
            carries_lantern_key(&carried)
        } else {
            false
        };
        let context = {
            let (mut runtime, mut states) =
                oteryn_gameplay_dispatch_core::gameplay_transport::lock_runtime_and_spell_states(
                    &self.runtime,
                    &self.states.spell_states,
                )
                .await;
            let definition = source.definition().clone();
            let context = match GroundActionContext::from_native_owner(
                room,
                &runtime,
                actor,
                command.game_session_id,
                source,
            ) {
                Ok(context) => context,
                Err(_) => return Ok(Some(outcome(UseDisposition::TargetIllegal))),
            };
            if food {
                if context.in_house() {
                    return Ok(Some(outcome(UseDisposition::TargetIllegal)));
                }
                let Some(policy) =
                    native.item_policy(&definition.production_key, &definition.revision_ref)
                else {
                    return Ok(Some(outcome(UseDisposition::Rejected)));
                };
                if !states
                    .get(&runtime, actor, command.game_session_id)
                    .is_some_and(|state| {
                        crate::gameplay_transport::item_use::requirements_met(
                            &policy.record().semantics.use_requirements,
                            state.character_facts(),
                        )
                    })
                {
                    return Ok(Some(outcome(UseDisposition::Rejected)));
                }
            }
            if watch {
                return self
                    .host
                    .use_channel_watch(&runtime, actor, command, fence, intent);
            }
            if crystal {
                if intent.use_with.is_some()
                    || intent.use_with_map_item.is_some()
                    || intent.use_with_position.is_some()
                    || states.is_dead(actor)
                    || !states.spell_idle(&runtime, actor, command.game_session_id)
                {
                    return Ok(Some(outcome(UseDisposition::Rejected)));
                }
                drop(states);
                drop(runtime);
                self.mark_use_receipt(
                    command,
                    Some(oteryn_gameplay_dispatch_core::gameplay_transport::session_ingress::pending_use::UseReceipt::CrystalPackage),
                );
                let content = NativeItemWeights(native).with_suspended_imbuements(&self.0, None);
                let write = self.root.consume_transform_on_ground(
                    permit,
                    self.character,
                    self.holder,
                    fence,
                    request.clone(),
                    native,
                    &content,
                    &context,
                );
                let receipt = self.crystal_write_result(command, write).await?.ok_or(())?;
                if receipt.disposition == UseDisposition::Committed {
                    self.states.loop_ground.invalidate();
                }
                self.record_crystal_outcome(command, receipt.disposition);
                return Ok(Some(outcome(receipt.disposition)));
            }
            if novelty_items::is_special_firework(&definition.production_key)
                && !self.states.quest_callbacks.accepts_firework()
            {
                return Ok(Some(outcome(UseDisposition::NotPossible)));
            }
            let ground = context.effect_position();
            if novelty_items::rule_for_key(&definition.production_key)
                .is_some_and(|rule| rule.kind == NoveltyKind::Dice)
                && bundle_map_position(&mut runtime, self.movement_cells(), actor).is_some_and(
                    |at| {
                        // GroundActionContext has already verified that both are on the same floor.
                        let tile = ActorPosition {
                            x: ground.x,
                            y: ground.y,
                            ..at.at
                        };
                        oteryn_gameplay_dispatch_core::gameplay_transport::depot::locker_within(at.map, at.at, 1).is_some()
                            || oteryn_gameplay_dispatch_core::gameplay_transport::depot::locker_within(at.map, tile, 1).is_some()
                    },
                )
            {
                return Ok(Some(outcome(UseDisposition::NotPossible)));
            }
            let plan = if oteryn_gameplay_items::event_items::is_event_reward(
                &definition.production_key,
            ) {
                oteryn_gameplay_items::event_items::plan(
                    native,
                    &definition,
                    *command.game_session_id.as_bytes(),
                    command.command_id,
                    request.source,
                    Some(ground),
                )
            } else {
                novelty_items::plan_ground_for_actor(
                    native,
                    &definition,
                    *command.game_session_id.as_bytes(),
                    command.command_id,
                    request.source,
                    ground,
                    context.in_house(),
                    context.actor_position(),
                )
            };
            let Some(plan) = plan else {
                return Ok(Some(outcome(UseDisposition::NotPossible)));
            };
            let effects: NoveltyEffects = serde_json::from_value(plan.effects).map_err(|_| ())?;
            if intent.use_with_map_item.is_some()
                || intent.use_with_position.is_some()
                || (!effects.require_player_target && intent.use_with.is_some())
            {
                return Ok(Some(outcome(UseDisposition::NothingToUse)));
            }
            let target = if effects.require_player_target {
                let Some(wanted) = intent.use_with else {
                    return Ok(Some(outcome(UseDisposition::NoTarget)));
                };
                let visible = runtime.visible_players_and_npcs();
                let Some(target) = visible.players.iter().find(|entry| {
                    entry.actor.placement_identity() == wanted.identity
                        && entry.generation == wanted.generation
                }) else {
                    return Ok(Some(outcome(UseDisposition::TargetIllegal)));
                };
                let from = runtime
                    .read_actor_position(actor)
                    .map_err(|_| ())?
                    .position();
                if !oteryn_gameplay_items::reach::within_reach(
                    (from.x, from.y, i32::from(from.floor)),
                    (
                        target.position.x,
                        target.position.y,
                        i32::from(target.position.floor),
                    ),
                ) {
                    return Ok(Some(outcome(UseDisposition::TooFar)));
                }
                Some(target.actor)
            } else {
                None
            };
            if let Err(disposition) = states.prepare_novelty_effect(
                &runtime,
                native,
                NoveltyEffectRequest {
                    actor,
                    fence,
                    request,
                    lantern_key,
                    effects,
                    target,
                    now_us: self.owner_now().get(),
                },
            ) {
                return Ok(Some(outcome(disposition)));
            }
            context
        };
        let content = NativeItemWeights(native).with_suspended_imbuements(&self.0, None);
        let receipt = self
            .root
            .consume_transform_on_ground(
                permit,
                self.character,
                self.holder,
                fence,
                request.clone(),
                native,
                &content,
                &context,
            )
            .await
            .map_err(|_| ())?
            .ok_or(())?;
        self.host
            .finish_novelty_item(actor, request, receipt)
            .await
            .map(Some)
    }
}
