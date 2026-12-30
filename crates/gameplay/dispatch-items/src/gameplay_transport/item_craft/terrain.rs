//! Carried terrain tools use the existing USE_WITH map route and durable item owner.

use crate::durability::DurabilityError;
use crate::durability::item_craft::{ItemCraftRequest, gathering_roll};
use crate::durability::item_decay_retire::CorpseDecayFence;
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::terrain_tool::{GobbleProgress, TerrainMutation, TerrainScope};
use crate::foundation::{CommandId, CommandRef, ExactActorRef};
use crate::gameplay_transport::host::{ItemsHost, ItemsOwner};
use crate::gameplay_transport::item_craft::{retry_busy, write_disposition};
use crate::map::view;
use crate::map::view::{MapEntryKey, MapFacts};
use oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{
    AdmissionRefusal, UseCommand, UseOutcome,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::{
    NativeItemWeights, pinned_index,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::item_view::ItemKey;
use oteryn_gameplay_dispatch_core::gameplay_transport::session_ingress::pending_use::TerrainQuestController;
use oteryn_gameplay_world::terrain_tools;
use oteryn_gameplay_world::terrain_tools::SandDig;
use oteryn_protocol_oteryn::world_map::MapDefinition;
use oteryn_protocol_oteryn::world_object::{UseDisposition, UseIntent, UseTarget};
use oteryn_simulation_determinism::{
    DecisionOccurrenceId, GameplayDecisionRoot, deterministic_decision_u64,
};
use sha2::{Digest, Sha256};

/// CONST_ME_POFF.
pub const POFF: u16 = 3;

pub fn outcome(disposition: UseDisposition) -> UseOutcome {
    UseOutcome {
        disposition,
        ..UseOutcome::rejected()
    }
}

/// A use route that may jam a Secret Agent tool: `Busy` is a refused holder
/// checkout, so nothing was committed and the whole route is retried.
pub enum JamRouteError {
    Failed,
    Busy(crate::durability::HolderBusy),
}

pub fn checkout_failure(error: &DurabilityError) -> JamRouteError {
    oteryn_gameplay_dispatch_core::gameplay_transport::checkout_outcome(error)
        .map_or(JamRouteError::Failed, JamRouteError::Busy)
}

pub fn terrain_write_disposition(
    result: Result<Option<UseDisposition>, DurabilityError>,
) -> Result<UseDisposition, JamRouteError> {
    if let Err(error) = &result
        && let JamRouteError::Busy(holder) = checkout_failure(error)
    {
        return Err(JamRouteError::Busy(holder));
    }
    write_disposition(result).map_err(|()| JamRouteError::Failed)
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    /// Parks a Secret Agent jam just before its durable commit checks out the holder.
    pub static AGENT_JAM_BARRIER:
        std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
    pub static TERRAIN_CHECKOUT_BARRIER:
        (bool, std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>);
}

#[cfg(any(test, feature = "test-support"))]
pub async fn pause_terrain_checkout(cursor: bool) {
    if let Ok(Some(barrier)) = TERRAIN_CHECKOUT_BARRIER.try_with(|(at_cursor, barrier)| {
        (*at_cursor == cursor).then(|| std::sync::Arc::clone(barrier))
    }) {
        barrier.0.notify_one();
        barrier.1.notified().await;
    }
}

impl<H: ItemsHost> ItemsOwner<'_, '_, '_, '_, H> {
    /// Runs one jam route attempt at a time. Each attempt owns its lane permit, so a
    /// busy holder releases it before queueing FIFO; past the window the original
    /// command is parked, since nothing was committed.
    #[allow(clippy::result_unit_err)]
    pub async fn retry_jam_route(
        &self,
        mut attempt: impl AsyncFnMut() -> Result<Option<UseOutcome>, JamRouteError>,
    ) -> Result<Option<UseOutcome>, ()> {
        let budget =
            oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget::for_command(
                self.root,
            );
        loop {
            match attempt().await {
                Ok(outcome) => return Ok(outcome),
                Err(JamRouteError::Failed) => return Err(()),
                Err(JamRouteError::Busy(busy)) => {
                    if !budget
                        .retries_unavailable(AdmissionRefusal::Unavailable)
                        .await
                    {
                        oteryn_gameplay_dispatch_core::gameplay_transport::park_command(busy);
                        return Ok(Some(UseOutcome::rejected()));
                    }
                }
            }
        }
    }

    /// The consume/transform owner binds the jam to the original command and
    /// writes the replacement, recovery timer, and achievement together. A holder
    /// checkout that was refused issued nothing: `Some(HolderBusy)` lets the caller
    /// drop its lane permit and queue on the holder FIFO; `None` is an unknown outcome.
    pub async fn commit_agent_jam(
        &self,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
        command: UseCommand,
        tool: [u8; 16],
        intent: Vec<u8>,
    ) -> Result<UseOutcome, Option<crate::durability::HolderBusy>> {
        let fence = command.item_fence.ok_or(None)?;
        let native = self
            .active_generation
            .and_then(crate::content::ActiveGeneration::native_gameplay)
            .ok_or(None)?;
        let request = crate::durability::consume_transform::ConsumeTransformRequest {
            command: CommandRef::new(
                command.game_session_id,
                CommandId::new(command.command_id).map_err(|_| None)?,
            ),
            source: tool,
            target: None,
            intent,
        };
        // Every Secret Agent route converges here. Install the consume/transform
        // recovery owner before the durable writer can reach COMMIT, so a lost
        // acknowledgement is replayed from the jam receipt rather than delegated
        // to the route-specific owner (or left without an owner). No writer has
        // run yet, so a failed binding is a definitive refusal.
        if !self.bind_use_receipt_owner(
            command,
            Some(
                oteryn_gameplay_dispatch_core::gameplay_transport::session_ingress::pending_use::UseReceipt::ConsumeTransform(
                    request.intent.clone(),
                ),
            ),
        ) {
            return Ok(outcome(UseDisposition::Rejected));
        }
        let content = NativeItemWeights(native).for_admission(&self.0);
        #[cfg(any(test, feature = "test-support"))]
        if let Ok(barrier) = AGENT_JAM_BARRIER.try_with(std::sync::Arc::clone) {
            barrier.0.notify_one();
            barrier.1.notified().await;
        }
        let receipt = match self
            .root
            .jam_secret_agent_tool(
                permit,
                self.character,
                self.holder,
                fence,
                request,
                native,
                &content,
            )
            .await
        {
            Ok(receipt) => receipt,
            Err(error) => {
                if let Some(busy) =
                    oteryn_gameplay_dispatch_core::gameplay_transport::checkout_outcome(&error)
                {
                    self.mark_use_receipt(command, None);
                    return Err(Some(busy));
                }
                if oteryn_gameplay_dispatch_core::gameplay_transport::command_write::record_use_error(&error) {
                    return Err(None);
                }
                self.complete_consumable(command, UseDisposition::Rejected);
                return Ok(outcome(UseDisposition::Rejected));
            }
        };
        let Some(receipt) = receipt else {
            self.complete_consumable(command, UseDisposition::Rejected);
            return Ok(outcome(UseDisposition::Rejected));
        };
        self.complete_consumable(command, receipt.disposition);
        if receipt.fresh && receipt.disposition == UseDisposition::Committed {
            self.states
                .chat
                .push_quest_feedback(command.game_session_id, TERRAIN.jam);
        }
        Ok(outcome(receipt.disposition))
    }

    pub fn terrain_scope(&self) -> Option<TerrainScope> {
        let map = self.bundle_map()?;
        let native = self.active_generation?.native_gameplay()?;
        Some(TerrainScope {
            map_revision: crate::map::overlay::map_revision(map.overlay.base()),
            content_generation: native.source_digest(),
            reset_epoch: i64::try_from(self.reset_epoch).ok()?,
        })
    }

    /// Crystal register_actions.lua:436 shows the puff for every use on sand.
    pub fn show_sand_dig(&self, sand: Option<crate::map::overlay::TilePos>) {
        if let (Some(at), Some(map)) = (sand, self.bundle_map()) {
            map.facts.emit_movement_effect(at, POFF);
        }
    }

    #[allow(clippy::result_unit_err)]
    pub async fn use_terrain_tool(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: Option<ItemKey>,
        target: Option<ItemKey>,
    ) -> Result<Option<UseOutcome>, ()> {
        self.retry_jam_route(async || {
            self.use_terrain_tool_once(actor, command, intent, source, target)
                .await
        })
        .await
    }

    pub async fn use_terrain_tool_once(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: Option<ItemKey>,
        target: Option<ItemKey>,
    ) -> Result<Option<UseOutcome>, JamRouteError> {
        let Some(scope) = self.terrain_scope() else {
            return Ok(None);
        };
        let Some(fence) = command.item_fence else {
            return Ok(None);
        };
        let command_ref = CommandRef::new(
            command.game_session_id,
            CommandId::new(command.command_id).map_err(|_| JamRouteError::Failed)?,
        );
        let encoded = oteryn_protocol_oteryn::world_object::encode_item_use_intent(intent)
            .map_err(|_| JamRouteError::Failed)?;
        if let Some(same) = self.bundle_map().and_then(|map| {
            map.facts.naginata_pick_replay(
                *command.game_session_id.as_bytes(),
                command.command_id,
                &encoded,
            )
        }) {
            return Ok(Some(outcome(if same {
                UseDisposition::Committed
            } else {
                UseDisposition::Rejected
            })));
        }
        // Drop also invalidates a projection after a cancelled/unknown COMMIT.
        let _ground_change =
            oteryn_gameplay_dispatch_core::gameplay_transport::loop_move::GroundChange(
                intent
                    .use_with_map_item
                    .as_ref()
                    .map(|_| &self.states.loop_ground),
            );
        self.mark_use_receipt(
            command,
            Some(oteryn_gameplay_dispatch_core::gameplay_transport::session_ingress::pending_use::UseReceipt::Terrain),
        );
        let permit = match self.host.try_spell_lane_permit().await.checkout_outcome() {
            crate::durability::CheckoutOutcome::Acquired(permit) => permit,
            crate::durability::CheckoutOutcome::Busy(holder) => {
                return Err(JamRouteError::Busy(holder));
            }
            crate::durability::CheckoutOutcome::Failed(error) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::report_checkout_failure(&error);
                return Err(JamRouteError::Failed);
            }
        };
        let retry = AdmissionRetryBudget::for_command(self.root);
        let receipt = retry
            .retry_command_guard(async || {
                self.root
                    .apply_terrain_tool(
                        &permit,
                        self.character,
                        self.holder,
                        fence,
                        command_ref,
                        encoded.clone(),
                        scope.clone(),
                        None,
                    )
                    .await
            })
            .await
            .map_err(|error| checkout_failure(&error))?;
        if let Some(result) = receipt {
            // A replay may acknowledge an already-committed gobbler XP award.
            if result == UseDisposition::Committed {
                self.states.level_refresh.mark([fence.character_id]);
                if intent.use_with_map_item.is_some() {
                    self.project_thornfire_release(command, command_ref, &encoded, &permit)
                        .await
                        .map_err(|()| JamRouteError::Failed)?;
                }
                // A recovered receipt also repairs the Channel's physical projection.
                // Release the item lane before the existing snapshot owner reacquires it.
                drop(permit);
                oteryn_gameplay_dispatch_core::gameplay_transport::without_command_parking(async {
                    self.refresh_terrain_tools().await;
                    if !self.host.after_tool(actor, command).await {
                        self.states.command_ingress.queue_terrain_quest(
                            command_ref,
                            TerrainQuestController { actor, fence },
                        );
                    }
                })
                .await;
            }
            return Ok(Some(outcome(result)));
        }
        let Some(native) = self
            .active_generation
            .and_then(crate::content::ActiveGeneration::native_gameplay)
        else {
            return Ok(Some(UseOutcome::rejected()));
        };
        #[cfg(any(test, feature = "test-support"))]
        pause_terrain_checkout(false).await;
        let inventory = match self
            .root
            .checkout_item_use_inventory(self.character, self.holder, fence)
            .await
            .checkout_outcome()
        {
            crate::durability::CheckoutOutcome::Acquired(inventory) => inventory,
            crate::durability::CheckoutOutcome::Busy(busy) => {
                return Err(JamRouteError::Busy(busy));
            }
            crate::durability::CheckoutOutcome::Failed(error) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
                    "event=holder_checkout_failed error={error:?}"
                ));
                return Ok(Some(UseOutcome::rejected()));
            }
        };
        let Some(index) = native.item_index() else {
            return Ok(Some(UseOutcome::rejected()));
        };
        let tool = match intent.target {
            UseTarget::Item(_) => match source {
                Some(ItemKey::Instance(id)) => Some(id),
                _ => None,
            },
            UseTarget::ItemByDefinition(wanted) => {
                index.definition_at(wanted).and_then(|(key, revision)| {
                    inventory
                        .first_unreserved(
                            &TypedDefinitionRef {
                                family: "Item".into(),
                                production_key: key.into(),
                                revision_ref: revision.into(),
                            },
                            &[],
                        )
                        .ok()
                })
            }
            _ => None,
        };
        let Some(entry) = inventory
            .backpack
            .iter()
            .flat_map(|b| &b.entries)
            .chain(inventory.nested.iter().map(|(_, e)| e))
            .find(|e| Some(e.item.item_instance_id) == tool)
        else {
            return Ok(None);
        };
        let definition = &entry.item.definition;
        if terrain_tools::TerrainTool::from_production_key(&definition.production_key).is_none()
            || index
                .definition_ref(
                    &definition.family,
                    &definition.production_key,
                    &definition.revision_ref,
                )
                .is_none()
        {
            return Ok(None);
        }
        if !self
            .states
            .player_trades
            .physical(command.game_session_id, tool)
        {
            return Ok(Some(outcome(UseDisposition::Rejected)));
        }
        let agent_tool =
            oteryn_gameplay_dispatch_core::gameplay_transport::item_craft::rope::secret_agent_rope(
                &definition.production_key,
            );
        let ground = if agent_tool && matches!(target, Some(ItemKey::Instance(_))) {
            let map = self.bundle_map().ok_or(JamRouteError::Failed)?;
            Some(
                self.host.loop_ground_in_lane(&permit,
                    map.overlay.base(),
                    index,
                )
                .await
                .map_err(|error| match error {
                    oteryn_gameplay_dispatch_core::gameplay_transport::loop_move::LaneGroundError::HolderBusy(busy) => {
                        JamRouteError::Busy(busy)
                    }
                    oteryn_gameplay_dispatch_core::gameplay_transport::loop_move::LaneGroundError::Unavailable => JamRouteError::Failed,
                })?,
            )
        } else {
            None
        };
        let mut mutation = {
            let mut runtime = self.runtime.lock().await;
            let mut states = self.states.spell_states.lock().await;
            if runtime.binding().world_id() != self.world_id
                || runtime.binding().channel_id() != Some(self.channel_id)
                || pinned_index(&runtime, self.active_generation).is_none()
                || !runtime
                    .player_control_facts(actor, command.game_session_id)
                    .is_ok_and(|f| f.control_loss.is_none())
                || states.is_dead(actor)
                || !states.spell_idle(&runtime, actor, command.game_session_id)
            {
                return Ok(Some(outcome(UseDisposition::Rejected)));
            }
            let Some(at) =
                oteryn_gameplay_dispatch_core::gameplay_transport::bundle_map_position::bundle_map_position(&mut runtime, self.movement_cells(), actor)
            else {
                return Ok(Some(outcome(UseDisposition::NothingToUse)));
            };
            let facts = at.map.facts.pinned();
            let map = oteryn_gameplay_dispatch_core::gameplay_transport::world_map::MapViewSource {
                overlay: ground
                    .as_ref()
                    .map_or(&at.map.overlay, |ground| ground.overlay()),
                facts: &facts,
                content_generation: at.content_generation,
                reset_epoch: self.reset_epoch,
            };
            let resolved = intent.use_with_map_item.as_ref().and_then(|intent| {
                oteryn_gameplay_dispatch_core::gameplay_transport::item_craft::rope::terrain_target(
                    &map, intent, target,
                )
                .ok()
            });
            let Some((pos, key)) = resolved.filter(|(_, key)| agent_tool || key.is_some()) else {
                return Ok(Some(outcome(UseDisposition::StaleState)));
            };
            if i16::from(pos.floor) != at.at.floor
                || at.at.x.abs_diff(i32::from(pos.x)) > 1
                || at.at.y.abs_diff(i32::from(pos.y)) > 1
            {
                return Ok(Some(outcome(UseDisposition::TooFar)));
            }
            if oteryn_gameplay_dispatch_core::gameplay_transport::item_craft::rope::agent_tool_jams(
                command,
                &definition.production_key,
                entry.item.item_instance_id,
            ) {
                drop((states, runtime));
                return self
                    .commit_agent_jam(&permit, command, entry.item.item_instance_id, encoded)
                    .await
                    .map(Some)
                    .map_err(|busy| busy.map_or(JamRouteError::Failed, JamRouteError::Busy));
            }
            let Some(key) = key else {
                return Ok(Some(outcome(UseDisposition::NothingToUse)));
            };
            let Ok(Some(tile)) = view::compose_tile(&at.map.overlay, &facts, pos) else {
                return Ok(Some(UseOutcome::rejected()));
            };
            let Some(map_entry) = tile
                .entries
                .iter()
                .find(|e| e.source.key() == MapEntryKey::Base(key))
            else {
                return Ok(Some(UseOutcome::rejected()));
            };
            let before = map_entry.facts;
            if facts.house_tile(pos)
                || before.pickupable
                || before.count != 1
                || before.sub_type != 0
            {
                return Ok(Some(outcome(UseDisposition::NothingToUse)));
            }
            let MapDefinition::Item(reference) = before.definition else {
                return Ok(Some(outcome(UseDisposition::NothingToUse)));
            };
            let Some(target) =
                oteryn_gameplay_dispatch_core::gameplay_transport::item_look::typed_definition(
                    index, reference,
                )
            else {
                return Ok(Some(UseOutcome::rejected()));
            };
            let Some(state) = target
                .production_key
                .strip_prefix("oteryn:item.tibia.i")
                .and_then(|s| s.parse().ok())
            else {
                return Ok(Some(outcome(UseDisposition::NothingToUse)));
            };
            // The daily projector creates slime only on these dungeon ground entries.
            // Carrying the tool never authorizes unrelated map appearances or positions.
            if definition.production_key == TERRAIN.slime_tool
                && (!(crate::map::daily::FUNGUS_X.0..=crate::map::daily::FUNGUS_X.1)
                    .contains(&pos.x)
                    || !(crate::map::daily::FUNGUS_Y.0..=crate::map::daily::FUNGUS_Y.1)
                        .contains(&pos.y)
                    || pos.floor != crate::map::daily::FUNGUS_FLOOR
                    || before.terrain_kind
                        != Some(oteryn_world_bundle::bundle::TerrainKind::Ground)
                    || view::placement_of(key).is_none_or(|(_, ordinal)| ordinal != 0))
            {
                return Ok(Some(outcome(UseDisposition::NothingToUse)));
            }
            let Some(action) = at.map.facts.terrain_tool_action(key) else {
                return Ok(Some(outcome(UseDisposition::NothingToUse)));
            };
            // Crystal stamps action ids at startup. Never override an existing
            // binding or apply the ground action to a stacked object.
            let action = action.or_else(|| {
                (state == terrain_tools::SAND
                    && view::placement_of(key).is_some_and(|(_, ordinal)| ordinal == 0)
                    && TERRAIN.marked_sand.contains(&(pos.x, pos.y, pos.floor)))
                .then_some(terrain_tools::MARKED_SAND_ACTION)
            });
            if state == TERRAIN.rock
                && action == Some(TERRAIN.action)
                && pos
                    == (crate::map::overlay::TilePos {
                        x: TERRAIN.x,
                        y: TERRAIN.y,
                        floor: TERRAIN.floor,
                    })
                && definition.production_key == TERRAIN.pick
            {
                // The source's shared six-hit counter belongs to this Channel map,
                // not to a Character's durable quest tracks. Command replay lives
                // beside the map projection so it cannot deal physical damage twice.
                let digest = Sha256::new()
                    .chain_update(b"oteryn:naginata-pick:v1")
                    .chain_update(command.game_session_id.as_bytes())
                    .chain_update(command.command_id.to_be_bytes())
                    .finalize();
                let mut occurrence = [0; 16];
                occurrence.copy_from_slice(&digest[..16]);
                let draw = deterministic_decision_u64(
                    &GameplayDecisionRoot::from_bytes(
                        runtime.content_pin().server_artifact_digest(),
                    ),
                    DecisionOccurrenceId::from_bytes(occurrence),
                    "quest.naginata.pick_damage",
                    0,
                )
                .map_err(|_| JamRouteError::Failed)?;
                let rolled =
                    crate::spell::uniform_draw(draw, TERRAIN.damage_min, TERRAIN.damage_max);
                let damage = states
                    .get(&runtime, actor, command.game_session_id)
                    .and_then(|state| {
                        state.equipped_element_protection(
                            crate::content::ReferenceResistanceKind::Physical,
                        )
                    })
                    .and_then(|protection| {
                        oteryn_gameplay_items::equipment_effects::apply_protection(
                            rolled, protection,
                        )
                    })
                    .unwrap_or(rolled);
                let damage = u32::try_from(damage).map_err(|_| JamRouteError::Failed)?;
                let committed = at.map.facts.apply_naginata_pick(
                    key,
                    facts.object_revision(key),
                    before,
                    *command.game_session_id.as_bytes(),
                    command.command_id,
                    &encoded,
                    || {
                        states
                            .apply_creature_damage_native(
                                &runtime,
                                actor,
                                command.game_session_id,
                                damage,
                                crate::foundation::owner_timer::SemanticTimeMicros::from_micros(
                                    self.owner_now().get(),
                                ),
                            )
                            .is_some()
                    },
                );
                if committed {
                    at.map.facts.emit_movement_effect(pos, 3);
                }
                return Ok(Some(outcome(if committed {
                    UseDisposition::Committed
                } else {
                    UseDisposition::Rejected
                })));
            }
            let sand = if state == terrain_tools::SAND
                && terrain_tools::is_shovel(&definition.production_key)
            {
                let Some(roll) = gathering_roll(
                    native.source_digest(),
                    command.game_session_id,
                    command.command_id,
                    &encoded,
                ) else {
                    return Ok(Some(UseOutcome::rejected()));
                };
                // The shared draw is 1..=100_000; Crystal rolls 1..=100.
                Some(terrain_tools::dig_sand(roll.div_ceil(1000), action))
            } else {
                None
            };
            if let Some(found @ (SandDig::Scarab | SandDig::Nothing)) = sand {
                // Nothing durable changes. The roll belongs to the command, so sending it
                // again cannot buy another one.
                if found == SandDig::Scarab {
                    let _ = self.host.spawn_creature(
                        &mut runtime,
                        TERRAIN.sand_creature,
                        crate::foundation::MovementLocalPosition {
                            x: i32::from(pos.x),
                            y: i32::from(pos.y),
                            floor: -i16::from(pos.floor),
                        },
                    );
                }
                at.map.facts.emit_movement_effect(pos, POFF);
                return Ok(Some(outcome(UseDisposition::Committed)));
            }
            let binding = if sand == Some(SandDig::Coin) {
                terrain_tools::sand_coin_binding()
            } else {
                let catalogue = terrain_tools::crystal_core_bindings();
                let Some(plan) = terrain_tools::dispatch(
                    &catalogue,
                    &definition.production_key,
                    state,
                    action,
                    0,
                ) else {
                    return Ok(Some(outcome(UseDisposition::NothingToUse)));
                };
                plan.binding.clone()
            };
            // Sand that stays sand adds no new state to qualify.
            for state in std::iter::once(binding.transformed)
                .chain(binding.decay.iter().map(|s| s.state))
                .filter(|after| *after != state)
            {
                let key = format!("oteryn:item.tibia.i{state}");
                if index
                    .definition_ref("Item", &key, &target.revision_ref)
                    .is_none()
                {
                    return Ok(Some(outcome(UseDisposition::NothingToUse)));
                }
            }
            let mut placement = at.map.overlay.base().digest().to_vec();
            placement.extend_from_slice(&key.to_be_bytes());
            (
                TerrainMutation {
                    quest_catalogue: None,
                    tool: entry.item.item_instance_id,
                    tool_key: definition.production_key.clone(),
                    tool_revision: definition.revision_ref.clone(),
                    placement,
                    expected_revision: i64::try_from(facts.object_revision(key))
                        .map_err(|_| JamRouteError::Failed)?,
                    before: state,
                    after: binding.transformed,
                    decay: binding
                        .decay
                        .iter()
                        .map(|state| {
                            i64::try_from(state.after.as_millis())
                                .map(|after| (state.state, after))
                                .map_err(|_| JamRouteError::Failed)
                        })
                        .collect::<Result<_, _>>()?,
                },
                binding.yield_item,
                sand.map(|_| pos),
            )
        };
        if let Some(catalogue) = &self.quest_catalogue {
            mutation.0.bind_quest_credit(catalogue);
        }
        let quest_credit = mutation.0.quest_catalogue.is_some();
        let mut quest_slot = if quest_credit {
            Some(self.revision_sequencer.acquire(fence.character_id).await)
        } else {
            None
        };
        let soil = mutation
            .0
            .tool_key
            .strip_prefix("oteryn:item.tibia.i")
            .and_then(|id| id.parse::<u16>().ok())
            .and_then(|soil| {
                u16::try_from(mutation.0.before)
                    .ok()
                    .and_then(|target| oteryn_gameplay_items::elemental_soil::charge(soil, target))
            });
        if soil.is_some() || mutation.1.is_some() {
            let tool = mutation.0.tool;
            let after = u16::try_from(mutation.0.after).map_err(|_| JamRouteError::Failed)?;
            let request = ItemCraftRequest {
                command: command_ref,
                source: tool,
                tool: if soil.is_some() { None } else { Some(tool) },
                ingredient: None,
                station: None,
                intent: encoded,
                gathering: Some(crate::durability::item_craft::GatheringCraft {
                    scope,
                    mutation: mutation.0,
                    fishing_credit: None,
                    attempt: soil.unwrap_or(oteryn_gameplay_items::fishing::GatheringAttempt {
                        after: Some(after),
                        yield_item: mutation
                            .1
                            .map(u16::try_from)
                            .transpose()
                            .map_err(|_| JamRouteError::Failed)?,
                        consumes_bait: false,
                    }),
                }),
                enchanting: None,
            };
            let weights = NativeItemWeights(native).for_admission(&self.0);
            self.mark_use_receipt(
                command,
                Some(oteryn_gameplay_dispatch_core::gameplay_transport::session_ingress::pending_use::UseReceipt::Craft),
            );
            let result = retry_busy(&retry, async || {
                self.root
                    .craft_item(
                        &permit,
                        self.character,
                        self.holder,
                        fence,
                        request.clone(),
                        native,
                        &weights,
                        false,
                    )
                    .await
            })
            .await;
            if let Some(slot) = quest_slot.as_mut() {
                slot.observe_endgame_progression();
            }
            drop(quest_slot);
            let result = terrain_write_disposition(result)?;
            drop(permit);
            if result == UseDisposition::Committed {
                self.show_sand_dig(mutation.2);
                self.refresh_terrain_tools().await;
                if quest_credit {
                    self.host
                        .refresh_quest_session(command.game_session_id, false)
                        .await;
                }
            }
            return Ok(Some(outcome(result)));
        }
        let sand = mutation.2;
        let mutation = mutation.0;
        // The lane remains held until durable acknowledgement. The next clock/read recovers an
        // ambiguous commit from the same rows, so no speculative runtime mutation occurs.
        let result = if mutation.tool_key == TERRAIN.slime_tool {
            use crate::durability::character_progression::ExperienceAwardRequest;
            use crate::durability::terrain_tool::TerrainExperience;
            use crate::durability::terrain_tool::voice_experience_occurrence;
            let Some(binding) = self.progression_binding(command.game_session_id) else {
                return Ok(Some(outcome(UseDisposition::Rejected)));
            };
            let mut slot = self.revision_sequencer.acquire(fence.character_id).await;
            let Some(mut xp_fence) = self
                .current_quest_fence_durable(command.game_session_id)
                .await
                .map_err(|error| checkout_failure(&error))?
            else {
                return Ok(Some(outcome(UseDisposition::Rejected)));
            };
            #[cfg(any(test, feature = "test-support"))]
            pause_terrain_checkout(true).await;
            xp_fence.expected_character_revision = match slot
                .checkout_cursor(self.root, self.character)
                .await
                .checkout_outcome()
            {
                crate::durability::CheckoutOutcome::Acquired(revision) => revision,
                crate::durability::CheckoutOutcome::Busy(busy) => {
                    return Err(JamRouteError::Busy(busy));
                }
                crate::durability::CheckoutOutcome::Failed(error) => {
                    oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
                        "event=holder_checkout_failed error={error:?}"
                    ));
                    return Err(JamRouteError::Failed);
                }
            };
            let progress = std::sync::Arc::new(std::sync::OnceLock::new());
            let experience = Box::new(TerrainExperience {
                progress: std::sync::Arc::clone(&progress),
                fence: xp_fence,
                request: ExperienceAwardRequest {
                    occurrence: voice_experience_occurrence(command_ref)
                        .map_err(|_| JamRouteError::Failed)?,
                    amount: oteryn_simulation_determinism::ExactI64::new(20),
                    context: binding.context.clone(),
                    policy_revision: binding.policy_revision.clone(),
                    reward_revision: binding.reward_revision.clone(),
                    policy: binding.policy.clone(),
                },
            });
            let durable = self
                .root
                .apply_terrain_tool_with_experience(
                    &permit,
                    self.character,
                    self.holder,
                    fence,
                    command_ref,
                    encoded,
                    scope,
                    Some(mutation),
                    Some(experience),
                )
                .await;
            // Reload after success or an unknown outcome: an ambiguous commit may
            // already have advanced CharacterRevision with the terrain receipt.
            slot.observe_endgame_progression();
            let result = terrain_write_disposition(durable)?;
            if result == UseDisposition::Committed {
                self.states.level_refresh.mark([fence.character_id]);
                if let Some(speech) = &TERRAIN.gobble
                    && let Some(progress) = progress.get()
                {
                    drop(slot);
                    let runtime = self.runtime.lock().await;
                    for line in speech.lines(*progress) {
                        self.states.chat.publish_quest_speech(
                            &runtime,
                            actor,
                            command.game_session_id,
                            line,
                        );
                    }
                }
            }
            result
        } else {
            let durable = retry_busy(&retry, async || {
                self.root
                    .apply_terrain_tool(
                        &permit,
                        self.character,
                        self.holder,
                        fence,
                        command_ref,
                        encoded.clone(),
                        scope.clone(),
                        Some(mutation.clone()),
                    )
                    .await
            })
            .await;
            if let Some(slot) = quest_slot.as_mut() {
                slot.observe_endgame_progression();
            }
            terrain_write_disposition(durable)?
        };
        drop(quest_slot);
        drop(permit);
        if result == UseDisposition::Committed {
            self.show_sand_dig(sand);
            oteryn_gameplay_dispatch_core::gameplay_transport::without_command_parking(async {
                self.refresh_terrain_tools().await;
                if quest_credit {
                    self.host
                        .refresh_quest_session(command.game_session_id, false)
                        .await;
                } else if !self.host.after_tool(actor, command).await {
                    self.states
                        .command_ingress
                        .queue_terrain_quest(command_ref, TerrainQuestController { actor, fence });
                }
            })
            .await;
        }
        Ok(Some(outcome(result)))
    }

    /// Shows a committed tool use on the map. The use itself may have been a first attempt
    /// that is not allowed to wait for the store, and its time may be used up: the change is
    /// already stored, so its picture gets its own turn and time. Without it a freshly dug
    /// hole stays closed until the clock reads the rows again.
    pub async fn refresh_terrain_tools(&self) {
        use oteryn_gameplay_dispatch_core::gameplay_transport as core;
        let shown = core::detect_parked_command(core::with_fresh_command_window(async {
            let budget = AdmissionRetryBudget::for_command(self.root);
            loop {
                let Err(_busy) =
                    core::detect_parked_command(self.refresh_terrain_tools_inner()).await
                else {
                    return true;
                };
                if !budget
                    .retries_unavailable(AdmissionRefusal::Unavailable)
                    .await
                {
                    return false;
                }
            }
        }))
        .await;
        if !matches!(shown, Ok(true)) {
            core::operator_event("event=terrain_refresh_deferred");
        }
    }

    /// The clock's own reading of the same rows, in its background turn.
    pub async fn refresh_terrain_tools_on_clock(&self) {
        self.root
            .with_background_operation(self.refresh_terrain_tools_inner())
            .await;
    }

    pub async fn refresh_terrain_tools_inner(&self) {
        if !self.host.refresh_cake_world_map().await {
            return;
        }
        let Some(scope) = self.terrain_scope() else {
            return;
        };
        let Some(permit) = self.host.queued_spell_lane_permit().await else {
            return;
        };
        let fence = {
            let runtime = self.runtime.lock().await;
            if runtime.binding().world_id() != self.world_id
                || runtime.binding().channel_id() != Some(self.channel_id)
            {
                return;
            }
            let Ok(owner) = runtime.owner_fence() else {
                return;
            };
            CorpseDecayFence {
                runtime_scope: runtime.binding().runtime_scope(),
                scope_ownership_generation: owner.generation(),
            }
        };
        let looked = if self.root.has_read_connections() {
            self.root
                .terrain_tool_look(&permit, self.character, self.holder, fence, scope.clone())
                .await
        } else {
            Ok(None)
        };
        let read = match looked {
            Ok(Some(rows)) => Ok(rows),
            _ => {
                self.root
                    .terrain_tool_snapshot(&permit, self.character, self.holder, fence, scope)
                    .await
            }
        };
        let rows = match read {
            Ok(rows) => rows,
            Err(error) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::flag_checkout(
                    oteryn_gameplay_dispatch_core::gameplay_transport::command_write::repeat_cancelled_read(error),
                );
                return;
            }
        };
        let runtime = self.runtime.lock().await;
        if !runtime
            .owner_fence()
            .is_ok_and(|owner| owner.generation() == fence.scope_ownership_generation)
        {
            return;
        }
        let Some(map) = self.bundle_map() else {
            return;
        };
        let Some(native) = self
            .active_generation
            .and_then(crate::content::ActiveGeneration::native_gameplay)
        else {
            return;
        };
        let Some(index) = native.item_index() else {
            return;
        };
        let skinning_replacements: std::collections::BTreeSet<_> = self
            .host
            .callback_content()
            .iter()
            .filter_map(|callback| {
                let after = callback.item_on_target.as_ref()?.target_replacement?;
                let target = callback.skinning_target()?;
                let key = oteryn_world_bundle::bundle::placement_key(
                    target.position.floor,
                    target.position.x,
                    target.position.y,
                    target.ordinal,
                )?;
                Some((key, u32::from(after)))
            })
            .collect();
        // Every changed map object stands alone: one that cannot be shown (its tile was hidden
        // or replaced today) must not keep the later ones, such as a freshly dug hole, closed.
        for row in rows {
            if row.placement.len() != 40 || row.placement[..32] != map.overlay.base().digest()[..] {
                continue;
            }
            let Ok(bytes) = row.placement[32..].try_into() else {
                continue;
            };
            let key = u64::from_be_bytes(bytes);
            if oteryn_gameplay_items::event_planting::world_change_item_source(key).is_some() {
                let (Ok(revision), Ok(appearance)) =
                    (u64::try_from(row.revision), u16::try_from(row.item))
                else {
                    continue;
                };
                if map
                    .facts
                    .install_world_change_harvest_state(key, revision, appearance)
                    != Some(true)
                {
                    continue;
                }
                continue;
            }
            let Some((pos, _)) = view::placement_of(key) else {
                continue;
            };
            if let (Ok(appearance), Ok(revision), Some(data)) = (
                u16::try_from(row.item),
                u64::try_from(row.revision),
                oteryn_gameplay_world_change::phase::membership(),
            ) && data.station((pos.x, pos.y, -pos.floor), appearance)
                && let Some(after) = map.facts.quest_callback_replacement(key, appearance)
            {
                if !map
                    .facts
                    .install_gathering_state(key, revision, after, Some(after))
                {
                    continue;
                }
                continue;
            }
            let facts = map.facts.pinned();
            let Some(tile) = view::compose_tile(&map.overlay, &facts, pos).ok().flatten() else {
                continue;
            };
            if row.item == 0 && facts.base_hidden(key) {
                continue;
            }
            let Some(entry) = tile
                .entries
                .iter()
                .find(|e| e.source.key() == MapEntryKey::Base(key))
            else {
                continue;
            };
            // Map-authored plants may be Terrain; the pinned palette owns each successor.
            // A quest's authored replacement is projected the same way, on a fresh USE
            // and during recovery.
            if skinning_replacements.contains(&(key, row.item))
                || TERRAIN.terrain.contains(&row.item)
                || u16::try_from(row.item)
                    .ok()
                    .and_then(oteryn_gameplay_world_change::fishing::site_for_appearance)
                    .is_some_and(|site| site.admits_placement(key))
            {
                let Some(after) = u16::try_from(row.item)
                    .ok()
                    .and_then(|appearance| map.facts.quest_callback_replacement(key, appearance))
                else {
                    continue;
                };
                let Ok(revision) = u64::try_from(row.revision) else {
                    continue;
                };
                if !map
                    .facts
                    .install_gathering_state(key, revision, entry.facts, Some(after))
                {
                    continue;
                }
                continue;
            }
            let MapDefinition::Item(reference) = entry.facts.definition else {
                continue;
            };
            let Some(definition) =
                oteryn_gameplay_dispatch_core::gameplay_transport::item_look::typed_definition(
                    index, reference,
                )
            else {
                continue;
            };
            if row.item == 0 {
                if !map.facts.install_gathering_state(
                    key,
                    u64::try_from(row.revision).unwrap_or(0),
                    entry.facts,
                    None,
                ) {
                    continue;
                }
                continue;
            }
            let Some(reference) = index.definition_ref(
                "Item",
                &format!("oteryn:item.tibia.i{}", row.item),
                &definition.revision_ref,
            ) else {
                continue;
            };
            let Ok(revision) = u64::try_from(row.revision) else {
                continue;
            };
            let after = view::EntryFacts {
                definition: MapDefinition::Item(reference),
                appearance_id: u16::try_from(row.item).unwrap_or(0),
                blocks_projectile: native
                    .item_policy_for_source_id(row.item)
                    .and_then(|policy| policy.record().attributes.blocks_projectile)
                    .unwrap_or(entry.facts.blocks_projectile),
                ..entry.facts
            };
            let gathering = TERRAIN.gathering.contains(&row.item);
            if gathering {
                let Some(policy) = native
                    .item_policy_for_source_id(row.item)
                    .map(|p| p.record())
                else {
                    continue;
                };
                let crate::content::ReferenceItemField::Known(physical) =
                    &policy.semantics.physical
                else {
                    continue;
                };
                let crate::content::ReferenceItemField::Known(pickupable) = physical.pickupable
                else {
                    continue;
                };
                let Some(blocks_projectile) = policy.attributes.blocks_projectile else {
                    continue;
                };
                let after = view::EntryFacts {
                    pickupable,
                    blocks_projectile,
                    ..after
                };
                if !map
                    .facts
                    .install_gathering_state(key, revision, entry.facts, Some(after))
                {
                    continue;
                }
            } else if !map.facts.install_terrain_state(key, revision, after) {
                continue;
            }
        }
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TerrainContent {
    pub jam: &'static str,
    pub slime_tool: &'static str,
    pub pick: &'static str,
    /// Crystal 201189f8 data-global/startup/tables/item_unmovable.lua:184.
    pub marked_sand: Vec<(u16, u16, i8)>,
    pub sand_creature: &'static str,
    pub rock: u32,
    pub action: u16,
    pub x: u16,
    pub y: u16,
    pub floor: i8,
    pub damage_min: i64,
    pub damage_max: i64,
    pub terrain: Vec<u32>,
    pub gathering: Vec<u32>,
    /// What a player says over the slime fungus of Their Master's Voice.
    #[serde(default)]
    pub gobble: Option<GobbleSpeech>,
}

