//! Selected quest tools retain a live target through the fenced value commit.
use super::{
    ComposedFreshAdmission,
    connection::{UseCommand, UseOutcome},
    item_ref_admission::NativeItemWeights,
    item_view::ItemKey,
};
use crate::foundation::{ChannelRuntimeV1, CommandId, CommandRef, ExactActorRef};
use oteryn_protocol_oteryn::world_object::{UseDisposition, UseIntent};
use std::sync::atomic::{AtomicBool, Ordering};
mod carried_demand;

pub(super) mod corpse_transform;

// A possibly committed capture cannot leave the target available to another
// action. Cancellation and an unknown acknowledgement retire this owner turn.
struct CreatureTurn<'a> {
    runtime: tokio::sync::MutexGuard<'a, ChannelRuntimeV1>,
    uncertain: AtomicBool,
}
impl Drop for CreatureTurn<'_> {
    fn drop(&mut self) {
        if self.uncertain.load(Ordering::Relaxed) {
            self.runtime.retire_owner_cycle();
        }
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Ordinary carried quest tools borrow the same fenced quest/value owner as
    /// NPC exchanges. The selected instance and ingress remain in its input proof.
    pub(super) async fn use_carried_quest_item(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: Option<ItemKey>,
        corpse: Option<[u8; 16]>,
        visible_target: bool,
    ) -> Result<Option<UseOutcome>, ()> {
        use crate::durability::quest_state::{
            QuestCause, QuestTransitionOutcome, QuestTransitionRequest,
        };
        use crate::durability::reward_claim_mint::{QuestCarriedUse, QuestRewardAdmission};
        use oteryn_gameplay_quests::quest::reward_callbacks;
        let Some(item_fence) = command.item_fence else {
            return Ok(None);
        };
        if !matches!(
            item_fence.runtime_scope,
            crate::foundation::RuntimeScopeRefV1::Channel { .. }
        ) {
            return Ok(None);
        }
        let command_ref = CommandRef::new(
            command.game_session_id,
            CommandId::new(command.command_id).map_err(|_| ())?,
        );
        let encoded =
            oteryn_protocol_oteryn::world_object::encode_item_use_intent(intent).map_err(|_| ())?;
        let outcome = |disposition| UseOutcome {
            disposition,
            ..UseOutcome::rejected()
        };
        if let Some(matches) = self
            .root
            .reconcile_quest_carried_use(
                self.character,
                item_fence.character_id,
                command_ref,
                encoded.clone(),
            )
            .await
            .map_err(|_| ())?
        {
            return Ok(Some(outcome(if matches {
                UseDisposition::Committed
            } else {
                UseDisposition::Rejected
            })));
        }
        let Some(ItemKey::Instance(source)) = source else {
            return Ok(None);
        };
        let Ok(inventory) = self
            .root
            .read_item_use_inventory(self.character, self.holder, item_fence)
            .await
        else {
            return Ok(None);
        };
        let Some(item) = inventory
            .backpack
            .iter()
            .flat_map(|bag| bag.entries.iter().map(|entry| &entry.item))
            .chain(inventory.nested.iter().map(|(_, entry)| &entry.item))
            .find(|item| item.item_instance_id == source)
        else {
            return self
                .use_survey_tool(actor, command, intent, source, None)
                .await;
        };
        if let Some(outcome) = self
            .use_survey_tool(
                actor,
                command,
                intent,
                source,
                Some(&item.definition.production_key),
            )
            .await?
        {
            return Ok(Some(outcome));
        }
        if intent.use_with.is_none()
            && intent.use_with_map_item.is_none()
            && intent.use_with_position.is_none()
            && let Some(outcome) = self
                .use_direct_world_tool(
                    actor,
                    command,
                    source,
                    &item.definition.production_key,
                    &encoded,
                )
                .await
        {
            return Ok(Some(outcome));
        }
        let Some(catalogue) = self.quest_catalogue.as_deref() else {
            return Ok(None);
        };
        let callbacks = reward_callbacks::load_for(catalogue).map_err(|_| ())?;
        let bound = callbacks
            .iter()
            .filter(|c| c.carried_item.as_deref() == Some(&item.definition.production_key))
            // Selected two-input recipes retain their own M20 admission owner.
            .filter(|c| c.carried_target.is_none() && !c.fresh_corpse)
            .filter(|c| c.corpse_target.is_some() == corpse.is_some())
            .collect::<Vec<_>>();
        if bound.is_empty() {
            return Ok(None);
        }
        let target_appearance = if let Some(corpse) = corpse
            && bound.iter().any(|callback| {
                callback
                    .corpse_target
                    .as_ref()
                    .is_some_and(|target| target.advance_decay)
            }) {
            let map = self.bundle_map().ok_or(())?;
            let index = {
                let runtime = self.runtime.lock().await;
                super::item_ref_admission::pinned_index(&runtime, self.active_generation)
                    .ok_or(())?
            };
            super::loop_move::loop_ground(self, map.overlay.base(), Some(index))
                .await
                .and_then(|ground| ground.appearance(corpse))
        } else {
            None
        };
        if (corpse.is_none() && intent.use_with_map_item.is_some())
            || (corpse.is_some()
                && (!matches!(
                    intent.use_with_map_item,
                    Some(oteryn_protocol_oteryn::world_object::MapUseTarget::Item(_))
                ) || intent.use_with.is_some()))
            || intent.use_with_position.is_some()
            || !self
                .states
                .player_trades
                .physical(command.game_session_id, Some(source))
        {
            return Ok(Some(outcome(UseDisposition::Rejected)));
        }
        {
            let runtime = self.runtime.lock().await;
            let states = self.states.spell_states.lock().await;
            if states.is_dead(actor) || !states.spell_idle(&runtime, actor, command.game_session_id)
            {
                return Ok(Some(outcome(UseDisposition::Rejected)));
            }
        }
        let Some(catalogue) = self.quest_catalogue.as_ref() else {
            return Ok(Some(outcome(UseDisposition::Rejected)));
        };
        let callback = {
            let sessions = self.states.quest_sessions.lock().map_err(|_| ())?;
            let tracks = sessions
                .get(&command.game_session_id)
                .and_then(|s| s.copy.as_ref())
                .ok_or(())?
                .tracks();
            let eligible =
                |storage: &[oteryn_gameplay_quests::quest::world_callbacks::Storage]| {
                    storage.iter().all(|s| {
                        tracks
                            .get(&s.track)
                            .copied()
                            .or_else(|| catalogue.track(&s.track).map(|t| t.initial))
                            .is_some_and(|v| (s.minimum..=s.maximum).contains(&v))
                    })
                };
            let mut selected = bound.into_iter().filter(|c| {
                (if let Some(target) = &c.corpse_target {
                    corpse.is_some()
                        && (!target.advance_decay || target_appearance == Some(target.appearance))
                } else {
                    (c.peer_requires.is_some()
                        || c.creature_target.is_some()
                        || c.self_target.is_some())
                        == intent.use_with.is_some()
                }) && reward_callbacks::fresh_carried_source(c, catalogue, tracks)
                    && eligible(&c.storage)
                    && c.requires.iter().all(|r| r.holds(catalogue, tracks))
                    && c.state_ops
                        .iter()
                        .all(|op| op.advisory_holds(catalogue, tracks))
                    && c.participants.iter().all(|p| {
                        eligible(&p.storage)
                            && p.state_ops
                                .iter()
                                .all(|op| op.advisory_holds(catalogue, tracks))
                    })
            });
            let Some(callback) = selected.next() else {
                // The same tool's fresh-corpse callback keeps its target owner.
                if corpse.is_some()
                    && callbacks.iter().any(|c| {
                        c.fresh_corpse
                            && c.carried_item.as_deref() == Some(&item.definition.production_key)
                    })
                {
                    return Ok(None);
                }
                return Ok(Some(outcome(UseDisposition::Rejected)));
            };
            if selected.next().is_some() {
                return Ok(Some(outcome(UseDisposition::Rejected)));
            }
            callback.clone()
        };
        let Some(permit) = self.spell_lane_permit().await else {
            return Ok(Some(outcome(UseDisposition::Rejected)));
        };
        // Reconcile again after lane admission. A preceding capture or escort may
        // have committed and retired the target from this Channel's view.
        if (callback.capture_creature || callback.npc_tool_target().is_some())
            && let Some(matches) = self
                .root
                .reconcile_quest_carried_use(
                    self.character,
                    item_fence.character_id,
                    command_ref,
                    encoded.clone(),
                )
                .await
                .map_err(|_| ())?
        {
            return Ok(Some(outcome(if matches {
                UseDisposition::Committed
            } else {
                UseDisposition::Rejected
            })));
        }
        let fence = self
            .current_quest_fence(command.game_session_id)
            .await
            .map_err(|_| ())?
            .ok_or(())?;
        if fence.item_fence() != item_fence {
            return Ok(Some(outcome(UseDisposition::Rejected)));
        }
        let peer = if callback.peer_requires.is_some() {
            match self.quest_peer_use(actor, command, intent).await {
                Ok(peer) => peer,
                Err(()) => return Ok(Some(outcome(UseDisposition::Rejected))),
            }
        } else {
            None
        };
        // Revision serialization precedes the runtime turn, matching the other
        // physical action owners. Keep the live target current through COMMIT.
        let mut revision = self.revision_sequencer.acquire(fence.character_id).await;
        use crate::durability::reward_claim_mint::quest_creature::QuestCreatureUseProof;
        let npc_tool = callback.npc_tool_target().is_some();
        let npc_snapshot = if npc_tool {
            if !visible_target {
                return Ok(Some(outcome(UseDisposition::Rejected)));
            }
            let runtime = self.runtime.lock().await;
            let states = self.states.spell_states.lock().await;
            if states.is_dead(actor) || !states.spell_idle(&runtime, actor, command.game_session_id)
            {
                return Ok(Some(outcome(UseDisposition::Rejected)));
            }
            let Some(proof) = QuestCreatureUseProof::read_current(
                &runtime,
                actor,
                fence,
                command_ref,
                &callback,
                intent,
            )
            .and_then(QuestCreatureUseProof::into_npc_snapshot) else {
                return Ok(Some(outcome(UseDisposition::Rejected)));
            };
            Some(proof)
        } else {
            None
        };
        let corpse_snapshot = if let Some(corpse) = corpse {
            let runtime = self.runtime.lock().await;
            let proof = QuestCreatureUseProof::read_current_corpse(
                &runtime,
                actor,
                fence,
                command_ref,
                &callback,
                intent,
                corpse,
                &permit,
            );
            let Some(proof) = proof else {
                return Ok(Some(outcome(UseDisposition::Rejected)));
            };
            Some(proof)
        } else {
            None
        };
        let needs_turn = corpse.is_none()
            && !npc_tool
            && (callback.creature_target.is_some() || callback.self_target.is_some());
        let mut creature_runtime = if needs_turn {
            Some(CreatureTurn {
                runtime: self.runtime.lock().await,
                uncertain: AtomicBool::new(false),
            })
        } else {
            None
        };
        let creature = if let Some(turn) = creature_runtime.as_ref() {
            let Some(proof) = QuestCreatureUseProof::read_current(
                &turn.runtime,
                actor,
                fence,
                command_ref,
                &callback,
                intent,
            ) else {
                return Ok(Some(outcome(UseDisposition::Rejected)));
            };
            Some(proof)
        } else {
            corpse_snapshot.or(npc_snapshot)
        };
        let native = self
            .active_generation
            .and_then(|g| g.native_gameplay())
            .ok_or(())?;
        let weights = NativeItemWeights(native).with_wheel(self.premium_coordinator);
        let use_ = QuestCarriedUse {
            recipe_target: None,
            source,
            intent: encoded,
        };
        let capture_target = creature
            .as_ref()
            .filter(|_| callback.capture_creature)
            .and_then(|proof| proof.target_actor());
        let capture_key = callback.creature_target.clone();
        let advances_decay = callback
            .corpse_target
            .as_ref()
            .is_some_and(|target| target.advance_decay);
        let transform = callback.corpse_transform().cloned();
        let ground_change =
            super::loop_move::GroundChange(transform.as_ref().map(|_| &self.states.loop_ground));
        if callback.capture_creature
            && let Some(turn) = &creature_runtime
        {
            turn.uncertain.store(true, Ordering::Relaxed);
        }
        let result = revision
            .commit_quest_reward(
                self.root,
                self.character,
                self.holder,
                fence,
                QuestTransitionRequest {
                    transition_key: callback.key,
                    cause: QuestCause::Command(command_ref),
                },
                std::sync::Arc::clone(catalogue),
                QuestRewardAdmission {
                    native,
                    weights: &weights,
                    fee_payment: None,
                    actor_conditions: None,
                    carried_use: Some(&use_),
                    creature_use: creature.as_ref(),
                    peer_use: peer.as_ref(),
                },
                &self.premium_coordinator,
            )
            .await
            .map_err(|_| ())?;
        let transformed = creature
            .as_ref()
            .and_then(|proof| proof.staged_corpse_outcome());
        drop(creature);
        if let Some(turn) = &mut creature_runtime {
            if matches!(result, QuestTransitionOutcome::Committed(_))
                && let Some(target) = capture_target
            {
                turn.runtime
                    .remove_mount_taming_subject(target, capture_key.as_deref().ok_or(())?)
                    .map_err(|_| ())?;
            }
            turn.uncertain.store(false, Ordering::Relaxed);
        }
        drop(creature_runtime);
        if matches!(result, QuestTransitionOutcome::Committed(_))
            && let Some(rule) = &transform
        {
            let (draw, cell) = transformed.ok_or(())?;
            let mut runtime = self.runtime.lock().await;
            if runtime
                .bound_attacker_lease(actor, command.game_session_id)
                .is_ok()
            {
                self.project_corpse_outcome(&mut runtime, actor, command_ref, rule, draw, cell)
                    .await?;
            }
        }
        drop(ground_change);
        drop(revision);
        drop(permit);
        let disposition = if matches!(
            result,
            QuestTransitionOutcome::Committed(_) | QuestTransitionOutcome::AlreadyCommitted(_)
        ) {
            if advances_decay {
                self.states.loop_ground.invalidate();
            }
            self.refresh_quest_session(command.game_session_id, false)
                .await;
            UseDisposition::Committed
        } else {
            UseDisposition::Rejected
        };
        Ok(Some(outcome(disposition)))
    }
    async fn use_direct_world_tool(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        source: [u8; 16],
        item: &str,
        intent: &[u8],
    ) -> Option<UseOutcome> {
        use super::quest_callbacks::{native, tile};
        use crate::map::view::MapFacts;
        use oteryn_gameplay_quests::quest::world_callbacks::Position;
        use oteryn_protocol_oteryn::world_object::WorldObjectTarget;

        let map = self.bundle_map()?;
        let at = native(
            self.runtime
                .lock()
                .await
                .read_actor_position(actor)
                .ok()?
                .position(),
        )?;
        let at = Position {
            x: at.x,
            y: at.y,
            floor: at.floor,
        };
        let mut callbacks = self.callback_content().iter().filter(|callback| {
            callback
                .item_on_target
                .as_ref()
                .is_some_and(|tool| tool.item == item)
                && (callback.admits_direct_use(at) || callback.starts_resonance_chamber())
        });
        let callback = callbacks.next()?;
        if callbacks.next().is_some() {
            return Some(UseOutcome::rejected());
        }
        if !callback.admits_direct_use(at) {
            self.states.chat.push_quest_feedback(
                command.game_session_id,
                "Use on Silencer Plateau is located in the south-eastern part of Roshamuul",
            );
            return Some(UseOutcome {
                disposition: UseDisposition::TooFar,
                ..UseOutcome::rejected()
            });
        }
        let native_selector = callback.selector.native.as_ref();
        let anchor = tile(
            callback
                .selector
                .position
                .or(native_selector.map(|selector| selector.position))?,
        );
        let ordinal = u8::try_from(
            callback
                .selector
                .ordinal
                .or(native_selector.map(|selector| u16::from(selector.ordinal)))?,
        )
        .ok()?;
        let key = crate::map::view::placement_key(anchor, ordinal)?;
        let mut placement = map.overlay.base().digest().to_vec();
        placement.extend_from_slice(&key.to_be_bytes());
        let target = WorldObjectTarget {
            placement,
            expected_revision: map.facts.object_revision(key),
        };
        Some(
            self.use_quest_callback_with_tool(
                actor,
                command,
                map,
                &target,
                Some((source, intent.to_vec(), item)),
                None,
                Some(&callback.key),
                false,
            )
            .await
            .unwrap_or_else(UseOutcome::rejected),
        )
    }
}
