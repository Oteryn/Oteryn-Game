//! Carried rope climbs a rope spot or pulls through a resolved open hole.
use super::*;
use crate::content::{LogicalCell, NativeEntryMovementCells};
use crate::foundation::{ChannelRuntimeV1, MovementLocalPosition};
use crate::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_simulation_determinism::SemanticTimeMicros;

#[path = "rope_pull.rs"]
mod pull;
pub(in crate::gameplay_transport) use pull::is_hole;

#[cfg(test)]
tokio::task_local! {
    /// Parks one USE as it reaches the rope handler, after the earlier USE handlers.
    pub(in crate::gameplay_transport) static ROPE_TOOL_ENTERED:
        std::cell::RefCell<Option<std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>>>;
}

#[cfg(test)]
tokio::task_local! {
    /// Makes the instance-target probe exhaust its private retry window once. The
    /// command-level holder FIFO must then re-run the real route.
    pub(in crate::gameplay_transport) static ROPE_INSTANCE_PROBE_BUSY: std::cell::Cell<bool>;
}

#[cfg(test)]
tokio::task_local! {
    /// Drops the reply after a rope pull's durable item relocation commits.
    pub(in crate::gameplay_transport) static ROPE_PULL_LOST_ACK: ();
}

pub(in crate::gameplay_transport) enum RopeUseError {
    Preflight,
    /// The holder stayed busy for the whole command window; nothing was committed.
    HolderBusy(crate::gameplay_transport::HolderBusy),
    OutcomeUnknown,
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// The climb of a rope spot from the memory of the Channel. The rope is looked for in the
    /// copy of the carried items, and nothing is spent. `None`: nothing has happened, and the
    /// rope owner decides: another target, a hole, or a tool that can jam.
    pub(in crate::gameplay_transport) async fn climb_from_memory(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        fence: crate::durability::item_transfer::CurrentCharacterItemFence,
        intent: &UseIntent,
        (source, target): (Option<ItemKey>, Option<ItemKey>),
    ) -> Option<UseOutcome> {
        use crate::gameplay_transport::{composed_admission::current_item_actor, quest_callbacks};
        let session = command.game_session_id;
        let map = self.bundle_map()?;
        let native = self.active_generation?.native_gameplay()?;
        let map_target = intent.use_with_map_item.as_ref()?;
        let index = {
            let runtime = self.runtime.lock().await;
            let facts = map.facts.pinned();
            let view = crate::gameplay_transport::world_map::MapViewSource {
                overlay: &map.overlay,
                facts: &facts,
                content_generation: runtime.content_pin().client_artifact_digest(),
                reset_epoch: self.reset_epoch,
            };
            let (spot, placement) = terrain_target(&view, map_target, target).ok()?;
            if !is_rope_spot(&map.overlay, &facts, spot)
                || quest_callbacks::claims_use(self, map, spot, placement?)
            {
                return None;
            }
            pinned_index(&runtime, self.active_generation)?
        };
        let (journal, saved) = self.journal_of(&fence)?;
        // The rope that lies in the bag now, and its item.
        let rope = |carried: &crate::durability::item_use::ItemUseInventory| {
            let (definition, tool) = carried_rope(carried, index, intent, source)?;
            (!secret_agent_rope(&definition.production_key)
                && native
                    .item_policy(&definition.production_key, &definition.revision_ref)
                    .is_some())
            .then_some(tool)
        };
        rope(&*self.carried_copy(journal, saved, fence).await?)?;
        let permit = Box::pin(self.queued_spell_lane_permit()).await?;
        if !self.refresh_pvp_locks_for_use(actor, session).await {
            return None;
        }
        let mut runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        if !current_item_actor(&runtime, &states, actor, fence) {
            return None;
        }
        let tool = rope(&*journal.carried(saved)?)?;
        if !self.states.player_trades.physical(session, Some(tool)) {
            return Some(UseOutcome::rejected());
        }
        let now = self.owner_now();
        let turn = rope_in_channel(
            &mut runtime,
            &mut states,
            self.movement_cells(),
            actor,
            command,
            intent,
            target,
            self.reset_epoch,
            now,
            None,
            Some(&self.states),
            || false,
        );
        let disposition = match turn {
            RopeTurn::Refused(UseDisposition::NothingToUse)
            | RopeTurn::Jam
            | RopeTurn::Hole { .. } => return None,
            RopeTurn::Refused(disposition) => disposition,
            RopeTurn::Moved { origin, revision } => {
                self.climbed(
                    &permit,
                    (actor, session),
                    (states, runtime),
                    (origin, revision),
                )
                .await;
                drop(permit);
                let _ = self.settle_step_publications(actor, session).await;
                UseDisposition::Committed
            }
        };
        Some(UseOutcome {
            disposition,
            ..UseOutcome::rejected()
        })
    }

