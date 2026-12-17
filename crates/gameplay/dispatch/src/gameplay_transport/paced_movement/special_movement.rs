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

pub(in crate::gameplay_transport) const SWIMMING_LOOK_TYPE: u32 = 267;
pub(in crate::gameplay_transport) const SWIMMING_GROUND_IDS: [u16; 12] = [
    629, 630, 631, 632, 633, 634, 4809, 4810, 4811, 4812, 4813, 4814,
];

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
    Some(match id {
        2145 => Trap {
            closed: 2146,
            minimum_damage: 50,
            maximum_damage: 100,
            element: ReferenceResistanceKind::Physical,
            optional_pvp_player_immune: false,
            player_immune: false,
        },
        2147 => Trap {
            closed: 2148,
            minimum_damage: 50,
            maximum_damage: 100,
            element: ReferenceResistanceKind::Physical,
            optional_pvp_player_immune: false,
            player_immune: false,
        },
        3482 => Trap {
            closed: 3481,
            minimum_damage: 15,
            maximum_damage: 30,
            element: ReferenceResistanceKind::Physical,
            optional_pvp_player_immune: true,
            player_immune: false,
        },
        3944 => Trap {
            closed: 3945,
            minimum_damage: 15,
            maximum_damage: 30,
            element: ReferenceResistanceKind::Earth,
            optional_pvp_player_immune: false,
            player_immune: false,
        },
        // Crystal trap.lua:6,31-42: players never trigger the magic wolf trap.
        // Monster stepping is owned by the creature-movement path, not this player owner turn.
        12368 => Trap {
            closed: 12368,
            minimum_damage: 0,
            maximum_damage: 0,
            element: ReferenceResistanceKind::Physical,
            optional_pvp_player_immune: false,
            player_immune: true,
        },
        44529 => Trap {
            closed: 44530,
            minimum_damage: 50,
            maximum_damage: 100,
            element: ReferenceResistanceKind::Physical,
            optional_pvp_player_immune: false,
            player_immune: false,
        },
        _ => return None,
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
        x: 32482,
        y: 32170,
        floor: -14,
    };
    if map.facts.house_tile(position) {
        return false;
    }
    let is_plate = |entries: &[(u64, EntryFacts)]| {
        entries.iter().any(|(key, _)| {
            map.facts
                .quest_callback_matches(*key, Some(25030), None, None)
        })
    };
    let sewer = || {
        compose_tile(&map.overlay, &map.facts, position).map(|tile| {
            tile.and_then(|tile| {
                tile.entries
                    .into_iter()
                    .find(|entry| entry.facts.appearance_id == 435)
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
            EntrySource::Added(id) => map.facts.remove_movement_item(position, id.get(), 435),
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
        changed |= map.facts.create_movement_item(position, 435, 0, || true);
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
        2145 | 2146 | 44529 | 44530 => NonZeroU64::new(10_000_000),
        2147 | 2148 => NonZeroU64::new(4_000_000),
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
        movement_policy_outcome(CheckoutResult::classify(result))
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

    pub(in crate::gameplay_transport) async fn command_special_movement_policy(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        refresh_locks: bool,
    ) -> Option<(
        crate::durability::spell_owner_commit::SpellLanePermit,
        Option<bool>,
    )> {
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

const SNOW_DECAY_US: u64 = 10_000_000;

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

fn has_swimming_ground(entries: &[(u64, EntryFacts)]) -> bool {
    entries
        .iter()
        .any(|(_, entry)| SWIMMING_GROUND_IDS.contains(&entry.appearance_id))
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
    ConditionDefinition::new_permanent_outfit(&selection.outfit_key, 1, SWIMMING_LOOK_TYPE)?
        .with_appearance(selection)
}

/// Crystal yellow_pillow.lua:3-10 and utils_definitions.hpp:390 (MONSTER_SAY = 36).
fn pillow_speech(id: u16, player: bool, ghost: bool) -> Option<(&'static str, u8, u16)> {
    (id == 2397 && player && !ghost).then_some(("Faaart!", 36, 3))
}

fn snow_transform(id: u16, player: bool, ghost: bool) -> Option<u16> {
    if !player || ghost {
        return None;
    }
    match id {
        799 => Some(6594),
        6580..=6593 => Some(id + 15),
        _ => None,
    }
}

fn bath_definition(runtime: &ChannelRuntimeV1, map: &BundleMap) -> Option<ConditionDefinition> {
    // Boot resolves this Item through the active served definition index, including unplaced items.
    let item = map.facts.movement_item_facts(26087)?;
    if !matches!(
        item.definition,
        oteryn_protocol_oteryn::world_map::MapDefinition::Item(_)
    ) {
        return None;
    }
    ConditionDefinition::new_permanent_item_outfit("environment.bath", 1)?.with_item_appearance(
        "oteryn:item.tibia.i26087",
        "definition-r1",
        runtime.content_pin().server_artifact_digest(),
    )
}

impl ChannelSpellStates {
    #[allow(
        clippy::too_many_arguments,
        reason = "one movement owner turn binds both positions and actor authority"
    )]
    pub(in crate::gameplay_transport) fn stage_special_movement_step(
        &mut self,
        runtime: &ChannelRuntimeV1,
        map: &BundleMap,
        actor: ExactActorRef,
        session: GameSessionId,
        now: u64,
        origin: Option<MovementLocalPosition>,
        destination: MovementLocalPosition,
        optional_pvp: Option<bool>,
    ) -> bool {
        if map.overlay.runtime_scope() != runtime.binding().runtime_scope() {
            return false;
        }
        let origin_entries = origin.and_then(|at| tile_entries(map, at));
        let from_swimming = origin_entries
            .as_ref()
            .is_some_and(|tile| has_swimming_ground(&tile.entries));
        let Some(TileEntries {
            protection_zone,
            entries: ids,
        }) = tile_entries(map, destination)
        else {
            return false;
        };
        let Some(current) = self.get(runtime, actor, session).cloned() else {
            return false;
        };
        let mut changed = false;
        for (_, entry) in &ids {
            // This path has proved a current player. The current actor model admits no
            // ghost mode; invisibility is deliberately not treated as ghost mode.
            if let Some((text, talk_type, effect)) = pillow_speech(entry.appearance_id, true, false)
                && let Some(position) = tile_position(destination)
            {
                changed |= map
                    .facts
                    .emit_movement_speech(crate::map::facts::MovementSpeech {
                        speaker: actor,
                        position,
                        talk_type,
                        text: text.to_owned(),
                        captured_name: None,
                    });
                changed |= map.facts.emit_movement_effect(position, effect);
            }
        }
        // Crystal special_tiles.lua:1-2,6-16 and decay_to.lua:3-15. These map
        // mutations run on the committed player StepIn route.
        for (key, entry) in &ids {
            let transformed = match entry.appearance_id {
                293 | 475 | 1066 => Some(entry.appearance_id + 1),
                419 => Some(420),
                431 => Some(430),
                452 => Some(453),
                563 => Some(564),
                549 => Some(562),
                10145 => Some(10146),
                _ => None,
            };
            if let Some(transformed) = transformed {
                changed |= transform(map, *key, transformed);
            }
        }
        let to_swimming = has_swimming_ground(&ids);
        let mut next = current.clone();
        if super::super::monster_profile_cycle::physical_spell::cures_phosphorus(&ids) {
            next.conditions
                .remove_definition("oteryn:effect.spell.phosphorus_curse.effect-condition-1");
        }
        // Crystal movements_crate.lua's final source cell removes CONDITION_OUTFIT
        // unconditionally, revealing the selected base without changing other families.
        if let Some(rules) = oteryn_gameplay_quests::quest::item_disguises::rules()
            && let Some(rule) = rules.iter().find(|rule| {
                rule.restore.is_some_and(|restore| {
                    i32::from(restore.x) == destination.x
                        && i32::from(restore.y) == destination.y
                        && -i16::from(restore.floor) == destination.floor
                })
            })
            && next.conditions.remove_type(ConditionType::Outfit)
            && let Some(position) = tile_position(destination)
        {
            changed |= map
                .facts
                .emit_movement_speech(crate::map::facts::MovementSpeech {
                    speaker: actor,
                    position,
                    talk_type: rule.speech_type,
                    text: rule.restore_text.to_owned(),
                    captured_name: None,
                });
        }
        let from_bath = origin_entries.as_ref().is_some_and(|tile| {
            tile.entries
                .iter()
                .any(|(_, entry)| entry.appearance_id == 26100)
        });
        if from_swimming || from_bath {
            next.conditions.remove_type(ConditionType::Outfit);
        }
        if to_swimming {
            // Crystal data/scripts/movements/swimming.lua:24 emits CONST_ME_WATERSPLASH (53).
            if let Some(position) = tile_position(destination) {
                changed |= map.facts.emit_movement_effect(position, 53);
            }
            // Crystal removes harmful conditions before installing the swimming outfit.
            for condition in [
                ConditionType::DamageOverTime(DotElement::Poison),
                ConditionType::DamageOverTime(DotElement::Fire),
                ConditionType::DamageOverTime(DotElement::Energy),
                ConditionType::DamageOverTime(DotElement::Bleeding),
                ConditionType::DamageOverTime(DotElement::Drown),
                ConditionType::DamageOverTime(DotElement::Freezing),
                ConditionType::DamageOverTime(DotElement::Dazzled),
                ConditionType::DamageOverTime(DotElement::Cursed),
                ConditionType::Paralysis,
                ConditionType::Status(StatusKind::Drunk),
                ConditionType::Outfit,
            ] {
                next.conditions.remove_type(condition);
            }
            if let Some(definition) = swimming_definition() {
                let root = GameplayDecisionRoot::from_bytes(
                    runtime.content_pin().server_artifact_digest(),
                );
                let facts = ApplicationFacts {
                    now,
                    base_speed: 1,
                    mana_shield_capacity: 0,
                    target_reentry_protected: false,
                    source_reentry_protected: false,
                    target_is_player: true,
                    decision_root: &root,
                    occurrence: DecisionOccurrenceId::from_bytes([0x53; 16]),
                };
                let _ = next.conditions.apply(
                    &definition,
                    Some("environment:swimming".to_owned()),
                    ConditionSourceKind::Field,
                    &[],
                    &facts,
                );
            }
        }
        let mut enter_bath = false;
        if ids.iter().any(|(_, entry)| entry.appearance_id == 26077)
            && map.facts.movement_item_facts(26100).is_some()
            && let Some(definition) = bath_definition(runtime, map)
        {
            next.conditions.remove_type(ConditionType::Outfit);
            let root =
                GameplayDecisionRoot::from_bytes(runtime.content_pin().server_artifact_digest());
            let facts = ApplicationFacts {
                now,
                base_speed: 1,
                mana_shield_capacity: 0,
                target_reentry_protected: false,
                source_reentry_protected: false,
                target_is_player: true,
                decision_root: &root,
                occurrence: DecisionOccurrenceId::from_bytes([0x42; 16]),
            };
            enter_bath = next
                .conditions
                .apply(
                    &definition,
                    Some("environment:bath".to_owned()),
                    ConditionSourceKind::Field,
                    &[],
                    &facts,
                )
                .is_ok();
        }
        changed |= next != current;
        if next != current {
            let Some(revision) = current.revision().checked_add(1) else {
                return false;
            };
            next.source_set_batch_revision(revision);
            if !self.commit(runtime, actor, session, next) {
                return false;
            }
        }
        changed |= quest_sewer_step(map, origin_entries.as_ref(), &ids);
        // Crystal bath_tub.lua:25-33 StepOut precedes StepIn, including adjacent tubs.
        if let Some(tile) = &origin_entries {
            for (key, entry) in &tile.entries {
                // Crystal snow.lua:3-23. No current actor can enter ghost mode; the
                // rule keeps that distinct from ordinary invisible player conditions.
                if origin != Some(destination)
                    && let Some(appearance) = snow_transform(entry.appearance_id, true, false)
                    && map
                        .facts
                        .start_movement_decay(*key, *entry, appearance, now, SNOW_DECAY_US)
                {
                    changed = true;
                    self.owner_wake.notify_one();
                }
                if entry.appearance_id == 26100 {
                    changed |= map.facts.transform_movement_item(*key, 26077);
                }
            }
        }
        if enter_bath {
            for (key, entry) in &ids {
                if entry.appearance_id == 26077 {
                    changed |= map.facts.transform_movement_item(*key, 26100);
                }
            }
            if let Some(pos) = tile_position(destination) {
                map.facts.emit_movement_effect(pos, 54);
            }
        }
        // trap.lua:59-69 reopens these four closed spike types on every step-out.
        if let Some(TileEntries {
            protection_zone: origin_protection_zone,
            entries,
        }) = origin.and_then(|at| tile_entries(map, at))
        {
            for (key, entry) in entries {
                let pressure = match entry.appearance_id {
                    420 => Some(419),
                    430 => Some(431),
                    453 => Some(452),
                    564 => Some(563),
                    562 => Some(549),
                    10146 => Some(10145),
                    _ => None,
                };
                if let Some(open) = pressure {
                    changed |= transform(map, key, open);
                }
                if !origin_protection_zone
                    && matches!(entry.appearance_id, 2146 | 2148 | 3945 | 44530)
                {
                    changed |= transform_trap(
                        map,
                        key,
                        entry,
                        entry.appearance_id - 1,
                        now,
                        &self.owner_wake,
                    );
                }
            }
        }
        if let Some(at) = tile_position(destination)
            && let Some(&(key, _)) = ids.iter().find(|(key, entry)| {
                *key >> 62 == 2 && entry.appearance_id == 53682 && entry.bound && !entry.pickupable
            })
            && super::super::quest_callbacks::phosphorus::permits_hazard(
                self,
                runtime,
                actor,
                session,
                destination,
                now,
            )
        {
            changed |= map
                .facts
                .consume_timed_movement_item(at, key, 53682, now, || {
                    self.apply_phosphorus_rift_health_loss(runtime, actor, session)
                });
        }
        changed |= super::super::quest_callbacks::phosphorus::root_contact(
            self,
            runtime,
            (actor, session),
            destination,
            now,
        );
        let enabled =
            !protection_zone && ids.iter().filter(|(_, e)| e.appearance_id == 3482).count() <= 1;
        if enabled {
            for (key, entry) in &ids {
                let Some(rule) = trap(entry.appearance_id) else {
                    continue;
                };
                if rule.player_immune {
                    continue;
                }
                // An unavailable policy read cannot grant permission to harm with a jaw trap.
                if rule.optional_pvp_player_immune && optional_pvp != Some(false) {
                    continue;
                }
                // trap.lua:35 transforms before combat (:44), including a blocked hit.
                if !transform_trap(map, *key, *entry, rule.closed, now, &self.owner_wake) {
                    continue;
                }
                changed = true;
                // Crystal data/scripts/movements/trap.lua:36 emits CONST_ME_HITAREA (11).
                if let Some(position) = tile_position(destination) {
                    changed |= map.facts.emit_movement_effect(position, 11);
                }
                let occurrence = Sha256::new()
                    .chain_update(actor.placement_identity())
                    .chain_update(session.as_bytes())
                    .chain_update(now.to_be_bytes())
                    .chain_update(key.to_be_bytes())
                    .chain_update(map.facts.object_revision(*key).to_be_bytes())
                    .finalize();
                let mut bytes = [0; 16];
                bytes.copy_from_slice(&occurrence[..16]);
                let root = GameplayDecisionRoot::from_bytes(
                    runtime.content_pin().server_artifact_digest(),
                );
                let Ok(draw) = deterministic_decision_u64(
                    &root,
                    DecisionOccurrenceId::from_bytes(bytes),
                    "movement.trap.damage",
                    0,
                ) else {
                    continue;
                };
                let damage = crate::spell::uniform_draw(
                    draw,
                    i64::from(rule.minimum_damage),
                    i64::from(rule.maximum_damage),
                );
                let damage = self
                    .get(runtime, actor, session)
                    .and_then(|state| state.equipped_element_protection(rule.element))
                    .and_then(|protection| {
                        oteryn_gameplay_items::equipment_effects::apply_protection(
                            damage, protection,
                        )
                    })
                    .unwrap_or(damage);
                let Ok(damage) = u32::try_from(damage) else {
                    continue;
                };
                let _ = self.apply_creature_damage_native(
                    runtime,
                    actor,
                    session,
                    damage,
                    crate::foundation::owner_timer::SemanticTimeMicros::from_micros(now),
                );
            }
        }
        changed
    }
}

#[cfg(test)]
tokio::task_local! {
    pub(in crate::gameplay_transport) static DIRECT_DOOR_GROUND_BARRIER:
        std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}

/// The most doors one doorway tile carries in a pinned close.
const DOORWAY_DOORS: usize = 4;

/// M06-CLOSE: the doorway a committed movement departed, as it read at that commit: its
/// position and the revision of each door on it. A close, immediate or deferred, acts on
/// this identity only; a door toggled since keeps its later state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::gameplay_transport) struct DepartedDoorway {
    pub(in crate::gameplay_transport) origin: MovementLocalPosition,
    doors: [Option<(u64, u64)>; DOORWAY_DOORS],
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::gameplay_transport) enum DoorClose {
    Busy(crate::gameplay_transport::HolderBusy),
    Done,
    Parked,
    RetrySql,
}

impl DepartedDoorway {
    pub(super) fn has_door(&self) -> bool {
        self.doors.iter().any(Option::is_some)
    }

    fn revision(&self, key: u64) -> Option<u64> {
        self.doors
            .iter()
            .flatten()
            .find(|(door, _)| *door == key)
            .map(|(_, revision)| *revision)
    }
}

impl crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_> {
    /// Pins the doorway at `origin` at the movement's commit. A tile with more doors than a
    /// pin holds pins none of them, so its close declines instead of guessing.
    pub(in crate::gameplay_transport) fn departed_doorway(
        &self,
        origin: MovementLocalPosition,
    ) -> DepartedDoorway {
        let mut doorway = DepartedDoorway {
            origin,
            doors: [None; DOORWAY_DOORS],
        };
        let Some((map, entries)) = self
            .bundle_map()
            .and_then(|map| Some((map, tile_entries(map, origin)?)))
        else {
            return doorway;
        };
        let mut doors = entries
            .entries
            .iter()
            .filter(|(key, _)| map.facts.doors().contains(*key))
            .map(|(key, _)| Some((*key, map.facts.doors().revision(*key))));
        for slot in &mut doorway.doors {
            *slot = doors.next().flatten();
        }
        if doors.next().is_some() {
            doorway.doors = [None; DOORWAY_DOORS];
        }
        doorway
    }

    /// M06-CLOSE: finish durable item moves before toggling the vacated door.
    /// The caller owns the lane. A staged STEP can retry after releasing it,
    /// and a direct USE can keep the committed movement and decline cleanup.
    pub(in crate::gameplay_transport) async fn close_departed_door(
        &self,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
        doorway: DepartedDoorway,
        movement_revision: u64,
    ) -> Result<DoorClose, crate::gameplay_transport::HolderBusy> {
        let mut parked = false;
        let result = crate::gameplay_transport::without_holder_wait(async {
            let outcome = self
                .close_departed_door_once(permit, actor, session, doorway, movement_revision)
                .await;
            parked = outcome == DoorClose::Parked;
            match outcome {
                DoorClose::Busy(busy) => Err(busy),
                outcome => Ok(outcome),
            }
        })
        .await;
        if parked {
            Ok(DoorClose::Parked)
        } else {
            result
        }
    }

    async fn close_departed_door_once(
        &self,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
        doorway: DepartedDoorway,
        movement_revision: u64,
    ) -> DoorClose {
        use crate::gameplay_transport::{connection::UseCommand, item_view::ItemKey, loop_move};
        match self
            .runtime
            .lock()
            .await
            .player_control_facts(actor, session)
        {
            Ok(facts) if facts.control_loss.is_some() => return DoorClose::Parked,
            Ok(_) => {}
            Err(_) => return DoorClose::Done,
        }
        let origin = doorway.origin;
        use crate::map::door::{DoorStepOut, DoorTileItem, door_step_out};
        use crate::map::overlay::AddedItem;
        let (Some(map), Some(position)) = (self.bundle_map(), tile_position(origin)) else {
            return DoorClose::Done;
        };
        let Some(entries) = tile_entries(map, origin) else {
            return DoorClose::Done;
        };
        let doors: Vec<_> = entries
            .entries
            .iter()
            .filter(|(key, facts)| {
                // A door toggled since the departure is not this close's to change.
                doorway.revision(*key) == Some(map.facts.doors().revision(*key))
                    && matches!(
                        door_step_out::<ItemKey>(facts.appearance_id, position, false, None, &[]),
                        DoorStepOut::Close { .. }
                    )
            })
            .copied()
            .collect();
        if doors.is_empty() {
            return DoorClose::Done;
        }
        let (index, destination) = {
            let runtime = self.runtime.lock().await;
            match runtime.player_control_facts(actor, session) {
                Ok(facts) if facts.control_loss.is_some() => return DoorClose::Parked,
                Ok(_) => {}
                Err(_) => return DoorClose::Done,
            }
            let Ok(at) = runtime.read_actor_position(actor) else {
                return DoorClose::Done;
            };
            let Some(at) = tile_position(at.position()) else {
                return DoorClose::Done;
            };
            if crate::gameplay_transport::map_door::doorway_occupied(&runtime, actor, at, position)
            {
                return DoorClose::Done;
            }
            let destination = door_step_out_destination(self, &runtime, map, actor, position);
            (
                crate::gameplay_transport::item_ref_admission::pinned_index(
                    &runtime,
                    self.active_generation,
                ),
                destination,
            )
        };
        let Some(index) = index else {
            return DoorClose::Done;
        };
        let Some(native) = self
            .active_generation
            .and_then(crate::content::ActiveGeneration::native_gameplay)
        else {
            return DoorClose::Done;
        };
        let movable = |facts: &EntryFacts| {
            use crate::content::ReferenceItemField;
            let oteryn_protocol_oteryn::world_map::MapDefinition::Item(reference) =
                facts.definition
            else {
                return false;
            };
            let Some((key, revision)) = index.definition_at(reference) else {
                return false;
            };
            native.item_policy(key, revision).is_some_and(|policy| {
                matches!(&policy.record().semantics.physical, ReferenceItemField::Known(physical) if physical.movable == ReferenceItemField::Known(true))
            })
        };
        #[cfg(test)]
        if let Ok(barrier) = DIRECT_DOOR_GROUND_BARRIER.try_with(std::sync::Arc::clone) {
            barrier.0.notify_one();
            barrier.1.notified().await;
        }
        let ground =
            match loop_move::loop_ground_in_lane(self, permit, map.overlay.base(), index).await {
                Ok(ground) => ground,
                Err(loop_move::LaneGroundError::HolderBusy(busy)) => return DoorClose::Busy(busy),
                Err(loop_move::LaneGroundError::Unavailable) => return DoorClose::Done,
            };
        let mut items = Vec::new();
        for (key, facts) in &entries.entries {
            if map.facts.doors().contains(*key) || !movable(facts) {
                continue;
            }
            let Some((_, ordinal)) = crate::map::view::placement_of(*key) else {
                return DoorClose::Done;
            };
            if ground
                .overlay()
                .tile(position)
                .is_some_and(|tile| tile.is_hidden(ordinal))
            {
                continue;
            }
            items.push(DoorTileItem {
                item: ItemKey::MapBase {
                    bundle_digest: map.overlay.base().digest(),
                    placement_key: *key,
                    reset_epoch: self.reset_epoch,
                },
                movable: true,
                corpse: false,
            });
        }
        if let Some(tile) = ground.overlay().tile(position) {
            for entry in tile.added() {
                let AddedItem::Ground(item) = entry.item() else {
                    continue;
                };
                // Corpses have a separate runtime/custody owner and never enter this loop-drop
                // projection. Temporal fields are immovable and are left on their own lane.
                let Some(facts) = ground.facts(&map.facts).added_entry(entry.item()) else {
                    return DoorClose::Done;
                };
                items.push(DoorTileItem {
                    item: ItemKey::Instance(item.item_instance_id),
                    movable: facts.pickupable && movable(&facts),
                    corpse: false,
                });
            }
        }
        for (key, facts) in doors {
            // The revision pinned at the commit, never the door as it reads now.
            let Some(revision) = doorway
                .revision(key)
                .filter(|pinned| map.facts.doors().revision(key) == *pinned)
            else {
                // Toggled since the departure: that later state is not this close's to change.
                continue;
            };
            let DoorStepOut::Close {
                item_moves,
                closed_id: _,
            } = door_step_out(facts.appearance_id, position, false, destination, &items)
            else {
                continue;
            };
            let fence = if item_moves.is_empty() {
                None
            } else {
                match CheckoutResult::classify(self.current_quest_fence_durable(session).await)
                    .checkout_outcome()
                {
                    CheckoutOutcome::Acquired(Some(fence)) => Some(fence.item_fence()),
                    CheckoutOutcome::Busy(busy) => return DoorClose::Busy(busy),
                    CheckoutOutcome::Acquired(None) => return DoorClose::Done,
                    CheckoutOutcome::Failed(error) => {
                        return if loop_move::retryable_move_error(&error) {
                            DoorClose::RetrySql
                        } else {
                            DoorClose::Done
                        };
                    }
                }
            };
            for (item, to) in item_moves {
                let mut hasher = Sha256::new()
                    .chain_update(b"oteryn:door-step-out:v1")
                    .chain_update(actor.placement_identity())
                    .chain_update(self.reset_epoch.to_be_bytes())
                    .chain_update(movement_revision.to_be_bytes())
                    .chain_update(key.to_be_bytes());
                match item {
                    ItemKey::Instance(id) => hasher.update(id),
                    ItemKey::MapBase {
                        bundle_digest,
                        placement_key,
                        ..
                    } => {
                        hasher.update(bundle_digest);
                        hasher.update(placement_key.to_be_bytes());
                    }
                    _ => return DoorClose::Done,
                }
                let digest = hasher.finalize();
                let mut id = [0; 8];
                id.copy_from_slice(&digest[..8]);
                let command = UseCommand {
                    game_session_id: session,
                    command_id: u64::from_be_bytes(id).max(1),
                    item_fence: fence,
                };
                let result = loop_move::relocate_source_item(
                    self,
                    permit,
                    actor,
                    command,
                    item,
                    loop_move::SourceItemOrigin::Door {
                        tile: position,
                        key,
                        revision,
                    },
                    to,
                )
                .await;
                use crate::gameplay_transport::item_move::LoopMoveResult;
                match result {
                    Ok(LoopMoveResult::Committed) => {}
                    Ok(LoopMoveResult::HolderBusy(busy)) => return DoorClose::Busy(busy),
                    Err(loop_move::SourceRelocationControlLost) => return DoorClose::Parked,
                    Ok(LoopMoveResult::Retry | LoopMoveResult::Busy) => return DoorClose::RetrySql,
                    Ok(
                        LoopMoveResult::Refused(_)
                        | LoopMoveResult::TooFar
                        | LoopMoveResult::Unknown,
                    ) => return DoorClose::Done,
                }
            }
            let runtime = self.runtime.lock().await;
            match runtime.player_control_facts(actor, session) {
                Ok(facts) if facts.control_loss.is_some() => return DoorClose::Parked,
                Ok(_) => {}
                Err(_) => return DoorClose::Done,
            }
            let Ok(at) = runtime.read_actor_position(actor) else {
                return DoorClose::Done;
            };
            let Some(at) = tile_position(at.position()) else {
                return DoorClose::Done;
            };
            let occupied = crate::gameplay_transport::map_door::doorway_occupied(
                &runtime, actor, at, position,
            );
            // Same CAS/revision/cache invalidation as explicit USE. Closing requires no
            // level/storage predicate: only opening is gated by those donor requirements.
            if !matches!(
                map.facts
                    .doors()
                    .toggle(key, revision, occupied, u32::MAX, true),
                Some(crate::map::door::DoorUse::Toggled { open: false, .. })
            ) {
                return DoorClose::Done;
            }
            items.clear();
        }
        DoorClose::Done
    }
}

pub(in crate::gameplay_transport) fn door_step_out_destination(
    admission: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    runtime: &crate::foundation::ChannelRuntimeV1,
    map: &crate::map::boot::BundleMap,
    actor: ExactActorRef,
    position: TilePos,
) -> Option<TilePos> {
    // Crystal closing_door.lua queries east first, then south, with the same facts.
    // It probes with the departing creature, including when it has just arrived
    // on this candidate tile.
    crate::map::door::door_step_out_destination(position, |tile| {
        let cell = MovementLocalPosition {
            x: i32::from(tile.x),
            y: i32::from(tile.y),
            floor: -i16::from(tile.floor),
        };
        admission
            .movement_cells()
            .index()
            .lookup(
                admission.movement_cells().scope(),
                crate::content::LogicalCell {
                    x: cell.x,
                    y: cell.y,
                    z: i32::from(cell.floor),
                },
            )
            .ok()
            == Some(crate::content::CollisionClass::Walkable)
            && !map.facts.doors().blocks(tile)
            && runtime.position_occupied_by_other(actor, cell) == Ok(false)
            && runtime.reserved_into_by_own_pending(actor, cell) == Ok(false)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use oteryn_gameplay_domain::domain::condition::ConditionValues;

    #[tokio::test]
    async fn jaw_trap_busy_is_queued_instead_of_rejected() {
        let result = crate::gameplay_transport::detect_parked_command(async {
            let policy = command_movement_policy::<()>(Err(HolderBusy::for_test()));
            assert!(policy.is_none());
            crate::movement::MovementError::Blocked
        })
        .await;
        assert!(result.is_err());
    }

    // Exercise the same bundle projection and actor owner as committed paced movement.
    fn movement_case(
        before: u16,
        after: u16,
        protection_zone: bool,
        reverses: bool,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        use crate::gameplay_transport::actor_spell::tests::{FACTS, runtime_with_player};
        use crate::map::boot::{self, BundleCollisionIndexExt};
        use std::num::NonZeroU32;
        let (mut runtime, actor, session) = runtime_with_player(0x71);
        runtime
            .initialize_first_entry_position(actor)
            .map_err(|e| format!("{e:?}"))?;
        let mut states = ChannelSpellStates::default();
        states
            .initialize(
                &runtime,
                actor,
                session,
                FACTS,
                (0, 0),
                oteryn_simulation_determinism::SemanticTimeMicros::from_micros(0),
            )
            .ok_or("state")?;
        let keys = (
            format!("oteryn:item.tibia.i{before}"),
            format!(
                "oteryn:item.tibia.i{}",
                if before == after { 100 } else { after }
            ),
        );
        let (bytes, mut pins) = boot::tests::bundle_with_item_ids((&keys.0, 0), (&keys.1, 1));
        let mut bundle = oteryn_world_bundle::writer::read(&bytes)?;
        for tile in &mut bundle.sectors[0].tiles {
            if tile.x == 6 && protection_zone {
                tile.flags = 1;
            }
            if tile.x == 6 && before == 26077 {
                tile.house = 42;
            }
        }
        let bytes = oteryn_world_bundle::writer::write(
            &bundle.manifest,
            &bundle.sectors,
            &Default::default(),
        )?;
        pins.digest = oteryn_world_bundle::writer::read(&bytes)?.digest;
        let pos = TilePos {
            x: 6,
            y: 0,
            floor: -7,
        };
        let base = crate::map::load(&bytes, &pins).map_err(|e| format!("{e:?}"))?;
        let booted = boot::boot(
            &bytes,
            &boot::BootPins {
                map_revision: crate::map::overlay::map_revision(&base),
                bundle: pins,
                start: pos,
            },
            actor.world_id(),
            actor.channel_id().ok_or("channel")?,
            |key| {
                Some(crate::map::facts::ItemDefinition {
                    reference: NonZeroU32::new(if key == keys.0 {
                        1
                    } else if key == keys.1 {
                        2
                    } else if (before == 26077 && key == "oteryn:item.tibia.i26087")
                        || ((before == 799 || (6580..=6593).contains(&before))
                            && key
                                == format!(
                                    "oteryn:item.tibia.i{}",
                                    if before == 799 { 6594 } else { before + 15 }
                                ))
                    {
                        3
                    } else {
                        return None;
                    })?,
                    solid: Some(false),
                    // Model an unplaced footprint with conservative unknown physical metadata.
                    blocks_projectile: (before == 799 || (6580..=6593).contains(&before))
                        && key
                            == format!(
                                "oteryn:item.tibia.i{}",
                                if before == 799 { 6594 } else { before + 15 }
                            ),
                    pickupable: before == 26077 && key == keys.0,
                    door: false,
                })
            },
        )
        .map_err(|e| format!("{e:?}"))?;
        let room = crate::content::qualify_native_entry_room(actor.world_id())
            .map_err(|e| format!("{e:?}"))?;
        let cells = booted
            .movement_cells(room.movement_cells())
            .map_err(|e| format!("{e:?}"))?;
        let crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(collision) =
            cells.index()
        else {
            return Err("bundle collision".into());
        };
        let map = collision.map();
        let at = MovementLocalPosition {
            x: 6,
            y: 0,
            floor: 7,
        };
        let away = MovementLocalPosition { x: 1, ..at };
        let key = placement_key(pos, 1).ok_or("placement")?;
        let current = || map.facts.base_entry(pos, 1, 0).map(|e| e.appearance_id);
        let health = states
            .get(&runtime, actor, session)
            .ok_or("player")?
            .vitals()
            .health;
        let revision = map.facts.object_revision(key);
        assert_eq!(current(), Some(before));
        assert_eq!(
            states.stage_special_movement_step(
                &runtime,
                map,
                actor,
                session,
                1,
                Some(away),
                at,
                Some(false)
            ),
            // Crystal yellow_pillow.lua:9-10 changes presentation with an unchanged item.
            before != after || before == 2397
        );
        assert_eq!(current(), Some(after));
        if trap(before).is_some_and(|rule| !rule.player_immune) && !protection_zone {
            assert_eq!(
                map.facts
                    .movement_effects_since(0)
                    .iter()
                    .map(|(_, _, effect)| *effect)
                    .collect::<Vec<_>>(),
                vec![11],
                "Crystal trap.lua:36 effect reaches the movement occurrence stream"
            );
        }
        if before == 26077 {
            assert!(map.facts.house_tile(pos), "bath tubs are house furniture");
            let state = states.get(&runtime, actor, session).ok_or("state")?;
            use oteryn_gameplay_foundation::foundation::condition::TemporaryDisplayedAppearance;
            assert!(
                matches!(state.owned_conditions().displayed_temporary_appearance_at(60_000_000),
                Some(TemporaryDisplayedAppearance::Item(item)) if item.definition_key() == "oteryn:item.tibia.i26087")
            );
            assert!(!map.facts.base_entry(pos, 1, 0).ok_or("tub")?.pickupable);
            assert_eq!(
                map.facts
                    .movement_effects_since(0)
                    .iter()
                    .map(|(_, _, effect)| *effect)
                    .collect::<Vec<_>>(),
                vec![54]
            );
        }
        if before == 2397 {
            let speech = map.facts.movement_speech_since(0);
            assert_eq!(speech.len(), 1);
            assert_eq!(
                (
                    speech[0].1.speaker,
                    speech[0].1.text.clone(),
                    speech[0].1.talk_type
                ),
                (actor, "Faaart!".to_owned(), 36)
            );
            assert_eq!(
                map.facts
                    .movement_effects_since(0)
                    .iter()
                    .map(|(_, _, effect)| *effect)
                    .collect::<Vec<_>>(),
                vec![3]
            );
        }
        assert_eq!(
            states
                .get(&runtime, actor, session)
                .ok_or("player")?
                .vitals()
                .health,
            health
        );
        if before == after {
            assert_eq!(map.facts.object_revision(key), revision);
        }
        states.stage_special_movement_step(
            &runtime,
            map,
            actor,
            session,
            2,
            Some(at),
            away,
            Some(false),
        );
        if before == 799 || (6580..=6593).contains(&before) {
            assert_eq!(
                current(),
                Some(if before == 799 { 6594 } else { before + 15 }),
                "Crystal snow.lua:14-17 transforms only on StepOut"
            );
            assert!(
                !map.facts
                    .base_entry(pos, 1, 0)
                    .ok_or("snow")?
                    .blocks_projectile,
                "footprints retain the original ground's projectile policy"
            );
            assert_eq!(map.facts.next_movement_decay_time(), Some(10_000_002));
            assert_eq!(map.facts.expire_movement_items(10_000_001), 0);
            assert_eq!(
                current(),
                Some(if before == 799 { 6594 } else { before + 15 })
            );
            assert_eq!(map.facts.expire_movement_items(10_000_002), 1);
            assert_eq!(current(), Some(before));
            assert_eq!(map.facts.next_movement_decay_time(), None);
            assert_eq!(map.facts.expire_movement_items(10_000_002), 0);
            states.stage_special_movement_step(
                &runtime,
                map,
                actor,
                session,
                20_000_000,
                Some(at),
                away,
                Some(false),
            );
            assert!(map.facts.transform_movement_item(key, before));
            let revision = map.facts.object_revision(key);
            assert_eq!(
                map.facts.expire_movement_items(30_000_000),
                0,
                "stale decay cannot overwrite a later transform"
            );
            assert_eq!(map.facts.object_revision(key), revision);
        }
        if before == 26077 {
            assert!(
                map.facts.base_entry(pos, 1, 0).ok_or("tub")?.pickupable,
                "leaving restores the original movable tub"
            );
            assert!(
                states
                    .get(&runtime, actor, session)
                    .ok_or("state")?
                    .owned_conditions()
                    .displayed_temporary_appearance_at(2)
                    .is_none()
            );
        }
        assert_eq!(current(), Some(if reverses { before } else { after }));
        Ok(())
    }

    #[test]
    fn m10_special_tiles_step_in_and_out_include_protection_zones()
    -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(|| {
                for pz in [false, true] {
                    for (before, after) in [
                        (419, 420),
                        (431, 430),
                        (452, 453),
                        (563, 564),
                        (549, 562),
                        (10145, 10146),
                    ] {
                        movement_case(before, after, pz, true)?;
                    }
                }
                Ok(())
            })?
            .join()
            .map_err(|_| "movement test thread")?
    }

    #[test]
    fn m10_decay_tiles_step_in_without_pressure_step_out()
    -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(|| {
                for before in [293, 475, 1066] {
                    movement_case(before, before + 1, false, false)?;
                }
                Ok(())
            })?
            .join()
            .map_err(|_| "movement test thread")?
    }

    #[test]
    fn m10_wolf_trap_player_step_never_transforms_or_damages()
    -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(|| movement_case(12368, 12368, false, false))?
            .join()
            .map_err(|_| "movement test thread")?
    }

    #[test]
    fn m10_move_yellow_pillow_emits_poff_on_player_step()
    -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        assert_eq!(pillow_speech(2397, true, true), None);
        assert_eq!(pillow_speech(2397, false, false), None);
        assert_eq!(pillow_speech(2398, true, false), None);
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(|| movement_case(2397, 2397, false, false))?
            .join()
            .map_err(|_| "pillow test thread")?
    }

    #[test]
    fn m10_move_bath_tub_item_outfit_and_house_tub_restore_on_exit()
    -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(|| movement_case(26077, 26100, false, true))?
            .join()
            .map_err(|_| "bath tub test thread")?
    }

    #[test]
    fn snowbunny_stages_at_most_one_progress_operation_per_footprint() -> Result<(), &'static str> {
        let mut bytes = [0; 16];
        bytes[6] = 0x70;
        bytes[8] = 0x80;
        let session = GameSessionId::decode(&bytes).map_err(|_| "session")?;
        let actor = [3; 16];
        let first = snow_footprint_event(actor, session, 1, 2, 0);
        assert_eq!(first, snow_footprint_event(actor, session, 1, 2, 0));
        assert_ne!(first, snow_footprint_event(actor, session, 2, 2, 0));
        assert_ne!(first, snow_footprint_event(actor, session, 1, 3, 0));
        assert_ne!(first, snow_footprint_event(actor, session, 1, 2, 1));
        Ok(())
    }

    #[test]
    fn m10_move_snow_step_out_all_ids_decay_back()
    -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        assert_eq!(snow_transform(799, true, true), None);
        assert_eq!(snow_transform(799, false, false), None);
        assert_eq!(snow_transform(6594, true, false), None);
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(|| {
                for before in [799].into_iter().chain(6580..=6593) {
                    movement_case(before, before, false, false)?;
                }
                Ok(())
            })?
            .join()
            .map_err(|_| "snow test thread")?
    }

    #[test]
    fn every_crystal_trap_has_transform_damage_element_and_optional_pvp_rule() {
        assert_eq!(
            trap(2145).map(|r| (r.closed, r.minimum_damage, r.maximum_damage)),
            Some((2146, 50, 100))
        );
        assert_eq!(trap(2147).map(|r| r.closed), Some(2148));
        assert!(trap(3482).is_some_and(|r| r.optional_pvp_player_immune));
        assert!(
            trap(3944)
                .is_some_and(|r| r.element == ReferenceResistanceKind::Earth && r.closed == 3945)
        );
        assert!(trap(12368).is_some_and(|r| r.player_immune));
        assert_eq!(trap(44529).map(|r| r.closed), Some(44530));
    }

    #[test]
    fn swimming_uses_crystals_permanent_look_267() {
        assert_eq!(
            swimming_definition().and_then(|d| match d.values() {
                ConditionValues::Outfit { look_type, .. } => Some(look_type),
                _ => None,
            }),
            Some(267)
        );
    }
}
