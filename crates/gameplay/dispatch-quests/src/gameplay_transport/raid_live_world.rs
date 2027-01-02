//! Raid placement borrows the existing physical Item/Map transaction and the
//! current Channel creature owner. No detached map snapshot grants a spawn.

pub mod cake;
pub mod feroxa_map;
pub mod feroxa_spectators;
pub mod pale_count;

use crate::content::QualifiedNativeEntryRoom;
use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::monster_turn_facts::{FactArea, MonsterTurnFacts};
use crate::durability::raid_runner::{
    CommittedRaidAction, CommittedRaidStep, RaidCreaturePlan, RaidPlacementOutcome,
};
use crate::durability::{CheckoutOutcome, DurabilityError};
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementLocalPosition};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::map::boot::BundleCollisionIndexExt;
use crate::map::view::MapFacts;
use crate::movement::monster_map::CurrentMonsterMap;
use oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmissionRefusal;
use oteryn_gameplay_encounter_rules::raid::{
    CatalogueSpawnMode, MAX_CREATURES, RAID_PLACEMENT_ATTEMPTS, RaidArea, RaidPosition, RaidRandom,
    SelectedRaid,
};
use oteryn_gameplay_entities::carrier::{NativeRaidSpawnSpec, RaidSpawnIdentity, RaidSpawnOutcome};
use std::collections::BTreeSet;

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    #[allow(clippy::result_unit_err)]
    pub async fn apply_raid_wave(
        &self,
        step: &CommittedRaidStep,
        selected: &SelectedRaid,
        seed: [u8; 32],
    ) -> Result<Option<Vec<RaidPlacementOutcome>>, ()> {
        let CommittedRaidAction::Wave {
            creatures, wave, ..
        } = &step.action
        else {
            return Err(());
        };
        if creatures.len() > usize::from(MAX_CREATURES) {
            return Err(());
        }
        let mut identities = BTreeSet::new();
        for creature in creatures {
            let identity = creature.identity;
            let entry = selected
                .definition
                .waves
                .get(usize::from(identity.wave))
                .and_then(|wave| wave.entries.get(usize::from(identity.entry)))
                .ok_or(())?;
            if identity.wave != *wave
                || identity.index >= entry.count
                || creature.creature != entry.creature
                || creature.area_anchor != entry.area_anchor
                || !identities.insert(identity)
            {
                return Err(());
            }
        }
        let room = self.rooms().gate_monster_ai().ok_or(())?;
        let native = self
            .active_generation
            .and_then(|generation| generation.native_gameplay())
            .ok_or(())?;
        let areas = creatures
            .iter()
            .map(|creature| &creature.area_anchor)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .filter_map(|anchor| selected.areas.get(anchor))
            .map(|area| FactArea::new(local(area.from), local(area.to)))
            .collect::<Vec<_>>();
        if let Some(facts) = self.host.area_facts(room, native, &areas).await {
            return self
                .apply_raid_wave_from_memory(step, (selected, seed), (room, native), &facts)
                .await;
        }
        // Preserve the existing physical owner's lock order: lane, runtime,
        // Item transaction, then LocalObjectRuntime.
        let budget = AdmissionRetryBudget::for_command(self.root);
        let (permit, mut runtime, pass) = loop {
            match self.host.try_spell_lane_permit().await.checkout_outcome() {
                CheckoutOutcome::Acquired(permit) => {
                    let runtime = self.runtime.lock().await;
                    match self.root.checkout_semantic_pass().checkout_outcome() {
                        CheckoutOutcome::Acquired(pass) => break (permit, runtime, pass),
                        CheckoutOutcome::Busy(_) => drop((runtime, permit)),
                        CheckoutOutcome::Failed(error) => {
                            oteryn_gameplay_dispatch_core::gameplay_transport::report_checkout_failure(&error);
                            return Err(());
                        }
                    }
                }
                CheckoutOutcome::Busy(_) => {
                    if !budget
                        .retries_unavailable(AdmissionRefusal::Unavailable)
                        .await
                    {
                        return Ok(None);
                    }
                    continue;
                }
                CheckoutOutcome::Failed(error) => {
                    oteryn_gameplay_dispatch_core::gameplay_transport::report_checkout_failure(
                        &error,
                    );
                    return Err(());
                }
            }
            if !budget
                .retries_unavailable(AdmissionRefusal::Unavailable)
                .await
            {
                return Ok(None);
            }
        };
        let binding = runtime.binding();
        if binding.channel_id() != Some(step.identity.channel)
            || binding.scope_generation() != step.identity.generation
            || binding.world_id() != self.world_id
        {
            return Err(());
        }
        let mut context = (self, &mut *runtime, &permit, room, native, step, selected);
        let result = pass.run_with_context(&mut context, move |holder, deadline, context| {
            Box::pin(async move {
                use crate::durability::spell_item_transaction::assert_spell_item_scope_in_transaction; use crate::durability::spell_item_transaction::begin_spell_owner_transaction;
                let (owner, runtime, permit, room, native, step, selected) = context;
                let binding = runtime.binding();
                let mut tx = begin_spell_owner_transaction(holder, deadline).await?;
                let authority = assert_spell_item_scope_in_transaction(
                    &mut tx, permit, owner.root, owner.character, owner.holder,
                    binding.runtime_scope(), binding.scope_generation().get(),
                ).await.map_err(oteryn_gameplay_dispatch_core::gameplay_transport::spell_item_durability_error)?;
                let crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(index) = room.movement_cells().index()
                else { return Err(DurabilityError::Unavailable); };
                if !crate::durability::raid_runner::raid_effect_pending_in_transaction(
                    &mut tx, owner.holder, step, owner.world_id, owner.reset_epoch,
                    index.map().overlay.base().digest(),
                ).await? { return Err(DurabilityError::Unavailable); }
                // Identity comes from the currently locked firing, never a creature name
                // or a retained proposal. The existing owner already proved this effect's
                // world, reset, content, Channel generation and native action body above.
                let raid_key: String = sqlx::query_scalar("SELECT raid_key FROM game_world_raid_firings WHERE firing_id=encode($1,'hex')::uuid")
                    .bind(step.identity.firing_id.as_slice()).fetch_one(&mut *tx).await?;
                let grimvale = raid_key == GRIMVALE.raid;
                if grimvale && !crate::durability::world_event::changes::callbacks::require(
                    &mut tx, owner.world_id, owner.reset_epoch,
                    GRIMVALE.entry,
                ).await? {
                    // Refusal is denial-only: revoke a retained local entry too.
                    let _ = project_grimvale_portal(index.map(), false);
                    return Err(DurabilityError::Unavailable);
                }
                let objects = owner.door.lock().await;
                let mut map = CurrentMonsterMap::new(&mut tx, &authority, runtime, room, &objects, native);
                let placed = owner.place_raid_wave(
                    runtime, &mut map, index.map(), step, (&**selected, seed), &raid_key,
                ).await?;
                // Every live consumer finished while the physical Item lock
                // was held. This transaction only read current world facts.
                drop(map);
                tx.rollback().await.map_err(|_| DurabilityError::Unavailable)?;
                Ok(placed)
            })
        }).await;
        let (outcomes, moves) = match crate::durability::CheckoutResult::classify(result)
            .checkout_outcome()
        {
            CheckoutOutcome::Acquired(result) => result,
            CheckoutOutcome::Busy(_) => return Ok(None),
            CheckoutOutcome::Failed(error) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::report_checkout_failure(&error);
                return Err(());
            }
        };
        self.stage_raid_ejections(&runtime, moves).await?;
        Ok(Some(outcomes))
    }

    /// The same wave over the Channel's Item facts in memory. The effect was proven
    /// pending just before, with no guard held; its acknowledgement proves it again.
    #[allow(clippy::result_unit_err)]
    pub async fn apply_raid_wave_from_memory(
        &self,
        step: &CommittedRaidStep,
        selection: (&SelectedRaid, [u8; 32]),
        (room, native): (&QualifiedNativeEntryRoom, &NativeGameplayState),
        facts: &MonsterTurnFacts,
    ) -> Result<Option<Vec<RaidPlacementOutcome>>, ()> {
        let crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(index) =
            room.movement_cells().index()
        else {
            return Err(());
        };
        let proof = self
            .root
            .prove_raid_effect(
                self.holder,
                step,
                self.world_id,
                self.reset_epoch,
                index.map().overlay.base().digest(),
            )
            .await
            .and_then(|proof| proof.ok_or(DurabilityError::Unavailable));
        let proof = match crate::durability::CheckoutResult::classify(proof).checkout_outcome() {
            CheckoutOutcome::Acquired(proof) => proof,
            CheckoutOutcome::Busy(_) => return Ok(None),
            CheckoutOutcome::Failed(error) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::report_checkout_failure(&error);
                return Err(());
            }
        };
        if !proof.portal_permitted {
            // Refusal is denial-only: revoke a retained local entry too.
            let _ = project_grimvale_portal(index.map(), false);
            return Err(());
        }
        let _permit = self.host.optional_spell_lane_permit().await.ok_or(())?;
        let mut runtime = self.runtime.lock().await;
        let binding = runtime.binding();
        if binding.channel_id() != Some(step.identity.channel)
            || binding.scope_generation() != step.identity.generation
            || binding.world_id() != self.world_id
        {
            return Err(());
        }
        let objects = self.door.lock().await;
        let mut map = CurrentMonsterMap::from_facts(facts, &runtime, room, &objects, native);
        let (outcomes, moves) = self
            .place_raid_wave(
                &mut runtime,
                &mut map,
                index.map(),
                step,
                selection,
                &proof.raid_key,
            )
            .await
            .map_err(|_| ())?;
        // The object guard ends before the spell states are taken.
        drop(map);
        drop(objects);
        self.stage_raid_ejections(&runtime, moves).await?;
        Ok(Some(outcomes))
    }

    /// Place every creature of one proven wave. The map decides from its own
    /// source: the caller's transaction, or the facts in memory.
    pub async fn place_raid_wave(
        &self,
        runtime: &mut ChannelRuntimeV1,
        map: &mut CurrentMonsterMap<'_, '_>,
        bundle: &crate::map::boot::BundleMap,
        step: &CommittedRaidStep,
        (selected, seed): (&SelectedRaid, [u8; 32]),
        raid_key: &str,
    ) -> Result<(Vec<RaidPlacementOutcome>, Vec<RaidEjection>), DurabilityError> {
        let grimvale = raid_key == GRIMVALE.raid;
        let random = RaidRandom::new(seed, step.identity.firing_id);
        let stamp = runtime
            .issue_owner_work()
            .map_err(|_| DurabilityError::Unavailable)?;
        let mut placement = PlacementContext {
            random: &random,
            selected,
            bundle,
            remaining_reads: usize::from(MAX_CREATURES) * usize::from(RAID_PLACEMENT_ATTEMPTS),
            stamp,
            firing: step.identity.firing_id,
        };
        let retained: BTreeSet<_> = runtime
            .raid_creatures(step.identity.firing_id)
            .map_err(|_| DurabilityError::Unavailable)?
            .into_iter()
            .map(|row| row.identity)
            .collect();

        let CommittedRaidAction::Wave { creatures, .. } = &step.action else {
            return Err(DurabilityError::InvalidStoredState);
        };
        let mut outcomes = Vec::with_capacity(creatures.len());
        for creature in creatures {
            let identity = RaidSpawnIdentity {
                firing_id: step.identity.firing_id,
                wave: creature.identity.wave,
                entry: creature.identity.entry,
                index: creature.identity.index,
            };
            let policy = runtime
                .companion_policy(creature.creature.as_str())
                .map_err(|_| DurabilityError::Unavailable)?;
            let spec = NativeRaidSpawnSpec::qualified(
                creature.creature.as_str(),
                &policy.definition_revision,
                runtime.content_pin().server_artifact_digest(),
                selected
                    .boss_entries
                    .contains(&(identity.wave, identity.entry)),
            )
            .and_then(|spec| {
                if raid_key.starts_with("oteryn:raid.") {
                    spec.with_raid_key(raid_key)
                } else {
                    Ok(spec)
                }
            })
            .map_err(|_| DurabilityError::Unavailable)?;
            // A retry returns the original success/failure before map
            // lookup. A dead actor never becomes a second spawn.
            let at = if retained.contains(&identity) {
                None
            } else {
                placement.select(map, runtime, creature).await?
            };
            if !map.validate_transaction(runtime).await {
                return Err(DurabilityError::Unavailable);
            }
            let forced = selected
                .spawn_modes
                .get(&(identity.wave, identity.entry))
                .is_some_and(|mode| matches!(mode, CatalogueSpawnMode::Single));
            let area = selected.areas.get(&creature.area_anchor).copied();
            let receipt = runtime
                .realize_raid_spawn(stamp, identity, &spec, at.map(local), |owner, at| {
                    // `select` proved the tile: the ordinary admission, or the
                    // ground of a forced single spawn.
                    let view = map.view();
                    Some(
                        view.matches(owner)
                            && (view.admits(at) || forced && view.source_ground(at) == Some(true))
                            && non_house(bundle, at),
                    )
                })
                .map_err(|_| DurabilityError::Unavailable)?;
            let placed = matches!(receipt.outcome, RaidSpawnOutcome::Placed(_));
            if !placed && !receipt.replayed {
                log_unplaced(map, runtime, bundle, raid_key, creature, area, at);
            }
            outcomes.push(RaidPlacementOutcome {
                identity: creature.identity,
                placed,
            });
        }
        let mut moves = Vec::new();
        if grimvale
            && is_final_wave(
                selected,
                match &step.action {
                    CommittedRaidAction::Wave { wave, .. } => *wave,
                    _ => return Err(DurabilityError::InvalidStoredState),
                },
            )
            && !grimvale_portal_is_open(bundle)
        {
            // Crystal grimvale.lua final(): current players within the
            // same-floor 18-tile spectator square leave before entry opens.
            let players: Vec<_> = runtime
                .positioned_melee_player_rows()
                .map_err(|_| DurabilityError::Unavailable)?
                .into_iter()
                .filter_map(|(actor, position, session)| {
                    let at = position.position();
                    session
                        .filter(|_| {
                            at.floor == GRIMVALE.origin.2
                                && (GRIMVALE.room_x.0..=GRIMVALE.room_x.1).contains(&at.x)
                                && (GRIMVALE.room_y.0..=GRIMVALE.room_y.1).contains(&at.y)
                        })
                        .map(|session| (actor, position, session))
                })
                .collect();
            let closed = crate::map::floor::BundleDoors(bundle.facts.doors());
            let destination = MovementLocalPosition {
                x: GRIMVALE.exit.0,
                y: GRIMVALE.exit.1,
                floor: GRIMVALE.exit.2,
            };
            let proofs = players
                .iter()
                .map(|(actor, position, session)| {
                    crate::map::floor::prepare_quest_encounter_ejection(
                        runtime,
                        self.movement_cells(),
                        *actor,
                        *session,
                        *position,
                        destination,
                        &closed,
                    )
                    .map_err(|_| DurabilityError::Unavailable)
                })
                .collect::<Result<Vec<_>, _>>()?;
            let snapshots = runtime
                .commit_quest_relocation(proofs, || project_grimvale_portal(bundle, true))
                .map_err(|_| DurabilityError::Unavailable)?;
            moves.extend(players.into_iter().zip(snapshots).map(
                |((actor, position, session), to)| {
                    (actor, session, position.position(), to.position())
                },
            ));
        }
        Ok((outcomes, moves))
    }

    #[allow(clippy::result_unit_err)]
    pub async fn stage_raid_ejections(
        &self,
        runtime: &ChannelRuntimeV1,
        moves: Vec<RaidEjection>,
    ) -> Result<(), ()> {
        if !moves.is_empty() {
            let map = self.bundle_map().ok_or(())?;
            let mut states = self.states.spell_states.lock().await;
            for (actor, session, from, to) in moves {
                states.stage_special_movement_step(
                    runtime,
                    map,
                    actor,
                    session,
                    self.owner_now().get(),
                    Some(from),
                    to,
                    None,
                );
                states.stage_underwater_step(
                    runtime,
                    actor,
                    session,
                    self.owner_now().get(),
                    oteryn_gameplay_dispatch_core::gameplay_transport::paced_movement::underwater_drown::underwater(map, from),
                    oteryn_gameplay_dispatch_core::gameplay_transport::paced_movement::underwater_drown::underwater(map, to),
                );
            }
        }
        Ok(())
    }
}