    /// The end of a committed climb: the doorway that the actor left closes.
    async fn climbed(
        &self,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
        (actor, session): (ExactActorRef, crate::foundation::GameSessionId),
        (states, runtime): (
            tokio::sync::MutexGuard<'_, ChannelSpellStates>,
            tokio::sync::MutexGuard<'_, ChannelRuntimeV1>,
        ),
        (origin, revision): (MovementLocalPosition, u64),
    ) {
        self.states.chat.close_out_of_range(&runtime, session);
        let committed = runtime
            .read_actor_position(actor)
            .ok()
            .filter(|at| at.revision() == revision);
        let doorway = self.departed_doorway(origin);
        drop((states, runtime));
        if !matches!(
            self.close_departed_door(permit, actor, session, doorway, revision)
                .await,
            Ok(super::super::paced_movement::special_movement::DoorClose::Done)
        ) && let Some(committed) = committed
        {
            // Keyed by the committed climb; settled after the lane is released.
            self.defer_departed_door(actor, session, doorway, committed)
                .await;
        }
    }

    /// One retry point: a lane-held attempt that met a busy holder committed nothing,
    /// releases the lane and queues the whole command through the holder FIFO.
    pub(in crate::gameplay_transport) async fn use_rope_tool(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: Option<ItemKey>,
        target: Option<ItemKey>,
    ) -> Result<Option<UseOutcome>, RopeUseError> {
        #[cfg(test)]
        if let Ok(Some(barrier)) = ROPE_TOOL_ENTERED.try_with(std::cell::RefCell::take) {
            barrier.0.notify_one();
            barrier.1.notified().await;
        }
        let budget = crate::gameplay_transport::AdmissionRetryBudget::for_command(self.root);
        loop {
            let mut pulled = None;
            match self
                .use_rope_tool_once(actor, command, intent, source, target, &mut pulled)
                .await
            {
                Err(RopeUseError::HolderBusy(busy)) => {
                    if !budget
                        .retries_unavailable(AdmissionRefusal::Unavailable)
                        .await
                    {
                        #[cfg(test)]
                        let _ = ROPE_INSTANCE_PROBE_BUSY.try_with(|busy| busy.set(false));
                        return Err(RopeUseError::HolderBusy(busy));
                    }
                }
                Ok(Some(outcome)) if outcome.disposition == UseDisposition::Committed => {
                    // A departed-door close deferred by a busy holder settles here, the
                    // pulled player's included: each gets its own holder FIFO ticket.
                    let _ = self
                        .settle_step_publications(actor, command.game_session_id)
                        .await;
                    if let Some((pulled, session)) = pulled {
                        let _ = self.settle_step_publications(pulled, session).await;
                    }
                    return Ok(Some(outcome));
                }
                result => return result,
            }
        }
    }

