//! Crystal movement scripts on the committed production paced-movement path.
//!
//! Donor values are from Crystal `data/scripts/movements/swimming.lua` lines 1-3, 20-37 and
//! 46-53, `trap.lua` lines 1-8, 23-44 and 59-69, `yellow_pillow.lua` lines 3-10,
//! `bath_tub.lua` lines 3-17,25-33 and `snow.lua` lines 3-23 at `201189f8`.
use crate::content::ReferenceResistanceKind;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementLocalPosition};
use crate::gameplay_transport::actor_spell::ChannelSpellStates;
use crate::gameplay_transport::{
    AdmissionRefusal, AdmissionRetryBudget, CheckoutOutcome, CheckoutResult, HolderBusy,
};
use crate::map::boot::BundleMap;
use crate::map::overlay::TilePos;
use crate::map::view::{EntryFacts, MapFacts, placement_key};
use oteryn_gameplay_domain::domain::appearance::{AppearanceSelection, Colours};
use oteryn_gameplay_domain::domain::condition::{ConditionType, DotElement, StatusKind};
use oteryn_gameplay_foundation::foundation::condition::{
    ApplicationFacts, ConditionDefinition, ConditionSourceKind,
};
use oteryn_simulation_determinism::{
    DecisionOccurrenceId, GameplayDecisionRoot, deterministic_decision_u64,
};
use sha2::{Digest, Sha256};
use std::num::NonZeroU64;

#[cfg(test)]
tokio::task_local! {
    pub(in crate::gameplay_transport) static SPECIAL_MOVEMENT_POLICY_CHECKOUT: std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}

pub(in crate::gameplay_transport) fn swimming_look_type() -> u32 {
    SPECIAL_TILES.swimming_look_type
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::gameplay_transport) struct Trap {
    pub closed: u16,
    pub minimum_damage: u32,
    pub maximum_damage: u32,
    pub element: ReferenceResistanceKind,
    pub optional_pvp_player_immune: bool,
    pub player_immune: bool,
}

pub(in crate::gameplay_transport) fn trap(id: u16) -> Option<Trap> {
    let row = SPECIAL_TILES.traps.iter().find(|row| row.open == id)?;
    Some(Trap {
        closed: row.closed,
        minimum_damage: row.minimum_damage,
        maximum_damage: row.maximum_damage,
        element: match row.element {
            TrapElement::Physical => ReferenceResistanceKind::Physical,
            TrapElement::Earth => ReferenceResistanceKind::Earth,
        },
        optional_pvp_player_immune: row.optional_pvp_player_immune,
        player_immune: row.player_immune,
    })
}

pub(super) fn tile_position(position: MovementLocalPosition) -> Option<TilePos> {
    Some(TilePos {
        x: position.x.try_into().ok()?,
        y: position.y.try_into().ok()?,
        floor: i8::try_from(position.floor).ok()?.checked_neg()?,
    })
}

// Crystal 9f5a72c6 data-global/scripts/quests/devil_helmet/movements_sewer.lua:
// 1,5-23,27-45. A player entering uid25030 creates sewer435 if absent;
// leaving removes one sewer. Use the committed movement turn, not quest flags.
fn quest_sewer_step(
    map: &BundleMap,
    origin: Option<&TileEntries>,
    destination: &[(u64, EntryFacts)],
) -> bool {
    use crate::map::view::{EntrySource, compose_tile};
    let position = TilePos {
        x: SPECIAL_TILES.sewer_tile.0,
        y: SPECIAL_TILES.sewer_tile.1,
        floor: SPECIAL_TILES.sewer_tile.2,
    };
    if map.facts.house_tile(position) {
        return false;
    }
    let is_plate = |entries: &[(u64, EntryFacts)]| {
        entries.iter().any(|(key, _)| {
            map.facts
                .quest_callback_matches(*key, Some(SPECIAL_TILES.plate), None, None)
        })
    };
    let sewer = || {
        compose_tile(&map.overlay, &map.facts, position).map(|tile| {
            tile.and_then(|tile| {
                tile.entries
                    .into_iter()
                    .find(|entry| entry.facts.appearance_id == SPECIAL_TILES.sewer)
            })
        })
    };
    let mut changed = false;
    // Source StepOut precedes StepIn, including travel between registered tiles.
    if origin.is_some_and(|tile| is_plate(&tile.entries))
        && let Ok(Some(entry)) = sewer()
    {
        changed |= match entry.source {
            EntrySource::Base { placement_key, .. } => map.facts.apply_quest_callback(
                placement_key,
                map.facts.object_revision(placement_key),
                entry.facts,
                &[placement_key],
                &[],
                false,
                None,
            ),
            EntrySource::Added(id) => {
                map.facts
                    .remove_movement_item(position, id.get(), SPECIAL_TILES.sewer)
            }
            EntrySource::Ground(_) | EntrySource::House(_) => false,
        };
    }
    if is_plate(destination)
        && matches!(sewer(), Ok(None))
        && map
            .overlay
            .base()
            .tile(position.x, position.y, position.floor)
            .is_some()
    {
        changed |= map
            .facts
            .create_movement_item(position, SPECIAL_TILES.sewer, 0, || true);
    }
    changed
}

