//! Crystal movement scripts on the committed production paced-movement path.
//!
//! Donor values are from Crystal `data/scripts/movements/swimming.lua` lines 1-3, 20-37 and
//! 46-53, `trap.lua` lines 1-8, 23-44 and 59-69, `yellow_pillow.lua` lines 3-10,
//! `bath_tub.lua` lines 3-17,25-33 and `snow.lua` lines 3-23 at `201189f8`.
#[cfg(test)]
#[allow(unused_imports)]
use crate::content::ReferenceResistanceKind;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementLocalPosition};
use crate::gameplay_transport::actor_spell::ChannelSpellStates;
use crate::gameplay_transport::{
    AdmissionRefusal, AdmissionRetryBudget, CheckoutOutcome, CheckoutResult, HolderBusy,
};
use crate::map::boot::BundleMap;
use crate::map::overlay::TilePos;
use crate::map::view::{EntryFacts, MapFacts, placement_key};
use sha2::{Digest, Sha256};

#[cfg(test)]
tokio::task_local! {
    pub(in crate::gameplay_transport) static SPECIAL_MOVEMENT_POLICY_CHECKOUT: std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}

fn movement_policy_outcome(policy: CheckoutResult<bool>) -> Result<Option<bool>, HolderBusy> {
    match policy.checkout_outcome() {
        CheckoutOutcome::Acquired(value) => Ok(Some(value)),
        CheckoutOutcome::Busy(busy) => Err(busy),
        CheckoutOutcome::Failed(error) => {
            crate::gameplay_transport::report_checkout_failure(&error);
            Ok(None)
        }
    }
}

pub(in crate::gameplay_transport) fn command_movement_policy<T>(
    policy: Result<Option<T>, HolderBusy>,
) -> Option<T> {
    match policy {
        Ok(policy) => policy,
        Err(busy) => {
            crate::gameplay_transport::park_command(busy);
            None
        }
    }
}

