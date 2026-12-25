use super::*;
use crate::gameplay_transport::connection::UseCommand;
use crate::gameplay_transport::item_view::ItemKey;
use crate::gameplay_transport::world_map::{MapViewSource, resolve_map_target};
use crate::map::overlay::TilePos;

mod dropdown;

#[cfg(test)]
tokio::task_local! {
    pub(in crate::gameplay_transport) static DOOR_OPERAND_BARRIER:
        std::sync::Arc<tokio::sync::Barrier>;
    pub(in crate::gameplay_transport) static KEY_INVENTORY_CHECKOUT:
        std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn use_bundle_key(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        key: ItemKey,
        target: &oteryn_protocol_oteryn::world_object::WorldObjectTarget,
    ) -> Option<UseOutcome> {
        let map = self.bundle_map()?;
        let ItemKey::Instance(instance) = key else {
            return None;
        };
        use crate::gameplay_transport::{AdmissionRefusal, AdmissionRetryBudget, CheckoutOutcome};
        let fence = command.item_fence?;
        let budget = AdmissionRetryBudget::for_command(self.root);
        #[cfg(test)]
        if let Ok(barrier) = KEY_INVENTORY_CHECKOUT.try_with(std::sync::Arc::clone) {
            barrier.0.notify_one();
            barrier.1.notified().await;
        }
        let (permit, inventory) = loop {
            let busy = match self.try_spell_lane_permit().await.checkout_outcome() {
                CheckoutOutcome::Acquired(permit) => match self
                    .root
                    .checkout_item_use_inventory(self.character, self.holder, fence)
                    .await
                    .checkout_outcome()
                {
                    CheckoutOutcome::Acquired(inventory) => break (permit, inventory),
                    CheckoutOutcome::Busy(busy) => busy,
                    CheckoutOutcome::Failed(error) => {
                        crate::gameplay_transport::operator_event(&format!(
                            "event=holder_checkout_failed error={error:?}"
                        ));
                        return None;
                    }
                },
                CheckoutOutcome::Busy(busy) => busy,
                CheckoutOutcome::Failed(error) => {
                    crate::gameplay_transport::report_checkout_failure(&error);
                    return None;
                }
            };
            if !budget
                .retries_unavailable(AdmissionRefusal::Unavailable)
                .await
            {
                crate::gameplay_transport::park_command(busy);
                return Some(UseOutcome::rejected());
            }
        };
        let action = inventory.key_action(instance)?;
        let observes_door = self.quest_observes_key(target, action);
        // Freeze source authority before the World action; a later scope/lease
        // change must not reframe this opening under a refreshed gameplay fence.
        let quest_fence = if observes_door {
            match crate::gameplay_transport::CheckoutResult::classify(
                self.current_quest_fence_durable(command.game_session_id)
                    .await,
            )
            .checkout_outcome()
            {
                CheckoutOutcome::Acquired(captured) => {
                    let Some(captured) = captured.filter(|captured| captured.item_fence() == fence)
                    else {
                        return Some(UseOutcome::rejected());
                    };
                    Some(captured)
                }
                CheckoutOutcome::Busy(busy) => {
                    crate::gameplay_transport::park_command(busy);
                    return Some(UseOutcome::rejected());
                }
                CheckoutOutcome::Failed(error) => {
                    crate::gameplay_transport::report_checkout_failure(&error);
                    crate::gameplay_transport::command_write::record_read_failed();
                    return Some(UseOutcome::rejected());
                }
            }
        } else {
            None
        };
        let mut prepared = Ok(None);
        let turned = self
            .turn_key(actor, command, map, target, action, |opening| {
                if let Some(fence) = quest_fence {
                    prepared = quest_door_uses::prepare(
                        self,
                        fence,
                        command,
                        instance,
                        &target.placement,
                        opening,
                    );
                }
                use crate::map::door::KeyDoorOpeningDecision;
                match &prepared {
                    Ok(None) => KeyDoorOpeningDecision::Open,
                    Ok(Some(_)) => KeyDoorOpeningDecision::Hold,
                    Err(()) => KeyDoorOpeningDecision::Refuse,
                }
            })
            .await;
        let (outcome, opening) = match turned {
            Ok(turned) => turned,
            Err(refused) => return refused.map(|outcome| *outcome),
        };
        match (quest_fence, opening, prepared) {
            (Some(fence), Some(_), Ok(Some(receipt))) => {
                let disposition =
                    quest_door_uses::after_opening(self, fence, command, &receipt).await;
                drop(permit);
                return Some(UseOutcome {
                    disposition,
                    ..outcome
                });
            }
            (_, None, Ok(Some(_))) => self.mark_use_receipt(command, None),
            (_, _, Err(())) => return Some(UseOutcome::rejected()),
            _ => {}
        }
        Some(outcome)
    }

    /// Whether a quest stage waits for this key in this door.
    fn quest_observes_key(
        &self,
        target: &oteryn_protocol_oteryn::world_object::WorldObjectTarget,
        action: u16,
    ) -> bool {
        use oteryn_gameplay_quests::quest::authored_bindings::Trigger;
        self.quest_catalogue
            .as_ref()
            .and_then(|catalogue| catalogue.authored_bindings())
            .is_some_and(|bindings| {
                bindings
                    .quests
                    .iter()
                    .flat_map(|quest| &quest.stages)
                    .any(|stage| {
                        matches!(&stage.trigger, Trigger::DoorUse { usage }
                            if usage.matches_opening(&target.placement, action))
                    })
            })
    }

    /// The use of the carried key `instance` on a door, with the key from memory. `None`:
    /// nothing has happened, and the owner that reads the stored key decides.
    pub(in crate::gameplay_transport) async fn use_bundle_key_from_memory(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        instance: [u8; 16],
        target: &oteryn_protocol_oteryn::world_object::WorldObjectTarget,
    ) -> Option<UseOutcome> {
        use crate::gameplay_transport::{composed_admission::current_item_actor, quest_callbacks};
        let map = self.bundle_map()?;
        let fence = command.item_fence?;
        {
            let runtime = self.runtime.lock().await;
            let facts = map.facts.pinned();
            let source = MapViewSource {
                overlay: &map.overlay,
                facts: &facts,
                content_generation: runtime.content_pin().client_artifact_digest(),
                reset_epoch: self.reset_epoch,
            };
            let door = resolve_map_target(&source, target, |_| None::<()>).ok()?;
            if !map.facts.doors().contains(door.placement_key)
                || quest_callbacks::claims_use(self, map, door.pos, door.placement_key)
            {
                return None;
            }
        }
        let (journal, saved) = self.journal_of(&fence)?;
        let action = self
            .carried_copy(journal, saved, fence)
            .await?
            .key_action(instance)?;
        if self.quest_observes_key(target, action) {
            return None;
        }
        let _permit = self.optional_spell_lane_permit().await?;
        // The key may have left the Character while this waited for the lane.
        if journal.carried(saved)?.key_action(instance) != Some(action) {
            return None;
        }
        {
            let (runtime, states) = self.runtime_with_spell_states().await;
            if !current_item_actor(&runtime, &states, actor, fence) {
                return None;
            }
        }
        match self
            .turn_key(actor, command, map, target, action, |_| {
                crate::map::door::KeyDoorOpeningDecision::Open
            })
            .await
        {
            Ok((outcome, _)) => Some(outcome),
            Err(refused) => refused.map(|outcome| *outcome),
        }
    }

    /// The door under a proven key, in one turn of the Channel. The caller holds the lane.
    async fn turn_key(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        map: &crate::map::boot::BundleMap,
        target: &oteryn_protocol_oteryn::world_object::WorldObjectTarget,
        action: u16,
        before_open: impl FnOnce(
            crate::map::door::KeyDoorOpening,
        ) -> crate::map::door::KeyDoorOpeningDecision,
    ) -> Result<(UseOutcome, Option<crate::map::door::KeyDoorOpening>), Option<Box<UseOutcome>>>
    {
        let mut runtime = self.runtime.lock().await;
        let Ok(states) = self.states.spell_states.try_lock() else {
            return Err(Some(Box::new(UseOutcome::rejected())));
        };
        if states.is_dead(actor)
            || !runtime
                .player_control_facts(actor, command.game_session_id)
                .is_ok_and(|facts| facts.control_loss.is_none())
        {
            return Err(Some(Box::new(UseOutcome::rejected())));
        }
        let position = runtime
            .borrow_movement_position()
            .read(actor)
            .map_err(|_| None)?
            .position();
        let actor_tile = (|| {
            Some(TilePos {
                x: u16::try_from(position.x).ok()?,
                y: u16::try_from(position.y).ok()?,
                floor: i8::try_from(position.floor).ok()?.checked_neg()?,
            })
        })()
        .ok_or(None)?;
        Ok(map_door::use_key_checked(
            &map.overlay,
            &map.facts,
            runtime.content_pin().client_artifact_digest(),
            actor_tile,
            action,
            target,
            (
                |pos| map_door::doorway_occupied(&runtime, actor, actor_tile, pos),
                || {
                    self.states.world_gate.lock().is_ok_and(|mut gate| {
                        gate.admit_use_with(actor, self.clock_origin.elapsed())
                    })
                },
                before_open,
            ),
        ))
    }

    /// USE-WIRE-V1 reach (#162 5868482467): same floor, Chebyshev distance <=1 from any of the
    /// target's own collision cells, no line-of-sight check. A pure function so it is directly
    /// unit-testable independent of any Channel runtime: the qualified native entry room is too
    /// small (#935/#937: every accepted walkable cell is already within one step of the door) to
    /// exercise a genuine TOO_FAR case through real movement.
    pub(in crate::gameplay_transport) fn use_object_reachable(
        actor_x: i32,
        actor_y: i32,
        actor_floor: i32,
        target_cells: &std::collections::BTreeSet<crate::content::LogicalCell>,
    ) -> bool {
        target_cells.iter().any(|cell| {
            oteryn_gameplay_items::reach::within_reach(
                (actor_x, actor_y, actor_floor),
                (cell.x, cell.y, cell.z),
            )
        })
    }

    /// C2 routing: the chest placement of `chest` that `placement` names, if any. The client
    /// names only the placement; the chest, its claim and its reward come from Content.
    pub(in crate::gameplay_transport) fn chest_target<'c>(
        chest: &'c crate::content::CanonicalReferencePlayableContent,
        placement: &[u8],
    ) -> Option<&'c crate::content::PlacementRef> {
        chest
            .placements
            .iter()
            .find(|candidate| candidate.key.as_str().as_bytes() == placement)
    }

    /// MAP-DOOR-1: one `USE_INTENT` on a door of a bundle World. Under the Channel-owner lock
    /// that `step` takes, so the actor and every other committed position cannot move between
    /// the occupancy read and the door's compare-and-swap.
    pub(in crate::gameplay_transport) async fn use_bundle_door(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        map: &crate::map::boot::BundleMap,
        target: &oteryn_protocol_oteryn::world_object::WorldObjectTarget,
    ) -> UseOutcome {
        let outcome = self
            .use_bundle_door_in_lane(actor, command, map, target)
            .await;
        // The lane is released: a departed-door close deferred by a busy holder is
        // retried here through the holder FIFO, keyed by the committed movement.
        if outcome.disposition == oteryn_protocol_oteryn::world_object::UseDisposition::Committed {
            let _ = self
                .settle_step_publications(actor, command.game_session_id)
                .await;
        }
        outcome
    }

    async fn use_bundle_door_in_lane(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        map: &crate::map::boot::BundleMap,
        target: &oteryn_protocol_oteryn::world_object::WorldObjectTarget,
    ) -> UseOutcome {
        use oteryn_protocol_oteryn::world_object::UseDisposition;
        let session = command.game_session_id;
        let key = target
            .placement
            .get(32..40)
            .and_then(|bytes| bytes.try_into().ok())
            .map(u64::from_be_bytes);
        let doors = map.facts.doors();
        let (permit, optional_pvp) = if key.and_then(|key| doors.opening_requirement(key)).is_some()
        {
            let Some((permit, policy)) = self
                .command_special_movement_policy(actor, session, false)
                .await
            else {
                return UseOutcome::rejected();
            };
            (Some(permit), policy)
        } else {
            (None, None)
        };
        #[cfg(test)]
        if let Ok(barrier) = DOOR_OPERAND_BARRIER.try_with(std::sync::Arc::clone) {
            barrier.wait().await;
            barrier.wait().await;
        }
        let (mut runtime, mut spell_states) =
            crate::gameplay_transport::lock_runtime_and_spell_states(
                &self.runtime,
                &self.states.spell_states,
            )
            .await;
        // Read the canonical actor-local Character facts through their owner, after taking the
        // runtime lock. `ChannelSpellStates::get` re-proves this exact actor/session against the
        // current runtime generation; a stale slot or superseded session therefore contributes
        // neither a level nor a door mutation. Keep the guard through the toggle so a level-up,
        // death or actor replacement cannot race the predicate.
        if spell_states.is_dead(actor) {
            return UseOutcome::rejected();
        }
        // The USE's own GameSession must still be the actor's bound session with no control
        // loss, read under the same lock as the commit (a stale or superseded session acts on
        // nothing).
        if !runtime
            .player_control_facts(actor, session)
            .is_ok_and(|facts| facts.control_loss.is_none())
        {
            return UseOutcome::rejected();
        }
        let actor_level = spell_states
            .get(&runtime, actor, session)
            .map(|state| state.character_facts().level);
        // Missing or failed quest copies cannot grant access.
        let quest_storage_met = key
            .and_then(|key| map.facts.action_at(key))
            .is_some_and(|action| self.states.door_storage_met(session, action));
        // Admission is taken under the owner lock that also covers the commit below, and the
        // owner pass resets the turn cap under the same lock, so an act is counted in the turn
        // that commits it and its order is the owner lock's.
        let admitted = self
            .states
            .world_gate
            .lock()
            .is_ok_and(|mut gate| gate.admit(actor, self.clock_origin.elapsed()));
        if !admitted {
            return UseOutcome {
                disposition: oteryn_protocol_oteryn::world_object::UseDisposition::Exhausted,
                committed: None,
                earned: connection::EarnedNotice::NoneEarned,
                reward_granted: None,
                gate_message_id: None,
                potion_utterance: None,
                refusal_detail: None,
            };
        }
        let Ok(expected) = runtime.borrow_movement_position().read(actor) else {
            return UseOutcome::rejected();
        };
        let native = |position: crate::foundation::MovementLocalPosition| {
            Some(crate::map::overlay::TilePos {
                x: u16::try_from(position.x).ok()?,
                y: u16::try_from(position.y).ok()?,
                floor: i8::try_from(position.floor).ok()?.checked_neg()?,
            })
        };
        let Some(actor_tile) = native(expected.position()) else {
            return UseOutcome::rejected();
        };
        if item_ref_admission::pinned_index(&runtime, self.active_generation).is_some()
            && let Some(native) = self
                .active_generation
                .and_then(crate::content::ActiveGeneration::native_gameplay)
            && let Some(rotation) = item_transform::plan_rotation(
                map,
                native,
                runtime.content_pin().client_artifact_digest(),
                self.reset_epoch,
                actor_tile,
                target,
                false,
            )
        {
            let disposition = match rotation {
                Ok(_)
                    if command.item_fence.is_some_and(|fence| {
                        matches!(
                            fence.runtime_scope,
                            crate::foundation::RuntimeScopeRefV1::Channel { .. }
                        )
                    }) =>
                {
                    // Both forms of Rotate share one revision and one durable map writer.
                    drop(spell_states);
                    drop(runtime);
                    drop(permit);
                    crate::gameplay_transport::item_rotate::legacy_map_use(
                        self, actor, command, target,
                    )
                    .await
                    .unwrap_or(UseDisposition::Rejected)
                }
                Ok(rotation) => map.facts.rotate_base(
                    rotation.key,
                    target.expected_revision,
                    rotation.before,
                    rotation.after,
                ),
                Err(refused) => refused,
            };
            return UseOutcome {
                disposition,
                ..UseOutcome::rejected()
            };
        }
        let digest = runtime.content_pin().client_artifact_digest();
        let source = MapViewSource {
            overlay: &map.overlay,
            facts: &map.facts,
            content_generation: digest,
            reset_epoch: 0,
        };
        if let Some(key) = key
            && let Some(requirement) = doors.opening_requirement(key)
            && let Ok(resolved) = resolve_map_target(&source, target, |_| None::<()>)
            && map_door::reachable(actor_tile, resolved.pos)
        {
            let outcome = |disposition| UseOutcome {
                disposition,
                ..UseOutcome::rejected()
            };
            let Some(permit) = permit.as_ref() else {
                return outcome(UseDisposition::StaleState);
            };
            if !self
                .states
                .admits_door_requirement(session, actor_level, requirement)
            {
                return outcome(UseDisposition::Locked);
            }
            let now = self.owner_now();
            let used = map_door::use_owned_door(
                map,
                self.movement_cells(),
                &mut runtime,
                actor,
                session,
                expected,
                actor_tile,
                &spell_states,
                quest_storage_met,
                now,
                target,
                || self.states.player_trades.physical(session, None),
            );
            if used.disposition != UseDisposition::Committed {
                return used;
            }
            let Ok(snapshot) = runtime.read_actor_position(actor) else {
                return used;
            };
            spell_states.stage_special_movement_step(
                &runtime,
                map,
                actor,
                session,
                now.get(),
                Some(expected.position()),
                snapshot.position(),
                optional_pvp,
            );
            use crate::gameplay_transport::paced_movement::underwater_drown::underwater;
            spell_states.stage_underwater_step(
                &runtime,
                actor,
                session,
                now.get(),
                underwater(map, expected.position()),
                underwater(map, snapshot.position()),
            );
            self.states.chat.close_out_of_range(&runtime, session);
            // Pinned at the commit, under the same owner turn as the movement.
            let doorway = self.departed_doorway(expected.position());
            drop((spell_states, runtime));
            if !matches!(
                self.close_departed_door(permit, actor, session, doorway, snapshot.revision())
                    .await,
                Ok(crate::gameplay_transport::paced_movement::special_movement::DoorClose::Done)
            ) {
                // The movement stays committed; its close is settled after the lane.
                self.defer_departed_door(actor, session, doorway, snapshot)
                    .await;
            }
            return outcome(UseDisposition::Committed);
        }
        map_door::use_door(
            &map.overlay,
            &map.facts,
            runtime.content_pin().client_artifact_digest(),
            actor_tile,
            |door| {
                map.overlay.has_added_item(door)
                    || map_door::doorway_occupied(&runtime, actor, actor_tile, door)
            },
            actor_level.unwrap_or_default(),
            quest_storage_met,
            target,
        )
    }

    /// C2: one `USE_INTENT` on the entry chest (USE-WIRE-V1 field 1, #162 5914960502). Reach is
    /// the door's rule (same floor, Chebyshev distance <=1 from the chest's cell), read under
    /// the Channel-owner lock, which is released before the durable MINT so the Channel is
    /// never blocked on the database. The MINT itself is DUR-03's
    /// (`interaction_chest_use::use_chest`), fenced by the admitted session's item fence and
    /// keyed by this `USE`'s `CommandRef`: a mint is `COMMITTED` with no overlay delta, a claim
    /// already taken is `NOTHING_TO_USE`, anything else `REJECTED` with nothing written.
    pub(in crate::gameplay_transport) async fn use_chest(
        &self,
        actor: ExactActorRef,
        command: connection::UseCommand,
        chest: &crate::content::PlacementRef,
    ) -> UseOutcome {
        use crate::interaction_chest_use::{ChestUseRequest, entry_chest, use_chest};
        // The chest must stand in this Channel's World (D39 review 5906461018 item 7).
        if chest.address.world_id != self.world_id {
            return UseOutcome::rejected();
        }
        let Some(_permit) = self.optional_spell_lane_permit().await else {
            return UseOutcome::rejected();
        };
        if !self
            .states
            .player_trades
            .physical(command.game_session_id, None)
        {
            return UseOutcome::rejected();
        }
        {
            let mut runtime = self.runtime.lock().await;
            if self.states.spell_states.lock().await.is_dead(actor) {
                return UseOutcome::rejected();
            }
            let Ok(expected) = runtime.borrow_movement_position().read(actor) else {
                return UseOutcome::rejected();
            };
            let position = expected.position();
            let cells = std::collections::BTreeSet::from([chest.address.cell]);
            if !Self::use_object_reachable(
                position.x,
                position.y,
                i32::from(position.floor),
                &cells,
            ) {
                // PARITY-REFUSAL-DETAIL-1: legacy floors grow downwards, so they are negated
                // into Canary's `canUse` order.
                return UseOutcome {
                    disposition: oteryn_protocol_oteryn::world_object::UseDisposition::TooFar,
                    committed: None,
                    earned: connection::EarnedNotice::NoneEarned,
                    reward_granted: None,
                    gate_message_id: None,
                    potion_utterance: None,
                    refusal_detail:
                        oteryn_protocol_oteryn::refusal_detail::RefusalDetail::of_floors(
                            -i32::from(position.floor),
                            -chest.address.cell.z,
                        ),
                };
            }
        }
        let Ok(command_id) = crate::foundation::CommandId::new(command.command_id) else {
            return UseOutcome::rejected();
        };
        let request = ChestUseRequest {
            command: crate::foundation::CommandRef::new(command.game_session_id, command_id),
            chest: chest.key.clone(),
            content_revision: entry_chest::CONTENT_REVISION.to_owned(),
            ruleset_revision: entry_chest::RULESET_REVISION.to_owned(),
            sim_revision: entry_chest::SIM_REVISION.to_owned(),
        };
        let session = crate::combat::DurabilitySession {
            root: self.root,
            authority: self.character,
            node: self.holder,
        };
        self.mark_use_receipt(
            command,
            Some(crate::gameplay_transport::session_ingress::UseReceipt::RewardMint),
        );
        let (disposition, error, notice) = use_chest(
            &session,
            self.chest,
            self.achievements,
            command.item_fence,
            request,
        )
        .await;
        if let Some(crate::interaction_chest_use::ChestUseError::Mint(error)) = &error {
            if !self.reward_use_unresolved(error) {
                self.complete_consumable(command, disposition);
            }
        } else {
            self.complete_consumable(command, disposition);
        }
        // QUEST-STATE-0 §5.4: a chest that advances a quest left a PENDING obligation with its
        // claim; request it in this session. An outcome that is not proven is picked up by the
        // owner cadence after the backoff.
        if crate::interaction_chest_use::resolve_chest(self.chest, &chest.key)
            .is_ok_and(|resolved| resolved.quest_transition.is_some())
        {
            match disposition {
                oteryn_protocol_oteryn::world_object::UseDisposition::Committed => {
                    self.refresh_quest_session(command.game_session_id, false)
                        .await;
                }
                oteryn_protocol_oteryn::world_object::UseDisposition::Rejected => {
                    self.schedule_quest_refresh(command.game_session_id);
                }
                _ => {}
            }
        }
        UseOutcome {
            disposition,
            committed: None,
            earned: earned_notice(self.achievements, notice, &mut operator_event),
            reward_granted: None,
            gate_message_id: None,
            potion_utterance: None,
            refusal_detail: None,
        }
    }

    pub(in crate::gameplay_transport) async fn observe_object_overlay(
        &self,
    ) -> Option<oteryn_protocol_oteryn::world_object::WorldObjectOverlayEntry> {
        if self
            .rooms()
            .gate_source_world()
            .is_some_and(|room| room.source_world().is_some())
            || self.bundle_map().is_some()
        {
            return None;
        }
        let runtime = self.runtime.lock().await;
        let door = self.door.lock().await;
        Some(
            oteryn_protocol_oteryn::world_object::WorldObjectOverlayEntry {
                content_generation: runtime.content_pin().client_artifact_digest(),
                placement: door.placement_key().as_str().as_bytes().to_vec(),
                state: door.state_key().as_str().as_bytes().to_vec(),
                revision: door.revision(),
            },
        )
    }

    pub(in crate::gameplay_transport) async fn use_world_object(
        &self,
        actor: ExactActorRef,
        command: connection::UseCommand,
        target: oteryn_protocol_oteryn::world_object::WorldObjectTarget,
    ) -> UseOutcome {
        if let Some(outcome) = self.open_daily_shrine(actor, command, &target).await {
            return outcome;
        }
        if let Some(outcome) = self.use_soulpit_exit(actor, command, &target).await {
            return outcome;
        }
        if let Some(outcome) = self.use_cake_world_object(actor, command, &target).await {
            return outcome;
        }
        if let Some(outcome) = self
            .use_house_base_decoration(actor, command, &target)
            .await
        {
            return outcome;
        }
        if let Some(map) = self.bundle_map()
            && let Some(outcome) =
                super::super::world_event::use_board(self, actor, command, map, &target).await
        {
            return outcome;
        }
        if self
            .rooms()
            .gate_source_world()
            .is_some_and(|room| room.source_world().is_some())
        {
            return UseOutcome::rejected();
        }
        if let Some(map) = self.bundle_map() {
            if let Some(outcome) = self
                .use_dawnport_departure(actor, command, map, &target)
                .await
            {
                return outcome;
            }
            if let Some(outcome) = self.use_quest_callback(actor, command, map, &target).await {
                return outcome;
            }
            if let Some(outcome) = self
                .use_bundle_dropdown(actor, command, Some(&target), None)
                .await
            {
                return outcome;
            }
            if let Some(outcome) = self.use_bundle_ladder(actor, command, map, &target).await {
                return outcome;
            }
            if let Some(outcome) = self
                .use_native_bundle_ladder(actor, command, map, &target)
                .await
            {
                return outcome;
            }
            if let Some(outcome) = self.use_bundle_chest(actor, command, map, &target).await {
                return outcome;
            }
            return self.use_bundle_door(actor, command, map, &target).await;
        }
        if let Some(chest) = Self::chest_target(self.chest, &target.placement) {
            return self.use_chest(actor, command, chest).await;
        }
        let mut runtime = self.runtime.lock().await;
        // DEATH-2 §4.2: a dead player takes no input until its respawn.
        if self.states.spell_states.lock().await.is_dead(actor) {
            return UseOutcome::rejected();
        }
        let Ok(expected) = runtime.borrow_movement_position().read(actor) else {
            return UseOutcome::rejected();
        };
        let position = expected.position();
        let mut door = self.door.lock().await;
        if target.placement.as_slice() != door.placement_key().as_str().as_bytes() {
            return UseOutcome {
                disposition: oteryn_protocol_oteryn::world_object::UseDisposition::NothingToUse,
                committed: None,
                earned: connection::EarnedNotice::NoneEarned,
                reward_granted: None,
                gate_message_id: None,
                potion_utterance: None,
                refusal_detail: None,
            };
        }
        let actor_floor = i32::from(position.floor);
        if !Self::use_object_reachable(position.x, position.y, actor_floor, door.collision_cells())
        {
            return UseOutcome {
                disposition: oteryn_protocol_oteryn::world_object::UseDisposition::TooFar,
                committed: None,
                earned: connection::EarnedNotice::NoneEarned,
                reward_granted: None,
                gate_message_id: None,
                potion_utterance: None,
                refusal_detail: None,
            };
        }
        // #162 5868482467 (shared-lease P1 repair r4121956127): occupancy is every currently
        // positioned committed actor in the Channel, not only the issuer — including one
        // retained during disconnect grace, which stays positioned (only its `control_loss`
        // mark changes, never its slot's `committed`/`position`). Read under the same `runtime`
        // lock and the same work item as `attempt_use` below, so this is TOCTOU-free: nothing
        // else can move an actor or change the door's state between this read and that call.
        let occupied: std::collections::BTreeSet<crate::content::LogicalCell> = runtime
            .committed_player_positions()
            .into_iter()
            .map(|other| crate::content::LogicalCell {
                x: other.x,
                y: other.y,
                z: i32::from(other.floor),
            })
            .collect();
        let content_generation = runtime.content_pin().client_artifact_digest();
        match door.attempt_use(target.expected_revision, &occupied) {
            Ok(crate::world_runtime::LocalObjectUseOutcome::Committed { state, revision }) => {
                UseOutcome {
                    disposition: oteryn_protocol_oteryn::world_object::UseDisposition::Committed,
                    committed: Some(
                        oteryn_protocol_oteryn::world_object::WorldObjectOverlayEntry {
                            content_generation,
                            placement: door.placement_key().as_str().as_bytes().to_vec(),
                            state: state.as_str().as_bytes().to_vec(),
                            revision,
                        },
                    ),
                    earned: connection::EarnedNotice::NoneEarned,
                    reward_granted: None,
                    gate_message_id: None,
                    potion_utterance: None,
                    refusal_detail: None,
                }
            }
            Ok(crate::world_runtime::LocalObjectUseOutcome::NothingToUse) => UseOutcome {
                disposition: oteryn_protocol_oteryn::world_object::UseDisposition::NothingToUse,
                committed: None,
                earned: connection::EarnedNotice::NoneEarned,
                reward_granted: None,
                gate_message_id: None,
                potion_utterance: None,
                refusal_detail: None,
            },
            Ok(crate::world_runtime::LocalObjectUseOutcome::Occupied) => UseOutcome {
                disposition: oteryn_protocol_oteryn::world_object::UseDisposition::Occupied,
                committed: None,
                earned: connection::EarnedNotice::NoneEarned,
                reward_granted: None,
                gate_message_id: None,
                potion_utterance: None,
                refusal_detail: None,
            },
            Ok(crate::world_runtime::LocalObjectUseOutcome::StaleState) => UseOutcome {
                disposition: oteryn_protocol_oteryn::world_object::UseDisposition::StaleState,
                committed: None,
                earned: connection::EarnedNotice::NoneEarned,
                reward_granted: None,
                gate_message_id: None,
                potion_utterance: None,
                refusal_detail: None,
            },
            Ok(crate::world_runtime::LocalObjectUseOutcome::Rejected) | Err(_) => {
                UseOutcome::rejected()
            }
        }
    }
}