/// One player moved out before the portal opened, with both positions.
pub type RaidEjection = (
    ExactActorRef,
    GameSessionId,
    MovementLocalPosition,
    MovementLocalPosition,
);

/// Crystal grimvale.lua final() ejects players and opens entry even if
/// Game.createMonster subsequently fails. A failed spawn remains a failed receipt.
/// Until-reset completion retains this projection; revocation restores closed travel.
pub fn is_final_wave(selected: &SelectedRaid, wave: u16) -> bool {
    usize::from(wave).checked_add(1) == Some(selected.definition.waves.len())
}

pub fn grimvale_portal_is_open(bundle: &crate::map::boot::BundleMap) -> bool {
    bundle
        .facts
        .base_entry(
            crate::map::overlay::TilePos {
                x: GRIMVALE.portal.0,
                y: GRIMVALE.portal.1,
                floor: GRIMVALE.portal.2,
            },
            1,
            u32::from(GRIMVALE.closed),
        )
        .is_some_and(|entry| entry.appearance_id == GRIMVALE.open)
}

pub fn project_grimvale_portal(bundle: &crate::map::boot::BundleMap, open: bool) -> bool {
    use crate::map::view::placement_key;
    let at = crate::map::overlay::TilePos {
        x: GRIMVALE.portal.0,
        y: GRIMVALE.portal.1,
        floor: GRIMVALE.portal.2,
    };
    if bundle.facts.house_tile(at) {
        return false;
    }
    let Some(tile) = bundle.overlay.base().tile(at.x, at.y, at.floor) else {
        return false;
    };
    // Native B3: ground11038, then the bound closed source teleport at ordinal1.
    let ordinal = 1;
    let Some((&id, _)) = tile
        .ids()
        .iter()
        .zip(tile.depths())
        .filter(|(_, depth)| **depth == 0)
        .nth(usize::from(ordinal))
    else {
        return false;
    };
    let Some(key) = placement_key(at, ordinal) else {
        return false;
    };
    if bundle.facts.base_hidden(key) {
        return false;
    }
    let Some(before) = bundle.facts.base_entry(at, ordinal, id) else {
        return false;
    };
    if ![GRIMVALE.closed, GRIMVALE.open].contains(&before.appearance_id) {
        return false;
    }
    let appearance = if open { GRIMVALE.open } else { GRIMVALE.closed };
    if before.appearance_id == appearance {
        return true;
    }
    let Some(mut after) = bundle.facts.movement_item_facts(appearance) else {
        return false;
    };
    after.bound = before.bound;
    bundle.facts.apply_quest_callback(
        key,
        bundle.facts.object_revision(key),
        after,
        &[],
        &[],
        false,
        None,
    )
}