impl crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_> {
    /// Sample the fenced World policy before taking the movement runtime/state guards.
    /// STEP only observes this policy. Its transaction proves the session
    /// and mode independently of the short-lived physical lane predecessor.
    pub(in crate::gameplay_transport) async fn observe_special_movement_policy(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Result<Option<bool>, HolderBusy> {
        if self.bundle_map().is_none() {
            return Ok(None);
        }
        let copies = &self.states.owner_copies;
        if let Some(optional) = copies.optional_pvp(session) {
            let runtime = self.runtime.lock().await;
            return Ok(runtime
                .player_control_facts(actor, session)
                .is_ok()
                .then_some(optional));
        }
        let note = copies.note_world();
        use crate::durability::{DurabilityError, spell_item_transaction as item_tx};
        // Detached preflight holds no lane: a busy holder queues on the holder FIFO.
        let budget = crate::gameplay_transport::AdmissionRetryBudget::for_command(self.root);
        let fence = match CheckoutResult::classify(
            budget
                .retry_command_guard(async || self.current_quest_fence_durable(session).await)
                .await,
        )
        .checkout_outcome()
        {
            CheckoutOutcome::Acquired(Some(fence)) => fence.item_fence(),
            CheckoutOutcome::Busy(busy) => return Err(busy),
            CheckoutOutcome::Acquired(None) => return Ok(None),
            CheckoutOutcome::Failed(error) => {
                crate::gameplay_transport::report_checkout_failure(&error);
                return Ok(None);
            }
        };
        {
            let runtime = self.runtime.lock().await;
            if runtime.player_control_facts(actor, session).is_err()
                || runtime.binding().runtime_scope() != fence.runtime_scope
                || runtime.binding().scope_generation() != fence.scope_ownership_generation
            {
                return Ok(None);
            }
        }
        #[cfg(test)]
        if let Ok(barrier) = SPECIAL_MOVEMENT_POLICY_CHECKOUT.try_with(std::sync::Arc::clone) {
            barrier.0.notify_one();
            barrier.1.notified().await;
        }
        let pass = loop {
            match self.root.checkout_semantic_pass().checkout_outcome() {
                CheckoutOutcome::Acquired(pass) => break pass,
                CheckoutOutcome::Busy(_)
                    if budget
                        .retries_unavailable(
                            crate::gameplay_transport::AdmissionRefusal::Unavailable,
                        )
                        .await =>
                {
                    continue;
                }
                CheckoutOutcome::Busy(busy) => return Err(busy),
                CheckoutOutcome::Failed(error) => {
                    crate::gameplay_transport::report_checkout_failure(&error);
                    return Ok(None);
                }
            }
        };
        let mut context = self;
        let result = pass
            .run_with_context(&mut context, move |holder, deadline, owner| {
                Box::pin(async move {
                    let mut tx = item_tx::begin_spell_owner_transaction(holder, deadline).await?;
                    let current = super::FreshAdmissionStore::from_root(owner.root.clone())
                        .current_session_in_transaction(&mut tx, session)
                        .await?;
                    if current.session_state() != super::GameSessionState::Active
                        || super::super::item_fence_of(current) != Some(fence)
                    {
                        return Err(DurabilityError::Unavailable);
                    }
                    let policy =
                    crate::durability::spell_field_policy::read_world_field_policy_in_transaction(
                        &mut tx,
                        owner.root,
                        fence.runtime_scope,
                        fence.scope_ownership_generation.get(),
                    )
                    .await?
                    .ok_or(DurabilityError::Unavailable)?;
                    let optional = policy.bind(&tx).mode()
                        == crate::durability::spell_field_policy::FieldWorldType::NoPvp;
                    tx.rollback().await?;
                    Ok(optional)
                })
            })
            .await;
        let policy = movement_policy_outcome(CheckoutResult::classify(result))?;
        if let Some(optional) = policy {
            copies.install_world(note, optional);
        }
        Ok(policy)
    }

    pub(in crate::gameplay_transport) async fn special_movement_policy(
        &self,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Result<Option<bool>, HolderBusy> {
        if self.bundle_map().is_none() {
            return Ok(None);
        }
        use crate::durability::{DurabilityError, spell_item_transaction as item_tx};
        use crate::foundation::{CommandId, CommandRef};
        let pin = {
            let runtime = self.runtime.lock().await;
            if runtime.player_control_facts(actor, session).is_err() {
                return Ok(None);
            }
            runtime.content_pin().server_artifact_digest()
        };
        let fence = match CheckoutResult::classify(self.current_quest_fence_durable(session).await)
            .checkout_outcome()
        {
            CheckoutOutcome::Acquired(Some(fence)) => fence,
            CheckoutOutcome::Busy(busy) => return Err(busy),
            CheckoutOutcome::Acquired(None) => return Ok(None),
            CheckoutOutcome::Failed(error) => {
                crate::gameplay_transport::report_checkout_failure(&error);
                return Ok(None);
            }
        };
        let Ok(command_id) = CommandId::new(self.owner_now().get().max(1)) else {
            return Ok(None);
        };
        let command = CommandRef::new(session, command_id);
        let pass = match self.root.checkout_semantic_pass().checkout_outcome() {
            CheckoutOutcome::Acquired(pass) => pass,
            CheckoutOutcome::Busy(busy) => return Err(busy),
            CheckoutOutcome::Failed(error) => {
                crate::gameplay_transport::report_checkout_failure(&error);
                return Ok(None);
            }
        };
        let mut context = self;
        let result = pass
            .run_with_context(&mut context, move |holder, deadline, owner| {
                Box::pin(async move {
                    let mut tx = item_tx::begin_spell_owner_transaction(holder, deadline).await?;
                    let authority = item_tx::assert_spell_item_authority_in_transaction(
                        &mut tx,
                        permit,
                        owner.root,
                        owner.character,
                        owner.holder,
                        &fence.item_fence(),
                        command,
                        pin,
                    )
                    .await
                    .map_err(crate::gameplay_transport::spell_item_durability_error)?;
                    let policy =
                    crate::durability::spell_field_policy::read_world_field_policy_in_transaction(
                        &mut tx,
                        owner.root,
                        authority.runtime_scope(),
                        authority.scope_generation(),
                    )
                    .await?
                    .ok_or(DurabilityError::Unavailable)?;
                    let optional = policy.bind(&tx).mode()
                        == crate::durability::spell_field_policy::FieldWorldType::NoPvp;
                    tx.rollback().await?;
                    Ok(optional)
                })
            })
            .await;
        movement_policy_outcome(CheckoutResult::classify(result))
    }

    pub(in crate::gameplay_transport) async fn queued_special_movement_policy(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        refresh_locks: bool,
    ) -> Result<
        Option<(
            crate::durability::spell_owner_commit::SpellLanePermit,
            Option<bool>,
        )>,
        HolderBusy,
    > {
        let budget = AdmissionRetryBudget::for_command(self.root);
        loop {
            let permit = match self.try_spell_lane_permit().await.checkout_outcome() {
                CheckoutOutcome::Acquired(permit) => permit,
                CheckoutOutcome::Busy(_)
                    if budget
                        .retries_unavailable(AdmissionRefusal::Unavailable)
                        .await =>
                {
                    continue;
                }
                CheckoutOutcome::Busy(busy) => return Err(busy),
                CheckoutOutcome::Failed(error) => {
                    crate::gameplay_transport::report_checkout_failure(&error);
                    return Ok(None);
                }
            };
            let policy = crate::gameplay_transport::without_holder_wait(async {
                if refresh_locks {
                    let refreshed = match CheckoutResult::classify(
                        self.refresh_pvp_locks_result(actor, session, None).await,
                    )
                    .checkout_outcome()
                    {
                        CheckoutOutcome::Acquired(()) => true,
                        CheckoutOutcome::Busy(busy) => return Err(busy),
                        CheckoutOutcome::Failed(error) => {
                            crate::gameplay_transport::report_checkout_failure(&error);
                            false
                        }
                    };
                    if !refreshed {
                        return Ok(None);
                    }
                }
                #[cfg(test)]
                if let Ok(barrier) =
                    SPECIAL_MOVEMENT_POLICY_CHECKOUT.try_with(std::sync::Arc::clone)
                {
                    barrier.0.notify_one();
                    barrier.1.notified().await;
                }
                self.special_movement_policy(&permit, actor, session)
                    .await
                    .map(Some)
            })
            .await;
            match policy {
                Ok(Some(policy)) => return Ok(Some((permit, policy))),
                Ok(None) => return Ok(None),
                Err(busy) => {
                    drop(permit);
                    if !budget
                        .retries_unavailable(AdmissionRefusal::Unavailable)
                        .await
                    {
                        return Err(busy);
                    }
                }
            }
        }
    }

    /// The policy a step uses, for a command that moves its actor: the copies of the Channel
    /// while a proof read confirms them. `None` leaves it to the read.
    async fn remembered_movement_policy(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        refresh_locks: bool,
    ) -> Option<(
        crate::durability::spell_owner_commit::SpellLanePermit,
        Option<bool>,
    )> {
        let copies = &self.states.owner_copies;
        copies.optional_pvp(session)?;
        let permit = Box::pin(self.queued_spell_lane_permit()).await?;
        if refresh_locks && !self.refresh_pvp_locks_for_use(actor, session).await {
            return None;
        }
        // The wait for the lane may have outlived the copy.
        let optional = copies.optional_pvp(session)?;
        self.runtime
            .lock()
            .await
            .player_control_facts(actor, session)
            .is_ok()
            .then_some((permit, Some(optional)))
    }

    pub(in crate::gameplay_transport) async fn command_special_movement_policy(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        refresh_locks: bool,
    ) -> Option<(
        crate::durability::spell_owner_commit::SpellLanePermit,
        Option<bool>,
    )> {
        if let Some(known) = self
            .remembered_movement_policy(actor, session, refresh_locks)
            .await
        {
            return Some(known);
        }
        command_movement_policy(
            self.queued_special_movement_policy(actor, session, refresh_locks)
                .await,
        )
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "binds the staged movement to its current authority"
    )]
    pub(in crate::gameplay_transport) async fn commit_snowbunny_departure(
        &self,
        pass: crate::durability::IssuedSemanticPass,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
        session: GameSessionId,
        actor: ExactActorRef,
        pin: [u8; 32],
        departures: &[SnowDeparture],
        publish: impl FnOnce() + Send,
    ) {
        use crate::durability::{DurabilityError, spell_item_transaction as item_tx};
        use crate::foundation::{CommandId, CommandRef};

        let mut context = (self, permit, departures, Some(publish));
        let result = pass
            .run_with_context(&mut context, move |holder, deadline, ctx| {
                Box::pin(async move {
                    let (owner, permit, departures, publish) = ctx;
                    let mut tx = item_tx::begin_spell_owner_transaction(holder, deadline).await?;
                    let current = super::FreshAdmissionStore::from_root(owner.root.clone())
                        .current_session_in_transaction(&mut tx, session)
                        .await?;
                    let fence =
                        super::super::item_fence_of(current).ok_or(DurabilityError::Unavailable)?;
                    if fence.runtime_scope != actor.runtime_scope()
                        || fence.scope_ownership_generation != actor.scope_generation()
                    {
                        return Err(DurabilityError::Unavailable);
                    }
                    let command = CommandRef::new(
                        session,
                        CommandId::new(owner.owner_now().get().max(1))
                            .map_err(|_| DurabilityError::Unavailable)?,
                    );
                    item_tx::assert_spell_item_authority_in_transaction(
                        &mut tx,
                        permit,
                        owner.root,
                        owner.character,
                        owner.holder,
                        &fence,
                        command,
                        pin,
                    )
                    .await
                    .map_err(super::super::spell_item_durability_error)?;
                    let (last, prior) = departures
                        .split_last()
                        .ok_or(DurabilityError::Unavailable)?;
                    for departure in prior {
                        crate::durability::account_achievement::add_snowbunny_progress(
                            &mut tx,
                            fence.character_id,
                            &departure.event(),
                        )
                        .await?;
                    }
                    crate::durability::account_achievement::commit_snowbunny_progress(
                        tx,
                        fence.character_id,
                        &last.event(),
                        deadline,
                    )
                    .await?;
                    if let Some(publish) = publish.take() {
                        publish();
                    }
                    Ok(())
                })
            })
            .await;
        if let Err(error) = result {
            crate::gameplay_transport::operator_event(match error {
                DurabilityError::CommitOutcomeUnknown => "snowbunny_departure_commit_unknown",
                _ => "snowbunny_departure_write_refused",
            });
        }
    }
}

pub(in crate::gameplay_transport) fn snow_at(
    map: &BundleMap,
    position: MovementLocalPosition,
) -> bool {
    tile_entries(map, position).is_some_and(|tile| {
        tile.entries
            .iter()
            .any(|(_, entry)| snow_transform(entry.appearance_id, true, false).is_some())
    })
}

/// A footprint changes one concrete placement at a concrete step-out. Position
/// revisions distinguish successive steps without relying on clock resolution.
pub(in crate::gameplay_transport) struct SnowDeparture {
    key: u64,
    before: EntryFacts,
    after: u16,
    placement_revision: u64,
    event: [u8; 16],
}

impl SnowDeparture {
    pub(in crate::gameplay_transport) fn event(&self) -> [u8; 16] {
        self.event
    }

