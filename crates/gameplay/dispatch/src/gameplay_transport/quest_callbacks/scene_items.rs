//! Source scene custody changes reuse the map MINT and durable item-loop owners.
use super::*;
mod movement;
use crate::durability::item_loop_move::{
    LoopDestination, LoopGround, LoopMoveRequest, SourceSceneItemMove, SourceSceneReceipt,
};
use crate::durability::{DurabilityError, SqlxFailureClass};
use crate::gameplay_transport::{
    item_move::{LoopMove, LoopTarget},
    item_ref_admission::NativeItemWeights,
    item_view::ItemKey,
    loop_move,
};
use oteryn_protocol_oteryn::item_view::WorldTilePosition;
use sha2::{Digest, Sha256};

use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::scene_items::{
    SceneKey, SceneOpening, SceneReceiptIntent,
};
use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::scene_items::{SCENE_RESOLUTION_BUDGET, SceneItem};
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::scene_items::{PreparedSceneItems, ScenePublication};

impl ComposedFreshAdmission<'_, '_, '_> {
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn prepare_scene_items(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        command: UseCommand,
        map: &BundleMap,
        callback: &Callback,
        key: u64,
        revision: u64,
        fence: Option<CurrentCharacterGameplayFence>,
    ) -> Result<Option<PreparedSceneItems>, UseDisposition> {
        self.quests()
            .prepare_scene_items(permit, actor, command, map, callback, key, revision, fence)
            .await
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "binds the selected roots to the exact map, content and command"
    )]
    pub(in crate::gameplay_transport) async fn prepare_scene_item_batch(
        &self,
        map: &BundleMap,
        native_state: &crate::content::native_gameplay::NativeGameplayState,
        index: &crate::content::item_ref::ItemDefinitionIndex,
        command: UseCommand,
        key: u64,
        fence: crate::durability::item_transfer::CurrentCharacterItemFence,
        context: &QuestWorldContext,
        items: Vec<SceneItem>,
        checked_drop: bool,
        close: bool,
    ) -> Result<PreparedSceneItems, UseDisposition> {
        let refusal = UseDisposition::Rejected;
        let mut moves = Vec::with_capacity(items.len());
        let mut destinations = Vec::with_capacity(items.len());
        for (item, from, to, exact_ground) in items {
            let mut hash = Sha256::new()
                .chain_update(b"oteryn:quest-scene-item:v1")
                .chain_update(command.command_id.to_be_bytes())
                .chain_update(key.to_be_bytes())
                .chain_update(self.reset_epoch.to_be_bytes());
            match item {
                ItemKey::Instance(id) => hash.update(id),
                ItemKey::MapBase {
                    bundle_digest,
                    placement_key,
                    ..
                } => {
                    hash.update(bundle_digest);
                    hash.update(placement_key.to_be_bytes());
                }
                _ => return Err(refusal),
            }
            let digest = hash.finalize();
            let mut bytes = [0; 8];
            bytes.copy_from_slice(&digest[..8]);
            let id = CommandId::new(u64::from_be_bytes(bytes).max(1)).map_err(|_| refusal)?;
            let command_ref = CommandRef::new(command.game_session_id, id);
            let to = WorldTilePosition {
                x: i32::from(to.x),
                y: i32::from(to.y),
                floor: i16::from(to.floor),
            };
            let drop_cell = if checked_drop {
                loop_move::checked_source_drop_cell
            } else {
                loop_move::source_drop_cell
            };
            let spatial_position = drop_cell(
                map.overlay.base(),
                (i32::from(from.x), i32::from(from.y), i16::from(from.floor)),
                to,
            )
            .map_err(|_| refusal)?;
            let destination = LoopDestination::Ground(LoopGround {
                spatial_position,
                map_revision: context.map_revision.clone(),
                content_revision: context.content_revision.clone(),
                placement_context: context.placement_context.clone(),
            });
            let (instance, mint) = match item {
                ItemKey::Instance(id) => (id, None),
                ItemKey::MapBase { .. } => {
                    let prepared = loop_move::map_pickup::prepare_map_item_mint(
                        map,
                        native_state,
                        index,
                        LoopMove {
                            item,
                            count: None,
                            target: LoopTarget::Ground(to),
                            slot: None,
                        },
                        command_ref,
                        self.reset_epoch,
                        Some(from),
                        &destination,
                    )
                    .map_err(|_| refusal)?;
                    if prepared.historical_fixture {
                        return Err(refusal);
                    }
                    let mint = self
                        .root
                        .freeze_map_item_mint(self.character, self.holder, fence, prepared.mint)
                        .await
                        .map_err(|_| refusal)?;
                    (*mint.item_instance_id(), Some(mint))
                }
                _ => return Err(refusal),
            };
            moves.push(SourceSceneItemMove {
                command: command_ref,
                request: LoopMoveRequest {
                    item: instance,
                    count: None,
                    pickup_cell: Some(
                        crate::durability::map_item_mint_audit::map_item_spatial_position(
                            from.x, from.y, from.floor,
                        ),
                    ),
                    destination,
                },
                mint,
                exact_ground,
            });
            destinations.push((ItemKey::Instance(instance), to));
        }
        Ok(PreparedSceneItems {
            fence,
            moves,
            destinations,
            close,
        })
    }

    fn scene_receipt_key(&self, map: &BundleMap, key: u64) -> SceneKey {
        self.quests().scene_receipt_key(map, key)
    }

    pub(super) fn scene_receipt_pending(&self, map: &BundleMap, key: u64) -> bool {
        self.quests().scene_receipt_pending(map, key)
    }

    pub(super) async fn reconcile_pending_scene_items(&self, map: &BundleMap, key: u64) -> bool {
        self.quests().reconcile_pending_scene_items(map, key).await
    }

    pub(super) async fn reconcile_scene_receipts_for_session(
        &self,
        session: GameSessionId,
    ) -> bool {
        self.quests()
            .reconcile_scene_receipts_for_session(session)
            .await
    }

    async fn read_scene_item_receipt(
        &self,
        intent: &SceneReceiptIntent,
    ) -> Result<SourceSceneReceipt, DurabilityError> {
        self.quests().read_scene_item_receipt(intent).await
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "the scene uses the invoking actor and exact prepared map and custody inputs"
    )]
    pub(super) async fn commit_scene_items(
        &self,
        permit: SpellLanePermit,
        map: &BundleMap,
        callback: &Callback,
        key: u64,
        actor: ExactActorRef,
        original_use: CommandRef,
        optional_pvp: Option<bool>,
        prepared: PreparedSceneItems,
        publication: ScenePublication,
    ) -> UseDisposition {
        let Some(native) = self
            .active_generation
            .and_then(|generation| generation.native_gameplay())
        else {
            return UseDisposition::Rejected;
        };
        let Some(last) = prepared.moves.last() else {
            return UseDisposition::Rejected;
        };
        let intent = SceneReceiptIntent {
            ground_arrival: None,
            character: prepared.fence.character_id,
            original_use: Some(original_use),
            command: last.command,
            request: last.request.clone(),
            opening: (!prepared.close).then(|| SceneOpening {
                callback: callback.key.clone(),
                revision: publication.revision,
                after: publication.after,
                generation: prepared.fence.scope_ownership_generation.get(),
            }),
        };
        let Ok(Some(mut attempt)) = self
            .states
            .quest_callbacks
            .scene_item_receipts
            .claim(self.scene_receipt_key(map, key), Some(intent))
        else {
            return UseDisposition::Rejected;
        };
        let cache = loop_move::GroundChange(Some(&self.states.loop_ground));
        let result = self
            .root
            .commit_source_scene_item_moves(
                &permit,
                self.character,
                self.holder,
                prepared.fence,
                &NativeItemWeights(native).for_admission(self),
                prepared.moves,
            )
            .await;
        drop(cache);
        let ground_epoch = self.states.loop_ground.epoch();
        let session = prepared.fence.game_session_id;
        let permit = match result {
            Ok(Ok(())) => permit,
            Err(DurabilityError::CommitOutcomeUnknown) => {
                drop(permit);
                // A busy holder or lost connection may recover within one more
                // bounded pass. The exact receipt stays reserved if it does not.
                let mut receipt = self.read_scene_item_receipt(&attempt.intent).await;
                if matches!(
                    receipt,
                    Err(ref error) if error.is_holder_unavailable() || matches!(error, DurabilityError::RootPassDeadlineExceeded
                        | DurabilityError::CommitOutcomeUnknown
                        | DurabilityError::Database(
                            SqlxFailureClass::Transport
                                | SqlxFailureClass::Pool
                                | SqlxFailureClass::RetryableStatement
                        ))
                ) {
                    let _ = tokio::time::timeout(SCENE_RESOLUTION_BUDGET, self.root.await_ready())
                        .await;
                    receipt = self.read_scene_item_receipt(&attempt.intent).await;
                }
                match receipt {
                    Ok(SourceSceneReceipt::Committed) => attempt.settled = prepared.close,
                    Ok(SourceSceneReceipt::Absent) => {
                        self.states.loop_ground.invalidate();
                        attempt.settled = true;
                        return UseDisposition::Rejected;
                    }
                    Ok(SourceSceneReceipt::RecoverySuperseded) => {
                        // The successor can read the retained receipt with its
                        // own seal. Never install this owner's staged scene.
                        self.states.loop_ground.invalidate();
                        return UseDisposition::Rejected;
                    }
                    Ok(SourceSceneReceipt::Conflict) | Err(_) => return UseDisposition::Rejected,
                }
                let resumed = tokio::time::timeout(SCENE_RESOLUTION_BUDGET, async {
                    let permit = self.optional_spell_lane_permit().await?;
                    let current = self.current_quest_fence(session).await.ok().flatten()?;
                    (current.item_fence() == prepared.fence).then_some(permit)
                })
                .await;
                let Ok(Some(permit)) = resumed else {
                    self.states.loop_ground.invalidate();
                    return UseDisposition::Rejected;
                };
                // A later ground writer may have placed another item on an
                // open scene cell. A fresh USE will take a new ground census.
                let current_epoch = self.states.loop_ground.epoch();
                self.states.loop_ground.invalidate();
                if ground_epoch.is_none() || current_epoch != ground_epoch {
                    return UseDisposition::Rejected;
                }
                permit
            }
            _ => {
                attempt.settled = true;
                return UseDisposition::Rejected;
            }
        };
        attempt.settled = prepared.close;
        #[cfg(test)]
        if self
            .states
            .quest_callbacks
            .delay_scene_commit_ack
            .swap(false, std::sync::atomic::Ordering::AcqRel)
        {
            // Hold a committed acknowledgement past the ten-second USE deadline.
            tokio::time::sleep(std::time::Duration::from_secs(11)).await;
        }
        for (item, destination) in prepared.destinations {
            self.states
                .browse_fields
                .committed_move(item, Some(destination));
        }
        let Ok(mut runtime) =
            tokio::time::timeout(SCENE_RESOLUTION_BUDGET, self.runtime.lock()).await
        else {
            return UseDisposition::Rejected;
        };
        let Ok(mut states) = self.states.spell_states.try_lock() else {
            return UseDisposition::Rejected;
        };
        if permit
            .check_scope(runtime.binding().runtime_scope())
            .is_err()
            || runtime.binding().scope_generation() != prepared.fence.scope_ownership_generation
            || runtime.read_actor_position(actor) != Ok(publication.expected)
            || !runtime
                .player_control_facts(actor, session)
                .is_ok_and(|facts| facts.control_loss.is_none())
            || states.is_dead(actor)
            || !states.spell_idle(&runtime, actor, session)
        {
            return UseDisposition::Rejected;
        }
        let Ok(proof) =
            self.prepare_quest_scene_moves(&runtime, &states, map, callback, prepared.close)
        else {
            return UseDisposition::Rejected;
        };
        if let Some(proof) = proof {
            let observations = proof.observations();
            let Ok(positions) = runtime.commit_source_scene_relocations(proof, || {
                publication.map.publish();
                true
            }) else {
                return UseDisposition::Rejected;
            };
            self.publish_scene_positions(
                &mut runtime,
                &mut states,
                map,
                optional_pvp,
                observations.into_iter().zip(positions),
            );
        } else {
            publication.map.publish();
        }
        attempt.settled = true;
        for effect in &callback.effects {
            map.facts
                .emit_movement_effect(tile(effect.position), effect.effect);
        }
        if publication.fresh_effects
            && let Some(speech) = &callback.effects.player_speech
        {
            self.states
                .chat
                .publish_quest_speech(&runtime, actor, session, speech);
        }
        if let Some(message) = publication.success_message {
            self.states.chat.push_quest_feedback(session, &message);
        }
        UseDisposition::Committed
    }
}