    async fn use_rope_tool_once(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: Option<ItemKey>,
        target: Option<ItemKey>,
        pulled: &mut Option<(ExactActorRef, crate::foundation::GameSessionId)>,
    ) -> Result<Option<UseOutcome>, RopeUseError> {
        #[cfg(test)]
        if matches!(
            ROPE_INSTANCE_PROBE_BUSY.try_with(std::cell::Cell::get),
            Ok(true)
        ) {
            return Err(RopeUseError::HolderBusy(
                crate::gameplay_transport::HolderBusy::for_test(),
            ));
        }
        let Some(fence) = command.item_fence else {
            return Ok(None);
        };
        let Some(native) = self
            .active_generation
            .and_then(crate::content::ActiveGeneration::native_gameplay)
        else {
            return Ok(None);
        };
        // A definition-selected tool can be classified before the fenced read.
        // A non-rope must reach its own handler even when the item fence is stale.
        if let UseTarget::ItemByDefinition(wanted) = intent.target
            && !native
                .item_index()
                .and_then(|index| index.definition_at(wanted))
                .is_some_and(|(key, _)| rope_definition(key))
        {
            return Ok(None);
        }
        let Some(map) = self.bundle_map() else {
            return Ok(None);
        };
        let permit = match self.try_spell_lane_permit().await.checkout_outcome() {
            crate::gameplay_transport::CheckoutOutcome::Acquired(permit) => permit,
            crate::gameplay_transport::CheckoutOutcome::Busy(holder) => {
                return Err(RopeUseError::HolderBusy(holder));
            }
            crate::gameplay_transport::CheckoutOutcome::Failed(error) => {
                crate::gameplay_transport::report_checkout_failure(&error);
                return Err(RopeUseError::Preflight);
            }
        };
        let inventory = self
            .root
            .read_item_use_inventory(self.character, self.holder, fence)
            .await
            .map_err(|error| match error {
                crate::durability::item_use::ItemUseError::Unavailable(error) => {
                    super::super::checkout_outcome(&error)
                        .map_or(RopeUseError::Preflight, RopeUseError::HolderBusy)
                }
                _ => RopeUseError::Preflight,
            })?;
        let index = {
            let runtime = self.runtime.lock().await;
            pinned_index(&runtime, self.active_generation).ok_or(RopeUseError::Preflight)?
        };
        let Some((definition, tool)) = carried_rope(&inventory, index, intent, source) else {
            return Ok(None);
        };
        if native
            .item_policy(&definition.production_key, &definition.revision_ref)
            .is_none()
        {
            return Ok(None);
        }
        if !self
            .states
            .player_trades
            .physical(command.game_session_id, Some(tool))
        {
            return Ok(Some(UseOutcome::rejected()));
        }
        let ground = crate::gameplay_transport::loop_move::loop_ground_in_lane(
            self,
            &permit,
            map.overlay.base(),
            index,
        )
        .await
        .map_err(|error| match error {
            crate::gameplay_transport::loop_move::LaneGroundError::HolderBusy(busy) => {
                RopeUseError::HolderBusy(busy)
            }
            crate::gameplay_transport::loop_move::LaneGroundError::Unavailable => {
                RopeUseError::Preflight
            }
        })?;
        if let Some(ItemKey::Instance(item)) = target {
            let facts = map.facts.pinned();
            if !ground
                .overlay()
                .ground_entry(&item)
                .is_some_and(|(pos, _)| is_rope_spot(&map.overlay, &facts, pos))
            {
                return Ok(None);
            }
        }
        let refreshed = tokio::time::timeout(
            std::time::Duration::from_secs(10),
            crate::gameplay_transport::without_holder_wait(async {
                Ok(self
                    .refresh_pvp_locks_result(actor, command.game_session_id, None)
                    .await)
            }),
        )
        .await
        .map_err(|_| RopeUseError::Preflight)?;
        match refreshed {
            Ok(Ok(())) => {}
            Ok(Err(error)) => {
                if let Some(busy) = super::super::checkout_outcome(&error) {
                    return Err(RopeUseError::HolderBusy(busy));
                }
                return Ok(Some(UseOutcome::rejected()));
            }
            Err(_) => return Err(RopeUseError::OutcomeUnknown),
        }
        let optional_pvp = self
            .special_movement_policy(&permit, actor, command.game_session_id)
            .await
            .map_err(RopeUseError::HolderBusy)?;
        let mut runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        let now = self.owner_now();
        let turn = rope_in_channel(
            &mut runtime,
            &mut states,
            self.movement_cells(),
            actor,
            command,
            intent,
            target,
            self.reset_epoch,
            now,
            Some(ground.overlay()),
            Some(&self.states),
            || agent_tool_jams(command, &definition.production_key, tool),
        );
        let disposition = match turn {
            RopeTurn::Refused(UseDisposition::NothingToUse) => return Ok(None),
            RopeTurn::Refused(disposition) => disposition,
            RopeTurn::Jam => {
                drop((states, runtime));
                let encoded = oteryn_protocol_oteryn::world_object::encode_item_use_intent(intent)
                    .map_err(|_| RopeUseError::Preflight)?;
                return self
                    .commit_agent_jam(&permit, command, tool, encoded)
                    .await
                    .map(Some)
                    .map_err(|busy| {
                        busy.map_or(RopeUseError::OutcomeUnknown, RopeUseError::HolderBusy)
                    });
            }
            RopeTurn::Hole { spot, placement } => {
                let facts = map.facts.pinned();
                let facts = ground.facts(&facts);
                let ground_source = crate::gameplay_transport::world_map::MapViewSource {
                    overlay: ground.overlay(),
                    facts: &facts,
                    content_generation: runtime.content_pin().client_artifact_digest(),
                    reset_epoch: self.reset_epoch,
                };
                match pull::pull(
                    &mut runtime,
                    &mut states,
                    self.movement_cells(),
                    map,
                    &ground_source,
                    &self.states,
                    spot,
                    now,
                    optional_pvp,
                ) {
                    Err(disposition) => disposition,
                    Ok(pull::Pull::Creature) => UseDisposition::Committed,
                    Ok(pull::Pull::Player {
                        actor,
                        session,
                        origin,
                        revision,
                    }) => {
                        self.states.chat.close_out_of_range(&runtime, session);
                        let committed = runtime
                            .read_actor_position(actor)
                            .ok()
                            .filter(|at| at.revision() == revision);
                        let doorway = self.departed_doorway(origin);
                        drop((states, runtime));
                        if !matches!(
                            self.close_departed_door(&permit, actor, session, doorway, revision)
                                .await,
                            Ok(super::super::paced_movement::special_movement::DoorClose::Done)
                        ) && let Some(committed) = committed
                        {
                            // Settled after the lane, under the pulled player's own key.
                            self.defer_departed_door(actor, session, doorway, committed)
                                .await;
                        }
                        *pulled = Some((actor, session));
                        UseDisposition::Committed
                    }
                    Ok(pull::Pull::Item {
                        item,
                        from,
                        landings,
                    }) => 'relocate: {
                        use crate::gameplay_transport::item_move::{
                            LoopMoveRefusal, LoopMoveResult,
                        };
                        use crate::gameplay_transport::loop_move::{self, SourceItemOrigin};

                        drop((states, runtime));
                        let _ground_change =
                            loop_move::GroundChange(Some(&self.states.loop_ground));
                        let reference = crate::foundation::CommandRef::new(
                            command.game_session_id,
                            crate::foundation::CommandId::new(command.command_id)
                                .map_err(|_| RopeUseError::Preflight)?,
                        );
                        self.mark_item_mutation(
                            reference,
                            super::super::session_ingress::ItemMutationReceipt::RopePull,
                        );
                        for to in landings {
                            match loop_move::relocate_source_item(
                                self,
                                &permit,
                                actor,
                                command,
                                item,
                                SourceItemOrigin::Rope {
                                    tile: from,
                                    hole: placement,
                                },
                                to,
                            )
                            .await
                            {
                                Ok(LoopMoveResult::Committed) => {
                                    #[cfg(test)]
                                    if ROPE_PULL_LOST_ACK.try_with(|()| ()).is_ok() {
                                        return Err(RopeUseError::OutcomeUnknown);
                                    }
                                    break 'relocate UseDisposition::Committed;
                                }
                                Ok(LoopMoveResult::Unknown) => {
                                    return Err(RopeUseError::OutcomeUnknown);
                                }
                                Ok(LoopMoveResult::Refused(LoopMoveRefusal::NoRoom)) => continue,
                                // Nothing moved; the pull read is retried whole.
                                Ok(LoopMoveResult::HolderBusy(holder)) => {
                                    return Err(RopeUseError::HolderBusy(holder));
                                }
                                Ok(LoopMoveResult::Busy) => {
                                    return Err(RopeUseError::OutcomeUnknown);
                                }
                                Ok(
                                    LoopMoveResult::Retry
                                    | LoopMoveResult::TooFar
                                    | LoopMoveResult::Refused(_),
                                )
                                | Err(loop_move::SourceRelocationControlLost) => {
                                    self.mark_use_receipt(command, None);
                                    break;
                                }
                            }
                        }
                        UseDisposition::NotPossible
                    }
                }
            }
            RopeTurn::Moved { origin, revision } => {
                self.climbed(
                    &permit,
                    (actor, command.game_session_id),
                    (states, runtime),
                    (origin, revision),
                )
                .await;
                UseDisposition::Committed
            }
        };
        Ok(Some(UseOutcome {
            disposition,
            ..UseOutcome::rejected()
        }))
    }
}