pub(in crate::gameplay_transport) struct TileEntries {
    pub(in crate::gameplay_transport) protection_zone: bool,
    pub(in crate::gameplay_transport) entries: Vec<(u64, EntryFacts)>,
}

pub(in crate::gameplay_transport) fn tile_entries(
    map: &BundleMap,
    position: MovementLocalPosition,
) -> Option<TileEntries> {
    let pos = tile_position(position)?;
    let protection_zone = map.zone_flags(pos)?.1;
    let mut appearances = Vec::new();
    if let Some(tile) = map.facts.phase_tile(pos).ok()? {
        // Timed World maps replace the whole stack, including ordinals which
        // never existed in the immutable bundle. Read the same phase as rendering.
        for entry in tile.entries {
            if let crate::map::view::EntrySource::Base { placement_key, .. } = entry.source {
                appearances.push((placement_key, entry.facts));
            }
        }
    } else {
        let tile = map.overlay.base().tile(pos.x, pos.y, pos.floor)?;
        let mut ordinal = 0_u8;
        for (&id, &depth) in tile.ids().iter().zip(tile.depths()) {
            if depth != 0 {
                continue;
            }
            if let Some(entry) = map.facts.base_entry(pos, ordinal, id) {
                let key = placement_key(pos, ordinal)?;
                if !map.facts.base_hidden(key) {
                    appearances.push((key, entry));
                }
            }
            ordinal = ordinal.checked_add(1)?;
        }
    }
    appearances.extend(
        map.facts
            .movement_items(pos)
            .into_iter()
            .filter_map(|entry| match entry.source {
                crate::map::view::EntrySource::Added(id) if id.get() >> 62 == 2 => {
                    Some((id.get(), entry.facts))
                }
                _ => None,
            }),
    );
    Some(TileEntries {
        protection_zone,
        entries: appearances,
    })
}

pub(super) fn transform(map: &BundleMap, key: u64, appearance: u16) -> bool {
    if key >> 62 == 2 {
        return map.facts.compare_transform_movement_item(
            key,
            map.facts.object_revision(key),
            appearance,
        );
    }
    let Some(replacement) = map.facts.quest_callback_replacement(key, appearance) else {
        return false;
    };
    map.facts.apply_quest_callback(
        key,
        map.facts.object_revision(key),
        replacement,
        &[],
        &[],
        false,
        None,
    )
}