/// Crystal data-global/lib/quests/their_masters_voice.lua:124-146, in speaking order.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GobbleSpeech {
    /// Every gobble.
    pub gobbled: String,
    /// The gobble that qualifies the player for this period.
    pub qualified: String,
    /// The gobble that calls the first servant wave.
    pub wave_called: String,
}

impl GobbleSpeech {
    fn lines(&self, progress: GobbleProgress) -> impl Iterator<Item = &str> {
        [
            (true, &self.gobbled),
            (progress.qualified, &self.qualified),
            (progress.wave_called, &self.wave_called),
        ]
        .into_iter()
        .filter_map(|(spoken, line)| spoken.then_some(line.as_str()))
    }

    fn valid(&self) -> bool {
        [&self.gobbled, &self.qualified, &self.wave_called]
            .into_iter()
            .all(|line| crate::durability::chat_text::ChatText::parse(line).is_ok())
    }
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static TERRAIN: std::sync::LazyLock<TerrainContent> = std::sync::LazyLock::new(|| {
    let content: TerrainContent = serde_json::from_str(include_str!(
        "../../../../../../content/interactions/terrain-use.json"
    ))
    .expect("invalid interactions/terrain-use content");
    assert!(
        content.damage_min <= content.damage_max
            && content.gobble.as_ref().is_none_or(GobbleSpeech::valid)
            && crate::map::daily::FUNGUS_X.0 <= crate::map::daily::FUNGUS_X.1
            && crate::map::daily::FUNGUS_Y.0 <= crate::map::daily::FUNGUS_Y.1
    );
    content
});

#[test]
pub fn load_terrain_content() {
    assert!(!TERRAIN.jam.is_empty());
}

#[test]
fn a_gobble_speaks_only_the_lines_that_it_reached() -> Result<(), serde_json::Error> {
    let speech: GobbleSpeech =
        serde_json::from_str(r#"{"gobbled":"munch","qualified":"grip","wave_called":"rise"}"#)?;
    assert!(speech.valid());
    let spoken = |qualified, wave_called| {
        speech
            .lines(GobbleProgress {
                qualified,
                wave_called,
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(spoken(false, false), ["munch"]);
    assert_eq!(spoken(true, false), ["munch", "grip"]);
    assert_eq!(spoken(false, true), ["munch", "rise"]);
    assert_eq!(spoken(true, true), ["munch", "grip", "rise"]);
    Ok(())
}