fn rope_definition(key: &str) -> bool {
    matches!(key, "oteryn:item.tibia.i3003" | "oteryn:item.tibia.i646") || secret_agent_rope(key)
}

/// Crystal 201189f8 Secret Agent tools try rope before shovel, pick and machete.
pub(super) fn secret_agent_rope(key: &str) -> bool {
    oteryn_gameplay_items::secret_agent::jammed_successor(key).is_some()
}

pub(in crate::gameplay_transport) fn agent_tool_jams(
    command: UseCommand,
    key: &str,
    tool: [u8; 16],
) -> bool {
    secret_agent_rope(key)
        && oteryn_gameplay_items::secret_agent::jams(
            *command.game_session_id.as_bytes(),
            command.command_id,
            tool,
        )
}

fn carried_rope<'a>(
    inventory: &'a crate::durability::item_use::ItemUseInventory,
    index: &crate::content::item_ref::ItemDefinitionIndex,
    intent: &UseIntent,
    source: Option<ItemKey>,
) -> Option<(&'a TypedDefinitionRef, [u8; 16])> {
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
    }?;
    inventory
        .backpack
        .iter()
        .flat_map(|bag| &bag.entries)
        .chain(inventory.nested.iter().map(|(_, entry)| entry))
        .find(|entry| entry.item.item_instance_id == tool && entry.item.quantity > 0)
        .map(|entry| (&entry.item.definition, entry.item.item_instance_id))
        .filter(|(definition, _)| {
            rope_definition(&definition.production_key)
                && index
                    .definition_ref(
                        &definition.family,
                        &definition.production_key,
                        &definition.revision_ref,
                    )
                    .is_some()
        })
}

