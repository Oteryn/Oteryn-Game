//! Q16: fresh authentication restores a saved House through the original native
//! handoff. The resulting acknowledgement is a new immutable admission result;
//! its separate current-position projection continues through native movement.

use crate::durability::DurabilityError;
use crate::durability::character_last_position::ScopedLastPosition;
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::fresh_admission::CurrentCapabilityCheck;
use crate::durability::house_scope_handoff::HouseEntryRefusal;
use crate::durability::house_transfer::{HouseTransferOutcome, HouseTransferRequest};
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::foundation::{CharacterLease, ScopeOwnershipGeneration};
use crate::gameplay_transport::house_transfer::movement::PlacementCheck;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::join_recovery::{
    HouseJoinStage, retain_house_join, retain_house_stage,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::world_required_capabilities::AuthenticatedSessionCapabilities;
use oteryn_gameplay_dispatch_core::gameplay_transport::{AdmissionOwners, SecureIdentifiers};
use oteryn_gameplay_entities::carrier::house_custody::HouseActorState;
use oteryn_protocol_oteryn::house_transfer as wire;
use oteryn_protocol_oteryn::house_transfer::HouseTransferAck;
pub mod source;
pub mod unpublished;

use crate::durability::character_last_position::{LastPositionCell, LastPositionRecord};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{ExactActorRef, GameSessionState, LocalPosition, RuntimeScopeRefV1};
use crate::gameplay_transport::house_query::host::{HouseHost, HouseOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{
    AdmissionRefusal, AdmittedSession, ConnectionIdentifiers, ControllerBinding, FirstEntryOutcome,
    FreshAdmissionAttempt, SessionContinuity,
};

#[cfg(any(test, feature = "test-support"))]
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SavedHouseJoinPause {
    BeforeIssue,
    AfterCommit,
    AfterPlacement,
    BeforeViews,
}

#[cfg(any(test, feature = "test-support"))]
pub struct SavedHouseJoinBarrier {
    pub stage: SavedHouseJoinPause,
    pub reached: tokio::sync::Notify,
    pub release: tokio::sync::Notify,
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static SAVED_HOUSE_JOIN_BARRIER:
        std::sync::Arc<SavedHouseJoinBarrier>;
}

#[cfg(any(test, feature = "test-support"))]
pub async fn pause_saved_house_join(stage: SavedHouseJoinPause) {
    if let Ok(barrier) = SAVED_HOUSE_JOIN_BARRIER.try_with(Clone::clone)
        && barrier.stage == stage
    {
        barrier.reached.notify_one();
        barrier.release.notified().await;
    }
}

/// The rolled-back transactions one login spends on choosing its tile. The first one answers
/// for every tile from memory and the second reserves the free one it named; the rest cover a
/// tile that was reserved or taken in between.
pub const SAVED_HOUSE_PROBES: usize = 4;

pub const fn local(cell: LastPositionCell) -> LocalPosition {
    LocalPosition {
        x: cell.x,
        y: cell.y,
        floor: cell.floor,
    }
}

impl<H: HouseHost> HouseOwner<'_, '_, '_, '_, H> {
    /// HOUSE-RUNTIME-0 §6.3: the saved tile, then the tiles of the same House around it in the
    /// order of the first-entry fallback, each under the current content pin.
    pub fn saved_house_tiles(
        &self,
        runtime: &crate::foundation::ChannelRuntimeV1,
        house: &str,
        saved: &LastPositionRecord,
    ) -> Vec<LastPositionRecord> {
        let cell = saved.cell;
        crate::foundation::ChannelRuntimeV1::placement_fallback_cells(
            crate::foundation::MovementLocalPosition {
                x: cell.x,
                y: cell.y,
                floor: cell.floor,
            },
        )
        .filter_map(|at| {
            let cell = LastPositionCell {
                x: at.x,
                y: at.y,
                floor: at.floor,
            };
            let record = self.repinned_house_record(runtime, house, local(cell), *saved)?;
            Some(LastPositionRecord { cell, ..record })
        })
        .collect()
    }
}

impl<H: HouseHost> HouseOwner<'_, '_, '_, '_, H> {
    /// An independently current read under the original admission relation locks
    /// serializes behind a possible handoff COMMIT. Only an untouched ACTIVE
    /// source is a known rollback: terminal/changed/unknown sources remain on
    /// the existing immutable destination-receipt recovery path.
    pub async fn refused_fresh_house_source(
        &self,
        attempt: FreshAdmissionAttempt<'_>,
        actor: ExactActorRef,
        account: [u8; 16],
    ) -> Option<AdmittedSession> {
        let store = FreshAdmissionStore::from_root(self.root.clone());
        let retry =
            oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget::for_root(
                &attempt.game_session_id,
                self.root,
            );
        let (current, _) = retry
            .retry_unavailable(async || {
                self.root
                    .await_ready()
                    .await
                    .map_err(|_| AdmissionRefusal::Unavailable)?;
                store
                    .current_session_at(attempt.game_session_id)
                    .await
                    .map_err(|_| AdmissionRefusal::Unavailable)
            })
            .await
            .ok()?;
        let fence = oteryn_gameplay_dispatch_core::gameplay_transport::item_fence_of(current)?;
        if current.session_state() != GameSessionState::Active
            || current.current_transport() != Some(attempt.transport)
            || current.current_control_loss_epoch().is_some()
            || fence.game_session_id != attempt.game_session_id
            || fence.connection_generation.get() != 1
            || fence.character_id.as_bytes() != attempt.character_id.as_bytes()
            || fence.runtime_scope != RuntimeScopeRefV1::channel(self.world_id, self.channel_id)
            || current.commit().game_session_id() != attempt.game_session_id
            || current.commit().character_lease_generation() != fence.character_lease_generation
        {
            return None;
        }
        self.reserve_precondition().await.ok()?;
        let _lane = self.host.optional_spell_lane_permit().await?;
        // This also proves the exact committed slot/session. It adds only the
        // authenticated source lease, never a fallback position or House grant.
        self.runtime
            .lock()
            .await
            .bind_attacker_lease(
                actor,
                attempt.game_session_id,
                current.current_character_lease(),
            )
            .ok()?;
        Some(AdmittedSession {
            game_session_id: attempt.game_session_id,
            world_id: self.world_id,
            channel_id: self.channel_id,
            runtime_actor: Some(actor),
            first_entry: FirstEntryOutcome::RefusedUnavailable,
            controller: Some(ControllerBinding {
                transport: attempt.transport,
                account_id: account,
            }),
            continuity: SessionContinuity::FRESH,
            item_fence: Some(fence),
        })
    }
}

pub struct RestoreCheck<'a, 'r, 'c, 's> {
    pub owner: &'a AdmissionOwners<'r, 'c, 's>,
    pub candidate: HouseActorState,
    pub record: LastPositionRecord,
    pub actor: ExactActorRef,
    /// Only answer whether the place is clear; nothing is committed.
    pub probe: bool,
    /// The tiles still in question, the one `record` names first.
    pub tiles: Vec<LastPositionRecord>,
    /// The first of `tiles` the last probe found clear.
    pub free: Option<usize>,
    pub contended: bool,
    /// The placement answer of the last attempt, once every authority check held.
    pub clear: Option<bool>,
}

impl RestoreCheck<'_, '_, '_, '_> {
    /// One pass of the native handoff under this placement check. A probe rolls it back.
    pub async fn attempt(
        &mut self,
        request: &HouseTransferRequest,
        saved: &ScopedLastPosition,
        capabilities: CurrentCapabilityCheck,
    ) -> Result<Result<HouseTransferAck, HouseEntryRefusal>, DurabilityError> {
        let owner = self.owner;
        let fence = request.fence;
        self.contended = false;
        self.clear = None;
        self.free = None;
        let outcome = owner
            .root
            .commit_saved_house_admission(
                owner.character,
                owner.holder,
                request.clone(),
                saved.clone(),
                owner.bundle_map().map(|map| map.overlay.base().digest()),
                capabilities,
                self,
                move |read, check| {
                    let Ok(generation) =
                        ScopeOwnershipGeneration::new(read.interior.ownership_generation)
                    else {
                        return false;
                    };
                    check.candidate.generation = generation;
                    let Some(_lane) = check.owner.spell_lane.try_acquire() else {
                        check.contended = true;
                        return false;
                    };
                    let (Ok(runtime), Ok(states), Ok(doors)) = (
                        check.owner.runtime.try_lock(),
                        check.owner.states.spell_states.try_lock(),
                        check.owner.door.try_lock(),
                    ) else {
                        check.contended = true;
                        return false;
                    };
                    let session = fence.game_session_id;
                    if runtime.binding().runtime_scope() != fence.runtime_scope
                        || runtime.binding().scope_generation() != fence.scope_ownership_generation
                        || !states.current_cooldown_transport(
                            check.actor,
                            session,
                            fence.connection_generation.get(),
                        )
                        || runtime.read_actor_position(check.actor).is_ok()
                        || !runtime
                            .player_control_facts(check.actor, session)
                            .is_ok_and(|facts| facts.control_loss.is_none())
                        || !runtime
                            .unfenced_player_lease(check.actor, session)
                            .is_ok_and(|lease| {
                                lease.is_none_or(|lease| {
                                    lease.generation() == fence.character_lease_generation
                                        && lease.character_id().as_bytes()
                                            == fence.character_id.as_bytes()
                                })
                            })
                    {
                        return false;
                    }
                    let clear_at = |candidate: &HouseActorState, record: &LastPositionRecord| {
                        PlacementCheck {
                            owner: check.owner,
                            runtime: &runtime,
                            candidate,
                            record,
                            doors: doors.blocking_cells(),
                            except: Some(check.actor),
                            retain_hireling_overlap: false,
                            allow_entry_threshold: false,
                        }
                        .validates(&read)
                    };
                    let clear = clear_at(&check.candidate, &check.record);
                    // This read holds the whole House, so one probe answers for every tile.
                    if check.probe && !clear {
                        let mut candidate = check.candidate.clone();
                        check.free = check.tiles.iter().position(|record| {
                            candidate.position = local(record.cell);
                            clear_at(&candidate, record)
                        });
                    }
                    check.clear = Some(clear);
                    clear && !check.probe
                },
            )
            .await?;
        match outcome {
            HouseTransferOutcome::Committed(ack, _) => Ok(Ok(ack)),
            HouseTransferOutcome::Refused(refusal) => Ok(Err(refusal)),
            HouseTransferOutcome::Failed(error) => Err(error),
        }
    }
}

impl<H: HouseHost> HouseOwner<'_, '_, '_, '_, H> {
    /// The first tile of `check.tiles` that is free. Every probe rolls back; `true` leaves the
    /// chosen tile in `request` and `check`. `false` is the House's own answer (no access, no
    /// free tile, or a House this Node does not hold or that is fenced), so the Character enters
    /// the Channel at the House entrance.
    pub async fn choose_saved_house_tile(
        &self,
        retry: &oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget<'_>,
        capabilities: &AuthenticatedSessionCapabilities,
        saved: &ScopedLastPosition,
        request: &mut HouseTransferRequest,
        check: &mut RestoreCheck<'_, '_, '_, '_>,
    ) -> Result<bool, AdmissionRefusal> {
        use oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmissionRefusal::Unavailable;
        for _ in 0..SAVED_HOUSE_PROBES {
            let Some(&record) = check.tiles.first() else {
                return Ok(false);
            };
            let position = local(record.cell);
            request.ack.position = [position.x, position.y, i32::from(position.floor)];
            check.candidate.position = position;
            check.record = record;
            loop {
                retry
                    .retry_unavailable(async || self.reserve_precondition().await)
                    .await?;
                let result = check
                    .attempt(request, saved, capabilities.current_check())
                    .await;
                match (check.clear, result) {
                    (Some(true), Err(_)) => return Ok(true),
                    (Some(false), Err(_)) => {
                        let Some(free) = check.free else {
                            return Ok(false);
                        };
                        check.tiles.drain(..free);
                        break;
                    }
                    // A restarted Node holds no House scope until it is assigned again.
                    (_, Ok(Err(HouseEntryRefusal::NoAccess | HouseEntryRefusal::HouseClosed))) => {
                        return Ok(false);
                    }
                    (_, Ok(Err(HouseEntryRefusal::NoRoom))) => {
                        check.tiles.remove(0);
                        break;
                    }
                    (_, Err(error)) if check.contended || error.is_holder_unavailable() => {
                        if !retry.retries_unavailable(Unavailable).await {
                            return Err(Unavailable);
                        }
                    }
                    _ => return Err(Unavailable),
                }
            }
        }
        Ok(false)
    }

    /// Called after genuine fresh COMMIT and before its Channel first-entry
    /// participants can publish or overwrite a recorded House position.
    pub async fn restore_fresh_house(
        &self,
        attempt: FreshAdmissionAttempt<'_>,
        actor: ExactActorRef,
        account: [u8; 16],
        request: &crate::foundation::fresh_admission_durability::FreshAdmissionCommitRequestV1,
    ) -> Result<Option<AdmittedSession>, AdmissionRefusal> {
        use oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmissionRefusal::Rejected;
        use oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmissionRefusal::Unavailable;
        let store = FreshAdmissionStore::from_root(self.root.clone());
        let retry =
            oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget::for_root(
                &attempt.game_session_id,
                self.root,
            );
        // These are current reads after a committed admission, including for
        // ordinary Characters with no saved House. A busy or retired holder
        // must not turn absence of a House into loss of the committed identity.
        let (source, _) = retry
            .retry_unavailable(async || {
                self.root.await_ready().await.map_err(|_| Unavailable)?;
                store
                    .current_session_at(attempt.game_session_id)
                    .await
                    .map_err(|_| Unavailable)
            })
            .await?;
        let fence = oteryn_gameplay_dispatch_core::gameplay_transport::item_fence_of(source)
            .ok_or(Unavailable)?;
        if source.session_state() != GameSessionState::Active
            || source.current_transport() != Some(attempt.transport)
            || fence.runtime_scope != RuntimeScopeRefV1::channel(self.world_id, self.channel_id)
            || fence.character_id.as_bytes() != attempt.character_id.as_bytes()
        {
            return Err(Rejected);
        }
        let character = retry
            .retry_unavailable(async || {
                self.root.await_ready().await.map_err(|_| Unavailable)?;
                self.root
                    .read_current_character(self.character, fence.character_id)
                    .await
                    .map_err(|_| Unavailable)
            })
            .await?;
        let gameplay = CurrentCharacterGameplayFence {
            character_id: fence.character_id,
            game_session_id: fence.game_session_id,
            connection_generation: fence.connection_generation,
            character_lease_generation: fence.character_lease_generation,
            runtime_scope: fence.runtime_scope,
            scope_ownership_generation: fence.scope_ownership_generation,
            expected_character_revision: character.revision,
        };
        let Some(saved) = retry
            .retry_unavailable(async || {
                self.root.await_ready().await.map_err(|_| Unavailable)?;
                self.root
                    .read_scoped_character_last_position(self.character, self.holder, gameplay)
                    .await
                    .map_err(|_| Unavailable)
            })
            .await?
        else {
            return Ok(None);
        };
        let Some(history) = saved.house.as_ref() else {
            return Ok(None);
        };
        if history.origin_channel != self.channel_id || history.house.world_id() != self.world_id {
            return Err(Rejected);
        }
        let capabilities = self
            .required_capabilities
            .authenticate_support(attempt.supported_capabilities)
            .map_err(|_| AdmissionRefusal::RecoveryCapabilityRequired)?;
        let selected = self
            .host
            .fresh_house_selection(attempt.supported_capabilities)
            .await
            .ok_or(AdmissionRefusal::RecoveryCapabilityRequired)?;
        if !selected.contains(wire::CAPABILITY_HOUSE_TRANSFER_V1) {
            return Err(AdmissionRefusal::RecoveryCapabilityRequired);
        }
        // This identity really is the newly authenticated, committed Channel
        // source. It remains unpositioned and never accepts external commands.
        // Every Character initialization/settlement precedes its native handoff.
        let pending_source = AdmittedSession {
            game_session_id: attempt.game_session_id,
            world_id: self.world_id,
            channel_id: self.channel_id,
            runtime_actor: Some(actor),
            first_entry: FirstEntryOutcome::RefusedUnavailable,
            controller: Some(ControllerBinding {
                transport: attempt.transport,
                account_id: account,
            }),
            continuity: SessionContinuity {
                selected_capabilities: selected,
                ..SessionContinuity::FRESH
            },
            item_fence: Some(fence),
        };
        Box::pin(self.host.recover_at_login(pending_source)).await;
        let Some(saved) = self.select_house_source(pending_source, request).await? else {
            // The existing source owner selected respawn/arrival/tutorial or a newer
            // non-House record. Continue through ordinary first entry.
            return Ok(None);
        };
        let history = saved.house.as_ref().ok_or(Unavailable)?;
        if history.origin_channel != self.channel_id || history.house.world_id() != self.world_id {
            return Err(Rejected);
        }
        if !self.host.ensure_source_map_initialized().await {
            return Err(Unavailable);
        }
        let stood = saved.position;
        let mut tiles = self.saved_house_tiles(
            &*self.runtime.lock().await,
            history.house.house_key(),
            &stood.record,
        );
        if stood.key.character_lease_generation >= fence.character_lease_generation {
            // Bed regeneration wrote this row under the login's own lease: it cannot move.
            tiles.retain(|tile| tile.cell == stood.record.cell);
        }
        let Some(&record) = tiles.first() else {
            return Ok(None);
        };
        let destination = SecureIdentifiers.game_session_id().ok_or(Unavailable)?;
        let transfer = *SecureIdentifiers
            .game_session_id()
            .ok_or(Unavailable)?
            .as_bytes();
        let lease = CharacterLease::new(
            attempt.character_id,
            fence
                .character_lease_generation
                .checked_add(1)
                .ok_or(Unavailable)?,
        )
        .map_err(|_| Unavailable)?;
        let position = local(record.cell);
        let origin = local(history.origin);
        let mut original = record;
        original.cell = history.origin;
        let mut request = HouseTransferRequest {
            fence,
            transport: attempt.transport,
            command: 0,
            house: history.house.clone(),
            origin: self.channel_id,
            ack: HouseTransferAck {
                transfer,
                session: *destination.as_bytes(),
                world: *self.world_id.as_bytes(),
                channel: *self.channel_id.as_bytes(),
                house: Some(history.house.house_key().into()),
                scope_generation: 1,
                connection_generation: 1,
                lease_generation: lease.generation(),
                selection: selected.to_vec(),
                position: [position.x, position.y, i32::from(position.floor)],
            },
            last_position: original,
        };
        let candidate = HouseActorState {
            house: history.house.house_key().into(),
            scope: history.house.runtime_scope().map_err(|_| Unavailable)?,
            generation: ScopeOwnershipGeneration::new(1).map_err(|_| Unavailable)?,
            position,
            lease,
            origin_position: origin,
        };
        let owners: &AdmissionOwners<'_, '_, '_> = self;
        let mut check = RestoreCheck {
            owner: owners,
            candidate,
            record,
            actor,
            probe: true,
            tiles,
            free: None,
            contended: false,
            clear: None,
        };
        // A place another object took, or a House that no longer admits the Character, would
        // refuse every later login too. Decide it before any source participant runs.
        if !Box::pin(self.choose_saved_house_tile(
            &retry,
            &capabilities,
            &saved,
            &mut request,
            &mut check,
        ))
        .await?
        {
            return Ok(None);
        }
        check.probe = false;
        let record = check.record;
        let prepared = self.host.prepare_house_source(pending_source).await?;
        retain_house_join(pending_source, &request, &check.candidate);
        #[cfg(any(test, feature = "test-support"))]
        pause_saved_house_join(SavedHouseJoinPause::BeforeIssue).await;
        let (ack, mut house) = loop {
            retry
                .retry_unavailable(async || self.reserve_precondition().await)
                .await?;
            retain_house_stage(HouseJoinStage::Issuing);
            let result = check
                .attempt(&request, &saved, capabilities.current_check())
                .await;
            match result {
                Ok(Ok(ack)) => {
                    #[cfg(any(test, feature = "test-support"))]
                    pause_saved_house_join(SavedHouseJoinPause::AfterCommit).await;
                    let house = check.candidate;
                    break (ack, house);
                }
                Err(error) if check.contended || error.is_holder_unavailable() => {
                    retain_house_stage(HouseJoinStage::Prepared);
                    if !retry.retries_unavailable(Unavailable).await {
                        return Err(Unavailable);
                    }
                }
                // The exact operation already belongs to recovery. Only a
                // checkout failure is eligible to repeat this native writer.
                Ok(Err(_)) | Err(_) => return Err(Unavailable),
            }
        };
        house.generation =
            ScopeOwnershipGeneration::new(ack.scope_generation).map_err(|_| Unavailable)?;
        let committed_fence = CurrentCharacterItemFence {
            character_id: fence.character_id,
            game_session_id: destination,
            connection_generation: crate::foundation::ConnectionGeneration::new(
                ack.connection_generation,
            )
            .map_err(|_| Unavailable)?,
            character_lease_generation: ack.lease_generation,
            runtime_scope: house.scope,
            scope_ownership_generation: house.generation,
        };
        let mut admitted = AdmittedSession {
            game_session_id: destination,
            world_id: self.world_id,
            channel_id: self.channel_id,
            runtime_actor: Some(actor),
            first_entry: FirstEntryOutcome::Positioned,
            controller: Some(ControllerBinding {
                transport: attempt.transport,
                account_id: account,
            }),
            continuity: SessionContinuity {
                selected_capabilities: selected,
                house_input_pending: Some(true),
                ..SessionContinuity::FRESH
            },
            item_fence: Some(committed_fence),
        };
        let install = crate::gameplay_transport::house_transfer::admission::unpublished::SavedHousePlacement {
            source: attempt.game_session_id,
            source_lease: source.current_character_lease(),
            actor,
            house,
            record,
        };
        let installed = retry
            .retry_unavailable(async || {
                self.place_saved_house(committed_fence, &history.house, &install)
                    .await
                    .map_err(|_| Unavailable)
            })
            .await?;
        if !installed {
            retain_house_stage(HouseJoinStage::PlacementRefused(committed_fence));
            return Err(Rejected);
        }
        // Until placement succeeds, recovery must recheck the exact handoff and placement.
        retain_house_stage(HouseJoinStage::Committed(Box::new(admitted)));
        #[cfg(any(test, feature = "test-support"))]
        pause_saved_house_join(SavedHouseJoinPause::AfterPlacement).await;
        let (current, _) = retry
            .retry_unavailable(async || {
                store
                    .current_session_at(destination)
                    .await
                    .map_err(|_| Unavailable)
            })
            .await?;
        admitted.item_fence =
            oteryn_gameplay_dispatch_core::gameplay_transport::item_fence_of(current);
        self.host
            .restore_house(&retry, &admitted, &record, true)
            .await
            .ok_or(Unavailable)?;
        self.install_house_source_views(&admitted, prepared).await?;
        self.track_transferred_position(
            attempt.game_session_id,
            destination,
            actor,
            &record,
            fence.character_id,
        )
        .await
        .ok_or(Unavailable)?;
        self.host
            .recall_lost_houses(&retry)
            .await
            .ok_or(Unavailable)?;
        self.host
            .refresh(
                actor,
                oteryn_gameplay_dispatch_core::gameplay_transport::connection::UseCommand {
                    game_session_id: destination,
                    command_id: admitted.continuity.next_command_id,
                    item_fence: admitted.item_fence,
                },
            )
            .await
            .ok_or(Unavailable)?;
        self.states.command_ingress.admit(destination);
        Ok(Some(admitted))
    }
}