pub fn local(at: RaidPosition) -> MovementLocalPosition {
    MovementLocalPosition {
        x: at.x,
        y: at.y,
        floor: at.floor,
    }
}

pub fn non_house(bundle: &crate::map::boot::BundleMap, at: MovementLocalPosition) -> bool {
    let (Ok(x), Ok(y)) = (u16::try_from(at.x), u16::try_from(at.y)) else {
        return false;
    };
    let Some(floor) = at
        .floor
        .checked_neg()
        .and_then(|floor| i8::try_from(floor).ok())
    else {
        return false;
    };
    !bundle
        .facts
        .house_tile(crate::map::overlay::TilePos { x, y, floor })
}

/// Why a raid creature found no tile. A refused single spawn ends its raid, so
/// the log is the only trace of it.
fn log_unplaced(
    map: &CurrentMonsterMap<'_, '_>,
    runtime: &ChannelRuntimeV1,
    bundle: &crate::map::boot::BundleMap,
    raid_key: &str,
    creature: &RaidCreaturePlan,
    area: Option<RaidArea>,
    selected: Option<RaidPosition>,
) {
    let Some(from) = area.map(|area| area.from) else {
        return;
    };
    let at = local(from);
    let reason = if selected.is_some() {
        "creature_capacity"
    } else if !non_house(bundle, at) {
        "house"
    } else if !runtime.native_summon_cell_free(at) {
        "occupied"
    } else {
        match map.view().source_ground(at) {
            None => "tile_unread",
            Some(false) => "no_ground",
            Some(true) => "not_admitted",
        }
    };
    oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
        "raid_creature_unplaced key={raid_key} creature={} x={} y={} floor={} reason={reason}",
        creature.creature.as_str(),
        from.x,
        from.y,
        from.floor,
    ));
}