/// Resolve a tool's selected entry to its tile, retaining the placement only for base transforms.
pub(super) fn terrain_target(
    map: &crate::gameplay_transport::world_map::MapViewSource<'_, impl view::MapFacts>,
    intent: &MapUseTarget,
    key: Option<ItemKey>,
) -> Result<(crate::map::overlay::TilePos, Option<u64>), UseDisposition> {
    use crate::gameplay_transport::world_map::{
        MapHandleTarget, resolve_map_handle, resolve_map_target,
    };
    match intent {
        MapUseTarget::Object(object) => resolve_map_target(map, object, |_| None::<()>)
            .map(|target| (target.pos, Some(target.placement_key)))
            .map_err(|_| UseDisposition::StaleState),
        MapUseTarget::Item(_) => {
            match resolve_map_handle(map, key.ok_or(UseDisposition::StaleState)?)? {
                MapHandleTarget::Base {
                    pos, placement_key, ..
                } => Ok((pos, Some(placement_key))),
                MapHandleTarget::Added { pos, .. } | MapHandleTarget::Ground { pos, .. } => {
                    Ok((pos, None))
                }
            }
        }
    }
}

fn is_rope_spot(
    overlay: &crate::map::overlay::ChannelOverlay,
    facts: &impl view::MapFacts,
    pos: crate::map::overlay::TilePos,
) -> bool {
    view::compose_tile(overlay, facts, pos)
        .ok()
        .flatten()
        .as_ref()
        .is_some_and(crate::map::floor::is_bundle_rope_spot)
}

#[derive(Debug, PartialEq, Eq)]
enum RopeTurn {
    Refused(UseDisposition),
    Jam,
    Hole {
        spot: crate::map::overlay::TilePos,
        placement: u64,
    },
    Moved {
        origin: MovementLocalPosition,
        revision: u64,
    },
}