    pub(in crate::gameplay_transport) fn publish(&self, map: &BundleMap, now: u64) -> bool {
        map.facts.object_revision(self.key) == self.placement_revision
            && map
                .facts
                .start_movement_decay(self.key, self.before, self.after, now, SNOW_DECAY_US)
    }
}

fn snow_footprint_event(
    actor: [u8; 16],
    session: GameSessionId,
    origin_revision: u64,
    key: u64,
    placement_revision: u64,
) -> [u8; 16] {
    let digest = Sha256::new()
        .chain_update(b"oteryn:snow-footprint")
        .chain_update(actor)
        .chain_update(session.as_bytes())
        .chain_update(origin_revision.to_be_bytes())
        .chain_update(key.to_be_bytes())
        .chain_update(placement_revision.to_be_bytes())
        .finalize();
    let mut event = [0; 16];
    event.copy_from_slice(&digest[..16]);
    event
}

pub(in crate::gameplay_transport) fn snow_departures(
    map: &BundleMap,
    actor: ExactActorRef,
    session: GameSessionId,
    origin: crate::foundation::MovementPositionSnapshot,
    now: u64,
) -> Result<Vec<SnowDeparture>, crate::movement::MovementError> {
    let Some(tile) = tile_entries(map, origin.position()) else {
        return Ok(Vec::new());
    };
    tile.entries
        .into_iter()
        .filter_map(|(key, before)| {
            let after = snow_transform(before.appearance_id, true, false)?;
            map.facts.movement_item_facts(after)?;
            let revision = map.facts.object_revision(key);
            if now.checked_add(SNOW_DECAY_US).is_none()
                || !map.facts.quest_callback_capacity(key, revision, 2)
            {
                return Some(Err(crate::movement::MovementError::NotQualified));
            }
            let event = snow_footprint_event(
                actor.placement_identity(),
                session,
                origin.revision(),
                key,
                revision,
            );
            Some(Ok(SnowDeparture {
                key,
                before,
                after,
                placement_revision: revision,
                event,
            }))
        })
        .collect()
}

pub(in crate::gameplay_transport) fn publish_snow_departures(
    states: &ChannelSpellStates,
    map: &BundleMap,
    now: u64,
    departures: &[SnowDeparture],
) {
    for departure in departures {
        if departure.publish(map, now) {
            states.owner_wake.notify_one();
        } else {
            crate::gameplay_transport::operator_event("snowbunny_footprint_projection_refused");
        }
    }
}

pub(super) fn swimming_at(map: &BundleMap, position: MovementLocalPosition) -> bool {
    tile_entries(map, position).is_some_and(|tile| has_swimming_ground(&tile.entries))
}

pub(in crate::gameplay_transport) fn ghost_swimming_blocked(
    runtime: &ChannelRuntimeV1,
    map: &BundleMap,
    actor: ExactActorRef,
    destination: MovementLocalPosition,
) -> bool {
    runtime
        .actor_staff_visibility(actor)
        .is_ok_and(|(ghost, _, _)| ghost)
        && swimming_at(map, destination)
}

mod door;
#[cfg(test)]
mod tests;
#[cfg(test)]
pub(in crate::gameplay_transport) use door::DIRECT_DOOR_GROUND_BARRIER;
pub(in crate::gameplay_transport) use door::{
    DepartedDoorway, DoorClose, door_step_out_destination,
};

use oteryn_gameplay_dispatch_core::gameplay_transport::paced_movement::special_movement::{SNOW_DECAY_US, has_swimming_ground, snow_transform};
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::paced_movement::special_movement::{pillow_speech, swimming_definition};
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::paced_movement::special_movement::{SWIMMING_LOOK_TYPE, TileEntries, Trap, swimming_selection, tile_entries, trap};
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::paced_movement::special_movement::{tile_position, transform, transform_trap};
