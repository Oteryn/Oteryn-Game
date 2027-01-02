//! Normal carried and Ground item USEs enter the fenced world callback writer.

use crate::durability::consume_transform::GroundActionContext;
use crate::durability::quest_state::{QuestCause, QuestTransitionOutcome, QuestTransitionRequest};
use crate::durability::quest_world_callback::{
    QuestWorldContext, QuestWorldToolContext, SurveyUse,
};
use crate::foundation::{CommandId, CommandRef, ExactActorRef};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::gameplay_transport::quest_callbacks::hex;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{UseCommand, UseOutcome};
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::native;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_gameplay_quests::quest::world_callbacks::survey::SurveyRole;
use oteryn_protocol_oteryn::world_object::{UseDisposition, UseIntent};

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    #[allow(clippy::result_unit_err)]
    pub async fn use_survey_tool(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: [u8; 16],
        carried_item: Option<&str>,
    ) -> Result<Option<UseOutcome>, ()> {
        if intent.use_with.is_some()
            || intent.use_with_map_item.is_some()
            || intent.use_with_position.is_some()
        {
            return Ok(None);
        }
        let callbacks = self.host.callback_content();
        if !callbacks
            .iter()
            .any(|callback| callback.effects.survey.is_some())
        {
            return Ok(None);
        }
        let Some(item_fence) = command.item_fence else {
            return Ok(None);
        };
        let (ground, retained_permit) = if carried_item.is_none() {
            let Some(permit) = self.host.optional_spell_lane_permit().await else {
                return Ok(Some(UseOutcome::rejected()));
            };
            let ground = self
                .root
                .read_ground_action_source(self.character, item_fence, source)
                .await
                .map_err(|_| ())?;
            (ground, Some(permit))
        } else {
            (None, None)
        };
        let Some(item) = carried_item.or_else(|| {
            ground
                .as_ref()
                .map(|ground| ground.definition().production_key.as_str())
        }) else {
            return Ok(None);
        };
        let mut candidates = callbacks.iter().filter_map(|callback| {
            let tool = callback.effects.survey.as_ref()?;
            (tool.item == item).then_some((callback, tool))
        });
        let Some((callback, tool)) = candidates.next() else {
            return Ok(None);
        };
        let rejected = Ok(Some(UseOutcome::rejected()));
        if candidates.next().is_some()
            || (tool.role == SurveyRole::Probe) != ground.is_some()
            || !self
                .states
                .player_trades
                .physical(command.game_session_id, Some(source))
        {
            return rejected;
        }
        let Some(catalogue) = self.quest_catalogue.as_ref() else {
            return rejected;
        };
        let Some(map) = self.bundle_map() else {
            return rejected;
        };
        let Some(fence) = self.current_quest_fence(command.game_session_id).await? else {
            return rejected;
        };
        if fence.item_fence() != item_fence {
            return rejected;
        }
        let permit = match retained_permit {
            Some(permit) => permit,
            None => {
                let Some(permit) = self.host.optional_spell_lane_permit().await else {
                    return rejected;
                };
                permit
            }
        };
        let id = CommandId::new(command.command_id).map_err(|_| ())?;
        let mut slot = self.revision_sequencer.acquire(fence.character_id).await;
        let runtime = self.runtime.lock().await;
        let Some((current, expected)) = runtime
            .positioned_player_for_session(command.game_session_id)
            .map_err(|_| ())?
        else {
            return rejected;
        };
        if current != actor {
            return rejected;
        }
        {
            let states = self.states.spell_states.lock().await;
            if states.is_dead(actor) || !states.spell_idle(&runtime, actor, command.game_session_id)
            {
                return rejected;
            }
        }
        let position = if let Some(ground) = ground {
            let Some(room) = self.rooms().gate_ground_item_action() else {
                return rejected;
            };
            let Ok(ground) = GroundActionContext::from_native_owner(
                room,
                &runtime,
                actor,
                command.game_session_id,
                ground,
            ) else {
                return rejected;
            };
            let at = ground.effect_position();
            Position {
                x: u16::try_from(at.x).map_err(|_| ())?,
                y: u16::try_from(at.y).map_err(|_| ())?,
                floor: i8::try_from(at.floor)
                    .map_err(|_| ())?
                    .checked_neg()
                    .ok_or(())?,
            }
        } else {
            let at = native(expected.position()).ok_or(())?;
            Position {
                x: at.x,
                y: at.y,
                floor: at.floor,
            }
        };
        let context = QuestWorldToolContext::from(QuestWorldContext {
            map_revision: crate::map::overlay::map_revision(map.overlay.base()),
            content_revision: format!(
                "sha256:{}",
                hex(&runtime.content_pin().server_artifact_digest())
            ),
            placement_context: runtime.content_pin().frame_binding_digest().to_vec(),
            reset_epoch: self.reset_epoch,
            actor_placement: actor.placement_identity(),
            movement_revision: expected.revision(),
            party: Vec::new(),
        })
        .with_survey(SurveyUse {
            source,
            position,
            intent: oteryn_protocol_oteryn::world_object::encode_item_use_intent(intent)
                .map_err(|_| ())?,
        });
        drop(runtime);
        let native = self
            .active_generation
            .and_then(|generation| generation.native_gameplay());
        let weights = native.filter(|_| callback.has_item_reward()).map(|content| {
            oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::NativeItemWeights(content)
                .for_admission(&self.0)
        });
        let admission = native.zip(weights.as_ref()).map(|(native, weights)| {
            crate::durability::reward_claim_mint::QuestRewardAdmission {
                native,
                weights,
                selected_fish: None,
                actor_conditions: None,
                carried_use: None,
                creature_use: None,
                peer_use: None,
                fee_payment: None,
            }
        });
        let outcome = slot
            .commit_world_callback_with_items_selected(
                self.root,
                self.character,
                self.holder,
                fence,
                QuestTransitionRequest {
                    transition_key: callback.key.clone(),
                    cause: QuestCause::Use(CommandRef::new(command.game_session_id, id)),
                },
                std::sync::Arc::clone(catalogue),
                &permit,
                context,
                native,
                admission,
                &self.premium_coordinator,
            )
            .await;
        if tool.role == SurveyRole::Probe {
            self.states.loop_ground.invalidate();
        }
        drop(slot);
        drop(permit);

        match outcome.map_err(|_| ())? {
            QuestTransitionOutcome::Committed(receipt) => {
                if let Some(change) = receipt
                    .changes
                    .iter()
                    .find(|change| change.track == tool.target_track)
                {
                    let message = match tool.role {
                        SurveyRole::Probe => "You have successfully gathered the data.",
                        SurveyRole::Detector if change.before == 0 => {
                            "The probe has been adjusted."
                        }
                        SurveyRole::Detector if tool.detects(change.after, position) => {
                            "The device reads: 'abnormal glooth structure detected, possible probing location'"
                        }
                        SurveyRole::Detector => {
                            "Hm... the device reads: 0,0,zero,0,zero which may roughly translate to: NOTHING OF INTEREST HERE"
                        }
                    };
                    self.states
                        .chat
                        .push_quest_feedback(command.game_session_id, message);
                }
                self.refresh_quest_session(command.game_session_id, false)
                    .await;
            }
            QuestTransitionOutcome::AlreadyCommitted(_) => {}
            QuestTransitionOutcome::Refused(_) | QuestTransitionOutcome::ObligationClosed => {
                return rejected;
            }
        }
        Ok(Some(UseOutcome {
            disposition: UseDisposition::Committed,
            ..UseOutcome::rejected()
        }))
    }
}