#[allow(
    clippy::too_many_arguments,
    reason = "the existing owner turn's resolved facts"
)]
fn rope_in_channel(
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    cells: &NativeEntryMovementCells,
    actor: ExactActorRef,
    command: UseCommand,
    intent: &UseIntent,
    target: Option<ItemKey>,
    reset_epoch: u64,
    now: SemanticTimeMicros,
    overlay: Option<&crate::map::overlay::ChannelOverlay>,
    channel_states: Option<&crate::gameplay_transport::channel_states::ChannelSessionStates>,
    jam: impl FnOnce() -> bool,
) -> RopeTurn {
    let session = command.game_session_id;
    if states.is_dead(actor)
        || !states.spell_idle(runtime, actor, session)
        || !runtime
            .player_control_facts(actor, session)
            .is_ok_and(|facts| facts.control_loss.is_none())
    {
        return RopeTurn::Refused(UseDisposition::Rejected);
    }
    let Some(at) = crate::gameplay_transport::bundle_map_position(runtime, cells, actor) else {
        return RopeTurn::Refused(UseDisposition::NothingToUse);
    };
    let facts = at.map.facts.pinned();
    let map = crate::gameplay_transport::world_map::MapViewSource {
        overlay: overlay.unwrap_or(&at.map.overlay),
        facts: &facts,
        content_generation: at.content_generation,
        reset_epoch,
    };
    let (spot, placement) = match &intent.use_with_map_item {
        Some(target_intent) => match terrain_target(&map, target_intent, target) {
            Ok(resolved) => resolved,
            Err(_) if matches!(target, Some(ItemKey::Instance(_))) => {
                return RopeTurn::Refused(UseDisposition::NothingToUse);
            }
            Err(disposition) => return RopeTurn::Refused(disposition),
        },
        None => return RopeTurn::Refused(UseDisposition::NothingToUse),
    };
    if i16::from(spot.floor) != at.at.floor
        || at.at.x.abs_diff(i32::from(spot.x)) > 1
        || at.at.y.abs_diff(i32::from(spot.y)) > 1
    {
        return RopeTurn::Refused(UseDisposition::TooFar);
    }
    if is_rope_spot(&at.map.overlay, &facts, spot) {
        if jam() {
            return RopeTurn::Jam;
        }
    } else if let Some(placement) = placement.filter(|&placement| pull::is_hole(&map, placement)) {
        return if jam() {
            RopeTurn::Jam
        } else {
            RopeTurn::Hole { spot, placement }
        };
    }
    let spot = LogicalCell {
        x: i32::from(spot.x),
        y: i32::from(spot.y),
        z: -i32::from(spot.floor),
    };
    let Ok(expected) = runtime.read_actor_position(actor) else {
        return RopeTurn::Refused(UseDisposition::Rejected);
    };
    let blocking = crate::map::floor::BundleDoors(&at.map.facts);
    let door_access = channel_states.map(|states_by_session| {
        crate::gameplay_transport::paced_movement::PlayerDoorAccess {
            inner: &blocking,
            level: states
                .get(runtime, actor, session)
                .map(|state| state.character_facts().level),
            states: states_by_session,
            session,
        }
    });
    let blocking: &dyn crate::map::floor::CellBlocker = door_access
        .as_ref()
        .map_or(&blocking as &dyn crate::map::floor::CellBlocker, |access| {
            access
        });
    let blocked = crate::gameplay_transport::pvp_live::pz_blocked(states, actor, session, now);
    let proof = match crate::map::floor::prepare_bundle_rope(
        runtime, cells, actor, session, expected, spot, blocked, blocking,
    ) {
        Ok(proof) => proof,
        Err(crate::movement::MovementError::NotQualified) => {
            return RopeTurn::Refused(UseDisposition::NothingToUse);
        }
        Err(_) => return RopeTurn::Refused(UseDisposition::NotPossible),
    };
    use oteryn_gameplay_spell_rules::cast::{STAIRHOP_COOLDOWN_KEY, STAIRHOP_MICROS};
    let Ok(until) = now.checked_add(STAIRHOP_MICROS) else {
        return RopeTurn::Refused(UseDisposition::Rejected);
    };
    let cooldowns = states.get(runtime, actor, session).map(|state| {
        let mut next = state.cooldowns.clone();
        next.groups.insert(STAIRHOP_COOLDOWN_KEY.into(), until);
        next
    });
    let Ok(snapshot) = runtime.commit_source_step(proof) else {
        return RopeTurn::Refused(UseDisposition::Rejected);
    };
    use crate::gameplay_transport::paced_movement::underwater_drown::underwater;
    states.stage_underwater_step(
        runtime,
        actor,
        session,
        now.get(),
        underwater(at.map, expected.position()),
        underwater(at.map, snapshot.position()),
    );
    if let Some(cooldowns) = cooldowns
        && let Some(state) = states.get_mut(runtime, actor, session)
    {
        state.cooldowns = cooldowns;
    }
    RopeTurn::Moved {
        origin: expected.position(),
        revision: snapshot.revision(),
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "rope_tests.rs"]
mod tests;