pub struct PlacementContext<'a> {
    pub random: &'a RaidRandom,
    pub selected: &'a SelectedRaid,
    pub bundle: &'a crate::map::boot::BundleMap,
    pub remaining_reads: usize,
    pub stamp: oteryn_gameplay_foundation::foundation::RuntimeWorkStamp,
    pub firing: [u8; 16],
}

impl PlacementContext<'_> {
    pub async fn admits(
        &mut self,
        map: &mut CurrentMonsterMap<'_, '_>,
        runtime: &ChannelRuntimeV1,
        at: RaidPosition,
    ) -> Result<bool, DurabilityError> {
        self.remaining_reads = self
            .remaining_reads
            .checked_sub(1)
            .ok_or(DurabilityError::InvalidStoredState)?;
        let at = local(at);
        if !non_house(self.bundle, at) || !runtime.native_summon_cell_free(at) {
            return Ok(false);
        }
        Ok(map.read(runtime, at).await == Some(true))
    }

    pub async fn select(
        &mut self,
        map: &mut CurrentMonsterMap<'_, '_>,
        runtime: &mut ChannelRuntimeV1,
        plan: &RaidCreaturePlan,
    ) -> Result<Option<RaidPosition>, DurabilityError> {
        let area = *self
            .selected
            .areas
            .get(&plan.area_anchor)
            .ok_or(DurabilityError::InvalidStoredState)?;
        area.validate()
            .map_err(|_| DurabilityError::InvalidStoredState)?;
        let identity = plan.identity;
        let mode = self
            .selected
            .spawn_modes
            .get(&(identity.wave, identity.entry))
            .ok_or(DurabilityError::InvalidStoredState)?;
        match mode {
            CatalogueSpawnMode::Single => {
                if area.from != area.to {
                    return Err(DurabilityError::InvalidStoredState);
                }
                if self.admits(map, runtime, area.from).await? {
                    return Ok(Some(area.from));
                }
                // Crystal 201189f8 raids.cpp:391-405 forces a single spawn onto
                // its tile whatever lies there. Only a House, another creature
                // or a missing tile refuses it here.
                let at = local(area.from);
                Ok((non_house(self.bundle, at)
                    && runtime.native_summon_cell_free(at)
                    && map.view().source_ground(at) == Some(true))
                .then_some(area.from))
            }
            CatalogueSpawnMode::Area => {
                for attempt in 0..RAID_PLACEMENT_ATTEMPTS {
                    let at = area
                        .candidate(
                            self.random,
                            identity.wave,
                            identity.entry,
                            identity.index,
                            attempt,
                        )
                        .map_err(|_| DurabilityError::InvalidStoredState)?;
                    if self.admits(map, runtime, at).await? {
                        return Ok(Some(at));
                    }
                }
                Ok(None)
            }
            CatalogueSpawnMode::SharedArea => {
                while let Some(attempt) = runtime
                    .spend_raid_shared_attempt(self.stamp, self.firing, identity.wave)
                    .map_err(|_| DurabilityError::Unavailable)?
                {
                    let at = area
                        .candidate_shared(
                            self.random,
                            identity.wave,
                            identity.entry,
                            identity.index,
                            attempt,
                        )
                        .map_err(|_| DurabilityError::InvalidStoredState)?;
                    if self.admits(map, runtime, at).await? {
                        return Ok(Some(at));
                    }
                }
                Ok(None)
            }
            CatalogueSpawnMode::Zone => {
                let count = (i64::from(area.to.x) - i64::from(area.from.x) + 1)
                    .checked_mul(i64::from(area.to.y) - i64::from(area.from.y) + 1)
                    .and_then(|n| {
                        n.checked_mul(i64::from(area.to.floor) - i64::from(area.from.floor) + 1)
                    })
                    .and_then(|n| usize::try_from(n).ok())
                    .ok_or(DurabilityError::InvalidStoredState)?;
                if count > self.remaining_reads {
                    return Err(DurabilityError::InvalidStoredState);
                }
                let mut allowed = Vec::with_capacity(count);
                // The donor exposes an unordered_set of positions. Canonical
                // z/y/x order preserves its uniform choice and makes replay stable.
                for floor in area.from.floor..=area.to.floor {
                    for y in area.from.y..=area.to.y {
                        for x in area.from.x..=area.to.x {
                            let at = RaidPosition { x, y, floor };
                            if self.admits(map, runtime, at).await? {
                                allowed.push(at);
                            }
                        }
                    }
                }
                self.random
                    .zone_position(identity.wave, identity.entry, identity.index, &allowed)
                    .map_err(|_| DurabilityError::InvalidStoredState)
            }
        }
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Grimvale<'a> {
    pub room_x: (i32, i32),
    pub room_y: (i32, i32),
    pub raid: &'a str,
    pub entry: &'a str,
    pub closed: u16,
    pub open: u16,
    pub return_after_ms: u64,
    pub capture_at: [u64; 2],
    pub exit: (i32, i32, i16),
    pub portal: (u16, u16, i8),
    pub origin: (i32, i32, i16),
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static GRIMVALE: std::sync::LazyLock<Grimvale<'static>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/encounters/raids/grimvale.json"
    ))
    .expect("invalid grimvale content")
});

#[test]
pub fn loads_grimvale() {
    assert!(GRIMVALE.capture_at[0] < GRIMVALE.capture_at[1]);
}