// Crystal items.xml:4473-4491 and 77102-77110 give both states the same duration.
pub(super) fn transform_trap(
    map: &BundleMap,
    key: u64,
    before: EntryFacts,
    appearance: u16,
    now: u64,
    wake: &tokio::sync::Notify,
) -> bool {
    let period = match before.appearance_id {
        id if SPECIAL_TILES.long_decay.contains(&id) => NonZeroU64::new(SPECIAL_TILES.long_us),
        id if SPECIAL_TILES.short_decay.contains(&id) => NonZeroU64::new(SPECIAL_TILES.short_us),
        _ => None,
    };
    let Some(period) = period.filter(|_| key >> 62 != 2) else {
        return transform(map, key, appearance);
    };
    let Some(after) = map.facts.quest_callback_replacement(key, appearance) else {
        return false;
    };
    let expected = map.facts.object_revision(key);
    let changed = map
        .facts
        .cycle_base_movement_item(key, expected, after, before, now, period);
    if changed {
        wake.notify_one();
    }
    changed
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
            && map.facts.start_movement_decay(
                self.key,
                self.before,
                self.after,
                now,
                SPECIAL_TILES.snow_decay_us,
            )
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
            if now.checked_add(SPECIAL_TILES.snow_decay_us).is_none()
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

fn has_swimming_ground(entries: &[(u64, EntryFacts)]) -> bool {
    entries.iter().any(|(_, entry)| {
        SPECIAL_TILES
            .swimming_ground_ids
            .contains(&entry.appearance_id)
    })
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

pub(in crate::gameplay_transport) fn swimming_selection() -> AppearanceSelection<String> {
    AppearanceSelection {
        outfit_key: "environment.swimming".to_owned(),
        colours: Colours::default(),
        addons: 0,
        mount_key: None,
    }
}

fn swimming_definition() -> Option<ConditionDefinition> {
    let selection = swimming_selection();
    ConditionDefinition::new_permanent_outfit(&selection.outfit_key, 1, swimming_look_type())?
        .with_appearance(selection)
}

/// Crystal yellow_pillow.lua:3-10 and utils_definitions.hpp:390 (MONSTER_SAY = 36).
fn pillow_speech(id: u16, player: bool, ghost: bool) -> Option<(&'static str, u8, u16)> {
    (id == SPECIAL_TILES.pillow && player && !ghost).then_some((SPECIAL_TILES.pillow_speech, 36, 3))
}

fn snow_transform(id: u16, player: bool, ghost: bool) -> Option<u16> {
    if !player || ghost {
        return None;
    }
    match id {
        id if id == SPECIAL_TILES.snow => Some(SPECIAL_TILES.footprint),
        id if (SPECIAL_TILES.first_snow..=SPECIAL_TILES.last_snow).contains(&id) => {
            id.checked_add(SPECIAL_TILES.snow_offset)
        }
        _ => None,
    }
}

fn bath_definition(runtime: &ChannelRuntimeV1, map: &BundleMap) -> Option<ConditionDefinition> {
    // Boot resolves this Item through the active served definition index, including unplaced items.
    let item = map.facts.movement_item_facts(SPECIAL_TILES.bath)?;
    if !matches!(
        item.definition,
        oteryn_protocol_oteryn::world_map::MapDefinition::Item(_)
    ) {
        return None;
    }
    ConditionDefinition::new_permanent_item_outfit("environment.bath", 1)?.with_item_appearance(
        SPECIAL_TILES.bath_item,
        "definition-r1",
        runtime.content_pin().server_artifact_digest(),
    )
}

mod door;
mod effects;
#[cfg(test)]
mod tests;
#[cfg(test)]
pub(in crate::gameplay_transport) use door::DIRECT_DOOR_GROUND_BARRIER;
pub(in crate::gameplay_transport) use door::{
    DepartedDoorway, DoorClose, door_step_out_destination,
};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct TrapRow {
    open: u16,
    closed: u16,
    minimum_damage: u32,
    maximum_damage: u32,
    element: TrapElement,
    optional_pvp_player_immune: bool,
    player_immune: bool,
}

#[derive(serde::Deserialize)]
enum TrapElement {
    Physical,
    Earth,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SpecialTiles<'a> {
    traps: [TrapRow; 6],
    swimming_look_type: u32,
    swimming_ground_ids: [u16; 12],
    sewer_tile: (u16, u16, i8),
    snow_decay_us: u64,
    long_decay: [u16; 4],
    short_decay: [u16; 2],
    pub(super) reopen: [u16; 4],
    snow_offset: u16,
    pillow_speech: &'a str,
    bath_item: &'a str,
    curse: &'a str,
    bath: u16,
    plate: u16,
    sewer: u16,
    pillow: u16,
    snow: u16,
    footprint: u16,
    first_snow: u16,
    last_snow: u16,
    filled_bath: u16,
    empty_bath: u16,
    rift: u16,
    long_us: u64,
    short_us: u64,
    bath_exit: u16,
    bath_entry: u16,
    trap_hit: u16,
    pressure: [(u16, u16); 6],
    decay: [u16; 3],
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub(super) static SPECIAL_TILES: std::sync::LazyLock<SpecialTiles<'static>> =
    std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../../../../content/movement/special-tiles.json"
        ))
        .expect("invalid special-tiles content")
    });

#[test]
fn loads_special_tiles() {
    assert!(
        SPECIAL_TILES
            .traps
            .iter()
            .all(|row| row.minimum_damage <= row.maximum_damage && trap(row.open).is_some())
    );
}
