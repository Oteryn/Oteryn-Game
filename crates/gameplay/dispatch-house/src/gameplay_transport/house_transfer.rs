//! Same-node House transfers on the composed owner and the existing native carrier.

use crate::durability::CheckoutOutcome;
use crate::durability::character_last_position::{
    LastPositionCell, LastPositionRecord, LastVitals,
};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::durability::house_scope_handoff::{HouseEntryRefusal, HouseId};
use crate::durability::house_transfer::{HouseTransferOutcome, HouseTransferRequest};
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::foundation::{
    CharacterLease, CommandId, CommandRef, RuntimeScopeRefV1, ScopeOwnershipGeneration,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::SecureIdentifiers;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{
    ConnectionIdentifiers, FirstEntryOutcome,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::timed_item_clock::ClockCheckpointError;
use oteryn_protocol_oteryn::house_transfer as wire;
use oteryn_protocol_oteryn::house_transfer::{HouseTransferAck, HouseTransferRefusal as Refusal};
pub mod admission;
pub mod movement;

use crate::durability::house_transfer::HouseEntranceDoor;
use crate::foundation::LocalPosition;
use crate::gameplay_transport::house_query::host::{HouseHost, HouseOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionOwners;
use oteryn_gameplay_dispatch_core::gameplay_transport::capabilities::SelectedCapabilities;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{
    AdmittedSession, SessionContinuity,
};

#[cfg(any(test, feature = "test-support"))]
#[derive(Default)]
pub struct RecoveredHouseTestBarrier {
    pub lose_commit_ack: bool,
    pub deciding: tokio::sync::Notify,
    pub decide: tokio::sync::Notify,
    pub committed: tokio::sync::Notify,
    pub read_current: tokio::sync::Notify,
    pub installing: tokio::sync::Notify,
    pub install: tokio::sync::Notify,
    pub collision_busy: tokio::sync::Notify,
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static RECOVERED_HOUSE_TEST_BARRIER: std::sync::Arc<RecoveredHouseTestBarrier>;
}

/// Transport-visible result of the handoff after the source checks.
pub type TransferResult =
    oteryn_gameplay_dispatch_core::gameplay_transport::command_write::ReceiptOutcome<(
        Option<AdmittedSession>,
        Vec<u8>,
    )>;

#[cfg(any(test, feature = "test-support"))]
#[derive(Default)]
pub struct HouseCheckoutBarrier {
    pub ready: tokio::sync::Notify,
    pub attempt: tokio::sync::Notify,
    pub busy: tokio::sync::Notify,
    pub publication: Option<(tokio::sync::Notify, tokio::sync::Notify)>,
}

#[cfg(any(test, feature = "test-support"))]
pub struct HouseTransferLostResponses {
    pub commit: std::sync::Arc<std::sync::atomic::AtomicBool>,
    pub source_read: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static HOUSE_TRANSFER_LOST_RESPONSES: HouseTransferLostResponses;
    pub static HOUSE_CHECKOUT_BARRIER: std::sync::Arc<HouseCheckoutBarrier>;
    pub static HOUSE_CLOCK_BARRIER: std::sync::Arc<HouseCheckoutBarrier>;
    pub static HOUSE_TRANSFER_COMMIT_UNKNOWN: std::cell::Cell<bool>;
}

/// A new command stream does not make the same physical player active again
/// or replay its already delivered server messages.
pub fn handoff_continuity(
    previous: SessionContinuity,
    selected_capabilities: SelectedCapabilities,
    connection_generation: u64,
) -> SessionContinuity {
    SessionContinuity {
        gameplay_idle: previous.gameplay_idle,
        server_message_revision: previous.server_message_revision,
        server_motd_sent: previous.server_motd_sent,
        selected_capabilities,
        connection_generation,
        house_input_pending: Some(true),
        ..SessionContinuity::FRESH
    }
}

/// A House exit joins the Channel with a full snapshot, so the account's achievement
/// notices start over there at revision 0 when the client selected them.
pub fn channel_entry_continuity(handed_off: SessionContinuity) -> SessionContinuity {
    SessionContinuity {
        achievement_notice_revision: handed_off
            .selected_capabilities
            .contains(
                oteryn_protocol_oteryn::achievement_notices::CAPABILITY_ACHIEVEMENT_NOTICES_V1,
            )
            .then_some(0),
        ..handed_off
    }
}

/// The House tile behind the entrance at `origin`, and what its door asks for.
pub fn door_destination(
    owner: &AdmissionOwners<'_, '_, '_>,
    house: &str,
    origin: crate::foundation::MovementLocalPosition,
) -> Option<(LocalPosition, HouseEntranceDoor)> {
    if owner.bundle_map().is_some() {
        let entry = crate::gameplay_transport::house_query::entrance(house)?;
        if (origin.x, origin.y, origin.floor) != (entry.x, entry.y, entry.floor) {
            return None;
        }
    }
    for (dx, dy) in [(0, -1), (1, 0), (0, 1), (-1, 0)] {
        let position = LocalPosition {
            x: origin.x.checked_add(dx)?,
            y: origin.y.checked_add(dy)?,
            floor: origin.floor,
        };
        if let Some(map) = owner.bundle_map() {
            let (Ok(x), Ok(y), Ok(floor)) = (
                u16::try_from(position.x),
                u16::try_from(position.y),
                i8::try_from(position.floor),
            ) else {
                continue;
            };
            let tile = crate::map::overlay::TilePos {
                x,
                y,
                floor: floor.checked_neg()?,
            };
            let house = crate::gameplay_transport::house_query::source_house_id(house)?;
            if map
                .facts
                .house_threshold_walkable(map.overlay.base(), tile, house)
            {
                let entrance = if map.facts.house_door_is_authored_open(tile, house) {
                    HouseEntranceDoor::AuthoredOpen
                } else {
                    HouseEntranceDoor::RequiresAcl(tile.floor)
                };
                return Some((position, entrance));
            }
        } else {
            let cell = crate::content::LogicalCell {
                x: position.x,
                y: position.y,
                z: i32::from(position.floor),
            };
            let Some(placement) = owner
                .movement_cells()
                .house_tiles()
                .house_at(owner.movement_cells().scope(), cell)
                .ok()?
            else {
                continue;
            };
            let entry = placement.entry();
            if placement.house().key == house
                && placement.door_at(cell).is_some()
                && (entry.x, entry.y, entry.z) == (origin.x, origin.y, i32::from(origin.floor))
            {
                return Some((
                    position,
                    HouseEntranceDoor::RequiresAcl(i8::try_from(position.floor).ok()?),
                ));
            }
        }
    }
    None
}

impl<H: HouseHost> HouseOwner<'_, '_, '_, '_, H> {
    pub fn house_door_destination(
        &self,
        house: &str,
        origin: crate::foundation::MovementLocalPosition,
    ) -> Option<(LocalPosition, HouseEntranceDoor)> {
        door_destination(self, house, origin)
    }
}

impl<H: HouseHost> HouseOwner<'_, '_, '_, '_, H> {
    pub async fn transfer_house(
        &self,
        admitted: AdmittedSession,
        command: u64,
        body: &[u8],
    ) -> Option<(Option<AdmittedSession>, Vec<u8>)> {
        // One typed refusal covers several checks, so the line names the one that refused.
        #[track_caller]
        fn refusal(reason: Refusal) -> Option<(Option<AdmittedSession>, Vec<u8>)> {
            let source = std::panic::Location::caller();
            oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
                "event=house_transfer_refused reason={reason:?} source={}:{}",
                source.file(),
                source.line()
            ));
            Some((None, reason.encode().to_vec()))
        }
        #[track_caller]
        fn refuse() -> Option<(Option<AdmittedSession>, Vec<u8>)> {
            refusal(Refusal::Unavailable)
        }
        let Ok(intent) = wire::decode_house_transfer_intent(body) else {
            return refusal(Refusal::InvalidIntent);
        };
        let (Some(actor), Some(controller), Some(fence)) = (
            admitted.runtime_actor,
            admitted.controller,
            admitted.item_fence,
        ) else {
            return refuse();
        };
        if !admitted
            .continuity
            .selected_capabilities
            .contains(wire::CAPABILITY_HOUSE_TRANSFER_V1)
            || admitted.world_id != self.world_id
            || admitted.channel_id != self.channel_id
            || fence.game_session_id != admitted.game_session_id
            || fence.connection_generation.get() != admitted.continuity.connection_generation
            || self
                .states
                .player_trades
                .transitioning(admitted.game_session_id)
            || self.states.newhaven_travel.held(admitted.game_session_id)
        {
            return refuse();
        }
        let Some(house) = HouseId::new(self.world_id, &intent.house) else {
            return refuse();
        };
        // A busy publication holder is retryable. A failed preflight leaves
        // the source in place, so the client can retry on the same route.
        // Only the acceptance waits for the holder: Platform is asked once.
        let account = oteryn_gameplay_dispatch_core::gameplay_transport::canonical_uuid(
            &controller.account_id,
        );
        let budget =
            oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget::for_command(
                self.root,
            );
        if self
            .host
            .refresh_house_account(&account, budget.deadline)
            .await
            .is_err()
        {
            return refuse();
        }
        drop(budget);
        // The boot policy proves required support. The live Channel offer also
        // includes optional producers that were composed during fresh admission.
        let retained = admitted.continuity.selected_capabilities;
        let Ok(capabilities) = self
            .required_capabilities
            .authenticate_support(&retained.to_vec())
        else {
            return refuse();
        };
        let Some(selected) = self.host.retained_house_selection(&retained.to_vec()).await else {
            return refuse();
        };
        let checkpoints_ready = match self
            .host
            .prepare_house_transfer_checkpoints(actor, admitted.game_session_id)
            .await
        {
            Ok(ready) => ready,
            Err(error) if error.is_holder_unavailable() => return refusal(Refusal::Busy),
            Err(_) => return refuse(),
        };
        if !checkpoints_ready {
            return refuse();
        }
        // Before the clock: it writes the items that are saved here. An exit has no list.
        let Some(leaving) = self
            .host
            .leave_list(
                [fence],
                oteryn_gameplay_dispatch_core::gameplay_transport::item_use::SAVED_BEFORE_COMMAND,
            )
            .await
        else {
            return refusal(Refusal::Busy);
        };
        let tracked_equipment = self
            .states
            .timed_items
            .sessions
            .lock()
            .await
            .get(&admitted.game_session_id)
            .is_some_and(|clock| !clock.items.is_empty());
        let tracked_imbuements = self
            .states
            .timed_items
            .imbuement_clocks()
            .contains_key(&admitted.game_session_id);
        if tracked_equipment || tracked_imbuements {
            // The spell lane is not held yet, so a busy holder is waited for here. Nothing
            // has moved: after the window the client gets the retryable refusal.
            #[cfg(any(test, feature = "test-support"))]
            let clock_barrier = HOUSE_CLOCK_BARRIER.try_with(Clone::clone).ok();
            #[cfg(any(test, feature = "test-support"))]
            if let Some(barrier) = &clock_barrier {
                barrier.ready.notify_one();
                barrier.attempt.notified().await;
            }
            let budget = oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget::for_command(self.root);
            loop {
                match ClockCheckpointError::classify(
                    self.host
                        .checkpoint_equipment_clock(actor, admitted.game_session_id, true)
                        .await,
                ) {
                    CheckoutOutcome::Acquired(()) => break,
                    CheckoutOutcome::Busy(_) => {
                        #[cfg(any(test, feature = "test-support"))]
                        if let Some(barrier) = &clock_barrier {
                            barrier.busy.notify_one();
                        }
                        if !budget
                            .retries_unavailable(
                                oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmissionRefusal::Unavailable,
                            )
                            .await
                        {
                            return refusal(Refusal::Busy);
                        }
                    }
                    CheckoutOutcome::Failed(error) => {
                        error.report();
                        return refuse();
                    }
                }
            }
        }
        let fallback_vitals = if intent.exit
            && !self
                .states
                .spell_states
                .lock()
                .await
                .actors
                .iter()
                .any(|(held, session, _)| *held == actor && *session == admitted.game_session_id)
        {
            // A cold recovered House can have no live spell actor yet.
            self.root
                .house_transfer_recovery(admitted.game_session_id)
                .await
                .ok()
                .flatten()
        } else {
            None
        };
        let Some(lane) = self.host.optional_spell_lane_permit().await else {
            return refuse();
        };
        let (mut runtime, spells, attack) = self.runtime_with_combat_states().await;
        let locks = oteryn_gameplay_dispatch_core::gameplay_transport::combat_lock_fact::CombatLockFact::read(
            &spells,
            &attack,
            actor,
            admitted.game_session_id,
            self.owner_now(),
        );
        if !spells.current_cooldown_transport(
            actor,
            admitted.game_session_id,
            fence.connection_generation.get(),
        ) || spells.is_dead(actor)
            || spells.has_pending_spell_commit(actor, admitted.game_session_id)
        {
            return refuse();
        }
        if locks.pve_in_fight_until.is_some()
            || locks.pvp == oteryn_gameplay_dispatch_core::gameplay_transport::combat_lock_fact::PvpLockSource::LiveBlocked
        {
            return refusal(Refusal::InCombat);
        }
        let (lease, position, origin, entrance_door) = if intent.exit {
            let Ok(state) = runtime.house_actor_state(actor, admitted.game_session_id) else {
                return refuse();
            };
            if state.house != intent.house
                || state.scope != fence.runtime_scope
                || state.generation != fence.scope_ownership_generation
            {
                return refuse();
            }
            let position = if self.bundle_map().is_some() {
                let Some(entrance) =
                    crate::gameplay_transport::house_query::entrance(&intent.house)
                else {
                    return refuse();
                };
                entrance
            } else {
                state.origin_position
            };
            let Ok(census) = runtime.positioned_actor_census() else {
                return refuse();
            };
            let doors = self.door.lock().await;
            let clear = |p: LocalPosition| {
                let cell = crate::foundation::MovementLocalPosition {
                    x: p.x,
                    y: p.y,
                    floor: p.floor,
                };
                oteryn_gameplay_dispatch_core::gameplay_transport::respawn_cell_admissible(
                    self.movement_cells().index(),
                    self.movement_cells().scope(),
                    self.world_id,
                    runtime.content_pin().server_artifact_digest(),
                    doors.blocking_cells(),
                    cell,
                ) && !census
                    .iter()
                    .any(|(_, snapshot, _)| snapshot.position() == cell)
                    && runtime.house_exit_cell_clear(p) == Ok(true)
            };
            // Several players can be put out at once, so the street around the entrance serves
            // as well. Never a House tile: it would hand out an entry that nobody granted.
            let street = |p: &LocalPosition| {
                if let Some(map) = self.bundle_map() {
                    use crate::map::view::MapFacts as _;
                    let (Ok(x), Ok(y), Ok(floor)) = (
                        u16::try_from(p.x),
                        u16::try_from(p.y),
                        i8::try_from(-i32::from(p.floor)),
                    ) else {
                        return false;
                    };
                    let tile = crate::map::overlay::TilePos { x, y, floor };
                    return map.facts.house_id(tile).is_none() && !map.facts.house_tile(tile);
                }
                let cell = crate::content::LogicalCell {
                    x: p.x,
                    y: p.y,
                    z: i32::from(p.floor),
                };
                self.movement_cells()
                    .house_tiles()
                    .house_at(self.movement_cells().scope(), cell)
                    .is_ok_and(|house| house.is_none())
            };
            let around = crate::foundation::ChannelRuntimeV1::placement_fallback_cells(
                crate::foundation::MovementLocalPosition {
                    x: position.x,
                    y: position.y,
                    floor: position.floor,
                },
            )
            .map(|cell| LocalPosition {
                x: cell.x,
                y: cell.y,
                floor: cell.floor,
            })
            .filter(street);
            let Some(position) = std::iter::once(position)
                .chain(around)
                .chain([state.origin_position, runtime.content_pin().entry_start()])
                .find(|p| clear(*p))
            else {
                return refuse();
            };
            (state.lease, position, position, None)
        } else {
            if fence.runtime_scope != RuntimeScopeRefV1::channel(self.world_id, self.channel_id)
                || fence.scope_ownership_generation != runtime.binding().scope_generation()
            {
                return refuse();
            }
            let Ok(lease) = runtime.bound_attacker_lease(actor, admitted.game_session_id) else {
                return refuse();
            };
            let Ok(current) = runtime.read_actor_position(actor) else {
                return refuse();
            };
            let origin = current.position();
            let Some((position, entrance_door)) =
                self.house_door_destination(&intent.house, origin)
            else {
                return refusal(Refusal::NotAtEntrance);
            };
            (
                lease,
                position,
                LocalPosition {
                    x: origin.x,
                    y: origin.y,
                    floor: origin.floor,
                },
                Some(entrance_door),
            )
        };
        if lease.character_id().as_bytes() != fence.character_id.as_bytes()
            || lease.generation() != fence.character_lease_generation
        {
            return refuse();
        }
        let destination = SecureIdentifiers.game_session_id()?;
        if !self.house_session_views_ready(admitted.game_session_id, destination) {
            return refuse();
        }
        if spells
            .prepare_house_transfer_views(
                &runtime,
                &attack,
                actor,
                admitted.game_session_id,
                destination,
            )
            .is_none()
        {
            return refuse();
        };
        let transfer = *SecureIdentifiers.game_session_id()?.as_bytes();
        let next_lease =
            CharacterLease::new(lease.character_id(), lease.generation().checked_add(1)?).ok()?;
        let saved = if let Some((_, _, state)) = spells
            .actors
            .iter()
            .find(|(held, session, _)| *held == actor && *session == admitted.game_session_id)
        {
            (
                state
                    .saved_vitals()
                    .and_then(|(health, mana)| LastVitals::new(health, mana)),
                Some(state.bed_rest_snapshot(self.owner_now().get())),
            )
        } else if intent.exit {
            let previous = fallback_vitals?;
            (
                previous.placement.record.vitals,
                previous.placement.record.rest,
            )
        } else {
            (None, None)
        };
        let pin = runtime.content_pin();
        let request = HouseTransferRequest {
            fence,
            transport: controller.transport,
            command,
            house: house.clone(),
            origin: self.channel_id,
            ack: HouseTransferAck {
                transfer,
                session: *destination.as_bytes(),
                world: *self.world_id.as_bytes(),
                channel: *self.channel_id.as_bytes(),
                house: (!intent.exit).then_some(intent.house.clone()),
                scope_generation: runtime.binding().scope_generation().get(),
                connection_generation: 1,
                lease_generation: next_lease.generation(),
                selection: selected.to_vec(),
                position: [position.x, position.y, i32::from(position.floor)],
            },
            last_position: LastPositionRecord {
                world_id: self.world_id,
                cell: LastPositionCell {
                    x: origin.x,
                    y: origin.y,
                    floor: origin.floor,
                },
                coordinate_frame_digest: pin.frame_binding_digest(),
                map_revision_digest: runtime.map_revision_digest(),
                server_artifact_digest: pin.server_artifact_digest(),
                vitals: saved.0,
                rest: saved.1,
            },
        };
        let saved_position = request.last_position;
        let session = admitted.game_session_id;
        let house_before = intent
            .exit
            .then(|| runtime.read_house_movement(actor, session))
            .transpose()
            .ok()?;
        let channel_before = (!intent.exit)
            .then(|| runtime.read_actor_position(actor))
            .transpose()
            .ok()?;
        let reference = CommandRef::new(session, CommandId::new(command).ok()?);
        let ingress = &self.states.command_ingress;
        if oteryn_gameplay_dispatch_core::gameplay_transport::command_write::unresolved_write()
            .is_some()
        {
            ingress.remember_use_wire(reference, body)?;
        }
        let id = runtime.mint_transition_fence().ok()?;
        let transition = crate::foundation::ChannelRuntimeV1::transition_fence(id);
        if intent.exit {
            if runtime
                .reserve_house_exit(actor, session, destination, position, transition)
                .is_err()
            {
                return refuse();
            }
        } else {
            runtime
                .fence_player_writes(actor, session, transition)
                .ok()?;
        }
        ingress.set_use_receipt(
            reference,
            Some(oteryn_gameplay_dispatch_core::gameplay_transport::session_ingress::pending_use::UseReceipt::HouseTransfer {
                fence,
                transition: id,
                transfer,
            }),
        );
        drop((attack, spells, runtime, lane));
        #[cfg(any(test, feature = "test-support"))]
        let barrier = HOUSE_CHECKOUT_BARRIER.try_with(Clone::clone).ok();
        #[cfg(any(test, feature = "test-support"))]
        if let Some(barrier) = &barrier {
            barrier.ready.notify_one();
            barrier.attempt.notified().await;
        }
        // Retry only checkout. Once the transaction has started, its result
        // stays outside the retry path and failure requires a source readback.
        let budget =
            oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget::for_command(
                self.root,
            );
        let committed = budget
            .retry_command_guard(async || {
                // Model an ambiguous COMMIT whose transaction did not take effect.
                #[cfg(any(test, feature = "test-support"))]
                if HOUSE_TRANSFER_COMMIT_UNKNOWN
                    .try_with(|fault| fault.replace(false))
                    .unwrap_or(false)
                {
                    return Ok(HouseTransferOutcome::Failed(
                        crate::durability::DurabilityError::CommitOutcomeUnknown,
                    ));
                }
                let attempt = self.root.commit_house_transfer(
                    self.character,
                    self.holder,
                    request.clone(),
                    entrance_door,
                    capabilities.current_check(),
                );
                #[cfg(any(test, feature = "test-support"))]
                let attempt = async {
                    if let Ok(armed) =
                        HOUSE_TRANSFER_LOST_RESPONSES.try_with(|fault| fault.commit.clone())
                    {
                        crate::durability::with_commit_transport_loss(armed, attempt).await
                    } else {
                        attempt.await
                    }
                };
                let attempt = attempt.await;
                #[cfg(any(test, feature = "test-support"))]
                if attempt
                    .as_ref()
                    .is_err_and(|error| error.is_holder_unavailable())
                    && let Some(barrier) = &barrier
                {
                    barrier.busy.notify_one();
                }
                attempt
            })
            .await;
        drop(budget);
        let (ack, payload) = match committed {
            Ok(HouseTransferOutcome::Committed(ack, payload)) => {
                // Until custody publication has the successor session, keep the
                // reservation recoverable if the authority cannot finish the handoff.
                oteryn_gameplay_dispatch_core::gameplay_transport::command_write::record_unresolved(
                );
                leaving.released();
                (ack, payload)
            }
            result => {
                let definite_refusal = match result {
                    Ok(HouseTransferOutcome::Refused(reason)) => Some(match reason {
                        HouseEntryRefusal::NoAccess => Refusal::NoAccess,
                        HouseEntryRefusal::InCombat => Refusal::InCombat,
                        HouseEntryRefusal::Busy => Refusal::Busy,
                        HouseEntryRefusal::HouseClosed => Refusal::HouseClosed,
                        HouseEntryRefusal::NoRoom => Refusal::NoRoom,
                    }),
                    Ok(HouseTransferOutcome::Failed(
                        crate::durability::DurabilityError::CommitOutcomeUnknown,
                    )) => {
                        oteryn_gameplay_dispatch_core::gameplay_transport::command_write::record_unresolved();
                        None
                    }
                    _ => None,
                };
                let store = FreshAdmissionStore::from_root(self.root.clone());
                let readback =
                    oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget::for_command(self.root)
                        .retry_command_guard(async || {
                            let read = store.current_session_at(admitted.game_session_id);
                            #[cfg(any(test, feature = "test-support"))]
                            if let Ok(armed) = HOUSE_TRANSFER_LOST_RESPONSES
                                .try_with(|fault| fault.source_read.clone())
                            {
                                self.root.await_ready().await?;
                                return crate::durability::with_commit_transport_loss(armed, read)
                                    .await;
                            }
                            read.await
                        })
                        .await;
                let reason = match readback {
                    Ok((source, _)) => {
                        if source.session_state() != crate::foundation::GameSessionState::Active
                            || oteryn_gameplay_dispatch_core::gameplay_transport::item_fence_of(
                                source,
                            ) != Some(fence)
                            || source.current_transport() != Some(controller.transport)
                        {
                            return None;
                        }
                        match definite_refusal {
                            Some(reason) => reason,
                            None => Refusal::Unavailable,
                        }
                    }
                    Err(error) => {
                        oteryn_gameplay_dispatch_core::gameplay_transport::report_checkout_failure(
                            &error,
                        );
                        // PREPARE refused before APPLY and COMMIT. The exact local
                        // fence can be lifted even without a source readback.
                        definite_refusal?;
                        Refusal::Unavailable
                    }
                };
                let _lane = self.host.optional_spell_lane_permit().await?;
                let mut runtime = self.runtime.lock().await;
                let lifted = if intent.exit {
                    runtime.lift_house_player_fence(actor, session, transition)
                } else {
                    runtime.lift_player_fence(actor, session, transition)
                };
                if let Err(error) = lifted {
                    oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
                        "event=house_transfer_source_fence_lift_failed error={error:?}"
                    ));
                    return None;
                }
                if reason == Refusal::NoAccess && !intent.exit {
                    // housetile.cpp:80 with tools.cpp:1459.
                    self.states
                        .chat
                        .push_system_feedback(session, "You are not invited.");
                }
                return refusal(reason);
            }
        };
        // The native handoff retains the authenticated source selection. A new
        // global offer calculation must not silently remove a committed grant.
        if !selected.is_exactly(&ack.selection) {
            return None;
        }
        #[cfg(any(test, feature = "test-support"))]
        if let Some((ready, proceed)) = barrier.as_ref().and_then(|b| b.publication.as_ref()) {
            ready.notify_one();
            proceed.notified().await;
        }
        let timed = &self.states.timed_items;
        let (lane, mut runtime, mut spells, mut attack, mut clocks) = loop {
            let lane = self.host.optional_spell_lane_permit().await?;
            let (runtime, spells, attack) = self.runtime_with_combat_states().await;
            if let Ok(clocks) = timed.sessions.try_lock() {
                break (lane, runtime, spells, attack, clocks);
            }
            // The checkpoint owner can be busy. Wait before entering the
            // publication turn, then obtain fresh runtime and lane guards.
            drop((attack, spells, runtime, lane));
            drop(timed.sessions.lock().await);
        };
        if !spells.current_cooldown_transport(actor, session, fence.connection_generation.get())
            || if let Some(before) = &house_before {
                runtime.read_house_movement(actor, session).as_ref() != Ok(before)
            } else {
                runtime.read_actor_position(actor).ok() != channel_before
                    || runtime.binding().scope_generation() != fence.scope_ownership_generation
            }
        {
            return None;
        }
        let views = if intent.exit {
            spells.prepare_reserved_house_exit_views(
                &runtime,
                &attack,
                actor,
                session,
                destination,
                (position, transition),
            )?
        } else {
            if !runtime.lift_player_fence(actor, session, transition).ok()? {
                return None;
            }
            spells.prepare_house_transfer_views(&runtime, &attack, actor, session, destination)?
        };
        runtime
            .commit_house_custody(
                actor,
                admitted.game_session_id,
                destination,
                next_lease,
                &intent.house,
                house.runtime_scope().ok()?,
                if intent.exit {
                    fence.scope_ownership_generation
                } else {
                    ScopeOwnershipGeneration::new(ack.scope_generation).ok()?
                },
                position,
                intent.exit,
            )
            .ok()?;
        if intent.exit {
            self.states
                .server_modals
                .release_unreachable_beds(&runtime, fence.runtime_scope);
        }
        timed.transfer_house_clocks(&mut clocks, session, destination);
        // Publish the existing actor data only after its native custody commit.
        // The prepared token verifies the real successor lease and new scope;
        // remaining clocks and pending authority are never reset or retargeted.
        spells.commit_house_transfer_views(&runtime, &mut attack, views)?;
        drop((clocks, attack, spells, runtime, lane));
        // The transfer is durable from here: a busy holder is waited for, because an unknown
        // outcome would end the connection of a character that already moved.
        let settle =
            oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget::for_root(
                &destination,
                self.root,
            );
        let store = FreshAdmissionStore::from_root(self.root.clone());
        let (current, _) = settle
            .retry_command_guard(async || store.current_session_at(destination).await)
            .await
            .ok()?;
        let mut checkpoint = saved_position;
        if !intent.exit {
            checkpoint.cell = LastPositionCell {
                x: ack.position[0],
                y: ack.position[1],
                floor: ack.position[2].try_into().ok()?,
            };
        }
        self.track_transferred_position(
            admitted.game_session_id,
            destination,
            actor,
            &checkpoint,
            fence.character_id,
        )
        .await?;
        let mut next = admitted;
        next.game_session_id = destination;
        next.first_entry = FirstEntryOutcome::Positioned;
        next.item_fence = oteryn_gameplay_dispatch_core::gameplay_transport::item_fence_of(current);
        next.continuity =
            handoff_continuity(admitted.continuity, selected, ack.connection_generation);
        if intent.exit {
            next.continuity = channel_entry_continuity(next.continuity);
        }
        // Actor rate observations survive the destination's new command namespace.
        next.continuity.combat.target_intents = admitted.continuity.combat.target_intents;
        next.continuity.combat.mode_intents = admitted.continuity.combat.mode_intents;
        self.carry_house_session_views(&admitted, &next)
            .await
            .ok()?;
        if intent.exit {
            // The commit budget was released with its foreground demand; the
            // destination's post-placement owners get their own recovery window.
            let budget =
                oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget::for_root(
                    &next.game_session_id,
                    self.root,
                );
            self.initialize_transferred_channel(&budget, &next, &saved_position)
                .await?;
            if let Some(fence) = next.item_fence
                && let Ok(permit) = self.host.spell_lane_permit().await
            {
                let _ = budget
                    .retry_unavailable(async || {
                        Box::pin(self.refresh_combat_loyalty(
                            &permit,
                            actor,
                            next.game_session_id,
                            Some(fence),
                        ))
                        .await
                    })
                    .await;
            }
        }
        if !intent.exit {
            self.host.recall_lost_houses(&settle).await?;
            self.host
                .refresh(
                    actor,
                    oteryn_gameplay_dispatch_core::gameplay_transport::connection::UseCommand {
                        game_session_id: next.game_session_id,
                        command_id: command,
                        item_fence: next.item_fence,
                    },
                )
                .await?;
        }
        self.states.gameplay_idle_presence.observe(next);
        self.states
            .gameplay_idle_presence
            .forget(admitted.game_session_id);
        // The physical connection's original guard owns this recipient across
        // handoffs, including cancellation before its result reaches the wire.
        self.states
            .server_messages
            .transfer_connection(admitted, next)
            .ok()?;
        Some((Some(next), payload))
    }
}

impl<H: HouseHost> HouseOwner<'_, '_, '_, '_, H> {
    pub async fn recover_transferred_house(
        &self,
        candidate: crate::durability::house_transfer::HouseTransferRecovery,
        attempt: &oteryn_gameplay_dispatch_core::gameplay_transport::connection::ResumeAttempt<'_>,
    ) -> Result<
        Option<AdmittedSession>,
        oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmissionRefusal,
    > {
        use crate::durability::recovery_evidence_composition::RecoveryEvidenceSubject;
        use crate::foundation::fnd04_verifier::fresh_grant_signing_key_id;
        use oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmissionRefusal::*;
        use oteryn_gameplay_dispatch_core::gameplay_transport::connection::ControllerBinding;
        if candidate.started {
            // Ordinary reconnect owns sessions that have already used their
            // destination command stream; lost-ack recovery cannot reset it.
            return Ok(None);
        }
        if candidate.ack.world != *self.world_id.as_bytes()
            || candidate.ack.channel != *self.channel_id.as_bytes()
        {
            return Err(Rejected);
        }
        // A genuine retained control loss belongs to CompleteReconnect even
        // before the destination has received its first command. Recovering its
        // handoff ACK cannot clear that loss or create reconnect protection.
        let retained_destination = crate::foundation::GameSessionId::decode(&candidate.ack.session)
            .map_err(|_| Unavailable)?;
        let token = std::str::from_utf8(attempt.recovery_material).map_err(|_| Rejected)?;
        let key = fresh_grant_signing_key_id(token).ok_or(Rejected)?;
        self.host
            .refresh_house_recovery(&candidate.current.account_id, &key)
            .await
            .map_err(|_| Unavailable)?;
        let subject = RecoveryEvidenceSubject::new(&candidate.current.account_id, &key)
            .map_err(|_| Rejected)?;
        let verified = self
            .root
            .verify_registered_recovery(self.holder, &subject, token, &candidate.current)
            .await
            .map_err(|_| Unavailable)?
            .map_err(|_| Rejected)?;
        // Qualify the exact receipt against the live scope offer and verify
        // the successor's support against the independent boot policy below.
        let selected = self
            .host
            .retained_house_selection(&candidate.ack.selection)
            .await
            .ok_or(RecoveryCapabilityRequired)?;
        self.required_capabilities
            .authenticate_support(&selected.to_vec())
            .map_err(|_| RecoveryCapabilityRequired)?;
        if !selected.resumable_with(attempt.supported_capabilities) {
            return Err(RecoveryCapabilityRequired);
        }
        let capabilities = self
            .required_capabilities
            .authenticate_resume_support(attempt.supported_capabilities, selected)
            .map_err(|_| RecoveryCapabilityRequired)?;
        self.reserve_precondition().await?;
        let lane = self
            .host
            .optional_spell_lane_permit()
            .await
            .ok_or(Unavailable)?;
        let (runtime, mut states) = self.runtime_with_spell_states().await;
        let (retained_actor, loss) = if let Some((actor, _)) = runtime
            .house_player_for_session(retained_destination)
            .map_err(|_| Unavailable)?
        {
            (
                Some(actor),
                runtime
                    .house_player_control_facts(actor, retained_destination)
                    .map_err(|_| Unavailable)?
                    .control_loss,
            )
        } else if let Some((actor, _)) = runtime
            .positioned_player_for_session(retained_destination)
            .map_err(|_| Unavailable)?
        {
            (
                Some(actor),
                runtime
                    .player_control_facts(actor, retained_destination)
                    .map_err(|_| Unavailable)?
                    .control_loss,
            )
        } else {
            (None, None)
        };
        if loss.is_some() {
            return Ok(None);
        }
        let runtime_scope = if let Some(key) = &candidate.ack.house {
            HouseId::new(self.world_id, key)
                .ok_or(Rejected)?
                .runtime_scope()
                .map_err(|_| Rejected)?
        } else {
            RuntimeScopeRefV1::channel(self.world_id, self.channel_id)
        };
        let destination = retained_destination;
        let expected = CurrentCharacterItemFence {
            character_id: crate::domain::CharacterId::from_bytes(
                *candidate.current.character_id.as_bytes(),
            )
            .map_err(|_| Unavailable)?,
            game_session_id: destination,
            connection_generation: crate::foundation::ConnectionGeneration::new(
                candidate.ack.connection_generation,
            )
            .map_err(|_| Unavailable)?,
            character_lease_generation: candidate.ack.lease_generation,
            runtime_scope,
            scope_ownership_generation: ScopeOwnershipGeneration::new(
                candidate.ack.scope_generation,
            )
            .map_err(|_| Unavailable)?,
        };
        let mut pending = AdmittedSession {
            game_session_id: destination,
            world_id: self.world_id,
            channel_id: self.channel_id,
            runtime_actor: retained_actor,
            first_entry: FirstEntryOutcome::RefusedUnavailable,
            controller: Some(ControllerBinding {
                transport: attempt.transport,
                account_id: candidate.account,
            }),
            continuity: SessionContinuity {
                connection_generation: candidate.ack.connection_generation,
                selected_capabilities: selected,
                house_input_pending: Some(true),
                ..SessionContinuity::FRESH
            },
            item_fence: Some(expected),
        };
        // The old transport's read views pause while the deciding transaction
        // runs, including if this join is cancelled or the COMMIT reply is lost.
        let paused_views =
            retained_actor.map(|actor| states.pause_transport_views(actor, destination));
        drop((states, runtime, lane));
        oteryn_gameplay_dispatch_core::gameplay_transport::connection::join_recovery::retain_join(
            pending,
            oteryn_gameplay_dispatch_core::gameplay_transport::connection::join_recovery::JoinAction::NativeHouse {
                expected: Box::new(candidate.clone()),
                paused_views: paused_views.clone(),
            },
        );
        let recovering = self.root.recover_house_transfer(
            self.character,
            self.holder,
            candidate
                .with_security_revocation_freshness(self.states.security_revocation_stream_enabled)
                .with_connection_source(self.states.connection_source()),
            verified,
            attempt.transport,
            capabilities.current_check(),
        );
        #[cfg(any(test, feature = "test-support"))]
        let recovering = async {
            if let Ok(barrier) = RECOVERED_HOUSE_TEST_BARRIER.try_with(Clone::clone)
                && barrier.lose_commit_ack
            {
                barrier.deciding.notify_one();
                barrier.decide.notified().await;
                return crate::durability::with_stalled_commit_response(recovering)
                    .await
                    .0;
            }
            recovering.await
        };
        let recovered = recovering.await;
        use crate::durability::DurabilityError;
        if let (Some(actor), Some(paused)) = (retained_actor, &paused_views)
            && !matches!(
                recovered,
                Err(DurabilityError::CommitOutcomeUnknown | DurabilityError::InvalidStoredState)
            )
        {
            let (runtime, mut states) = self.runtime_with_spell_states().await;
            let current = runtime.player_control_facts(actor, destination).is_ok()
                || runtime.house_actor_state(actor, destination).is_ok();
            states.resolve_transport_views(
                actor,
                destination,
                paused,
                recovered
                    .as_ref()
                    .ok()
                    .filter(|_| current)
                    .map(|recovered| recovered.ack.connection_generation),
            );
        }
        let recovered = recovered.map_err(|_| Unavailable)?;
        pending.continuity.connection_generation = recovered.ack.connection_generation;
        pending.item_fence = Some(CurrentCharacterItemFence {
            connection_generation: crate::foundation::ConnectionGeneration::new(
                recovered.ack.connection_generation,
            )
            .map_err(|_| Unavailable)?,
            ..expected
        });
        oteryn_gameplay_dispatch_core::gameplay_transport::connection::join_recovery::retain_committed_session(pending);
        #[cfg(any(test, feature = "test-support"))]
        if let Ok(barrier) = RECOVERED_HOUSE_TEST_BARRIER.try_with(Clone::clone) {
            barrier.committed.notify_one();
            barrier.read_current.notified().await;
        }
        self.install_recovered_house(recovered, pending)
            .await
            .map(Some)
    }

    pub async fn install_recovered_house(
        &self,
        recovered: crate::durability::house_transfer::HouseTransferRecovery,
        pending: AdmittedSession,
    ) -> Result<
        AdmittedSession,
        oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmissionRefusal,
    > {
        use oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmissionRefusal::*;
        let destination = pending.game_session_id;
        let retained_actor = pending.runtime_actor;
        let controller = pending.controller.ok_or(Rejected)?;
        let store = FreshAdmissionStore::from_root(self.root.clone());
        let retry =
            oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget::for_root(
                &destination,
                self.root,
            );
        let current = retry
            .retry_unavailable(async || {
                store
                    .current_session_at(destination)
                    .await
                    .map_err(|error| match error {
                        crate::durability::DurabilityError::RootPassDeadlineExceeded => Unavailable,
                        other => oteryn_gameplay_dispatch_core::gameplay_transport::activity_recovery::projection_refusal(other),
                    })
            })
            .await;
        let (current, _) = current?;
        let fence = oteryn_gameplay_dispatch_core::gameplay_transport::item_fence_of(current)
            .ok_or(Unavailable)?;
        if current.session_state() != crate::foundation::GameSessionState::Active
            || current.current_transport() != Some(controller.transport)
            || Some(fence) != pending.item_fence
            || current.current_connection_generation().get() != recovered.ack.connection_generation
        {
            return Err(Rejected);
        }
        let ingress = &self.states.command_ingress;
        if let Ok(id) = CommandId::new(recovered.command) {
            let payload =
                wire::encode_house_transfer_ack(&recovered.ack).map_err(|_| Unavailable)?;
            // A live source lost its result before the handoff could publish.
            // Cold recovery may have no local source ledger.
            let _ = ingress.complete_house_transfer(
                CommandRef::new(recovered.source, id),
                recovered.ack.transfer,
                false,
                &payload,
            );
        }
        let lease = CharacterLease::new(
            recovered.current.character_id,
            recovered.ack.lease_generation,
        )
        .map_err(|_| Unavailable)?;
        let mut position = LocalPosition {
            x: recovered.ack.position[0],
            y: recovered.ack.position[1],
            floor: recovered.ack.position[2]
                .try_into()
                .map_err(|_| Unavailable)?,
        };
        let mut stored = recovered.placement;
        let mut origin = LocalPosition {
            x: stored.record.cell.x,
            y: stored.record.cell.y,
            floor: stored.record.cell.floor,
        };
        if let Some(metadata) = &recovered.house_position {
            if recovered.ack.house.as_deref() != Some(metadata.house.house_key())
                || metadata.origin_channel != self.channel_id
                || metadata.house.world_id() != self.world_id
            {
                return Err(Rejected);
            }
            position = LocalPosition {
                x: stored.record.cell.x,
                y: stored.record.cell.y,
                floor: stored.record.cell.floor,
            };
            origin = LocalPosition {
                x: metadata.origin.x,
                y: metadata.origin.y,
                floor: metadata.origin.floor,
            };
        } else if recovered.ack.house.is_some() && stored.key.write_sequence != 1 {
            // Legacy entry-only checkpoint encoded the Channel origin; no other
            // unscoped row can stand in for a current named-House position.
            return Err(Rejected);
        }
        // The handoff may have committed under earlier content. A tile this House no longer
        // has keeps its old record, which the placement below refuses.
        if let Some(key) = &recovered.ack.house
            && let Some(record) = self.repinned_house_record(
                &*self.runtime.lock().await,
                key,
                position,
                stored.record,
            )
        {
            stored.record = record;
        }
        let house = recovered
            .ack
            .house
            .as_ref()
            .map(|key| {
                let house = HouseId::new(self.world_id, key).ok_or(Rejected)?;
                Ok::<
                    _,
                    oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmissionRefusal,
                >(
                    oteryn_gameplay_entities::carrier::house_custody::HouseActorState {
                        house: key.clone(),
                        scope: house.runtime_scope().map_err(|_| Unavailable)?,
                        generation: ScopeOwnershipGeneration::new(recovered.ack.scope_generation)
                            .map_err(|_| Unavailable)?,
                        position,
                        lease,
                        origin_position: origin,
                    },
                )
            })
            .transpose()?;
        // Reuse the exact live predecessor if this recovery has a retained actor.
        let predecessor = {
            let _lane = self
                .host
                .optional_spell_lane_permit()
                .await
                .ok_or(Unavailable)?;
            let (runtime, spells) = self.runtime_with_spell_states().await;
            retained_actor.map(|actor| {
                (
                    runtime.read_house_movement(actor, destination).ok(),
                    runtime.read_actor_position(actor).ok(),
                    spells.cooldown_transport_generation(actor, destination),
                )
            })
        };
        let owners: &AdmissionOwners<'_, '_, '_> = self;
        let install = |read: Option<crate::durability::house_interior::HouseStepSnapshot>,
                       busy: &mut bool| {
            let Some(_lane) = self.spell_lane.try_acquire() else {
                *busy = true;
                return Err(Unavailable);
            };
            let (Ok(mut runtime), Ok(mut spells), Ok(mut attack)) = (
                self.runtime.try_lock(),
                self.states.spell_states.try_lock(),
                self.states.attack.try_lock(),
            ) else {
                *busy = true;
                #[cfg(any(test, feature = "test-support"))]
                let _ = RECOVERED_HOUSE_TEST_BARRIER
                    .try_with(|barrier| barrier.collision_busy.notify_one());
                return Err(Unavailable);
            };
            let timed = &self.states.timed_items;
            let Ok(mut clocks) = timed.sessions.try_lock() else {
                *busy = true;
                return Err(Unavailable);
            };
            if let Some(previous) = retained_actor {
                let native = runtime
                    .house_player_for_session(destination)
                    .map_err(|_| Unavailable)?
                    .map(|(actor, _)| actor);
                let channel = runtime
                    .positioned_player_for_session(destination)
                    .map_err(|_| Unavailable)?
                    .map(|(actor, _)| actor);
                let actual = native.or(channel);
                if actual != Some(previous)
                    || predecessor
                        .as_ref()
                        .is_none_or(|(house, channel, generation)| {
                            runtime
                                .read_house_movement(previous, destination)
                                .ok()
                                .as_ref()
                                != house.as_ref()
                                || runtime.read_actor_position(previous).ok().as_ref()
                                    != channel.as_ref()
                                || !spells.current_cooldown_transport(
                                    previous,
                                    destination,
                                    *generation,
                                )
                                || *generation > recovered.ack.connection_generation
                        })
                {
                    return Err(Rejected);
                }
            } else if runtime
                .house_player_for_session(destination)
                .map_err(|_| Unavailable)?
                .is_some()
                || runtime
                    .positioned_player_for_session(destination)
                    .map_err(|_| Unavailable)?
                    .is_some()
            {
                return Err(Rejected);
            }
            if house.is_none()
                && (runtime.binding().runtime_scope() != fence.runtime_scope
                    || runtime.binding().scope_generation() != fence.scope_ownership_generation)
            {
                return Err(Rejected);
            }
            if stored.record.coordinate_frame_digest != runtime.content_pin().frame_binding_digest()
                || stored.record.server_artifact_digest
                    != runtime.content_pin().server_artifact_digest()
                || stored.record.map_revision_digest != runtime.map_revision_digest()
            {
                return Err(Rejected);
            }
            if let Some(read) = read {
                let state = house.as_ref().ok_or(Unavailable)?;
                let Ok(doors) = self.door.try_lock() else {
                    *busy = true;
                    return Err(Unavailable);
                };
                let existing = runtime
                    .house_player_for_session(destination)
                    .map_err(|_| Unavailable)?;
                let mut placed = stored.record;
                placed.cell = LastPositionCell {
                    x: position.x,
                    y: position.y,
                    floor: position.floor,
                };
                if !(crate::gameplay_transport::house_transfer::movement::PlacementCheck {
                    owner: owners,
                    runtime: &runtime,
                    candidate: state,
                    record: &placed,
                    doors: doors.blocking_cells(),
                    except: existing.as_ref().map(|(actor, _)| *actor),
                    allow_entry_threshold: !recovered.admission_restore,
                    retain_hireling_overlap: existing
                        .as_ref()
                        .is_some_and(|(_, held)| held.position == position),
                })
                .validates(
                    &crate::durability::house_transfer::HouseAdmissionRead {
                        interior: read.interior,
                        hirelings: read.hirelings,
                        door_access: read.door_access,
                        released_solids: read.released_solids,
                    },
                ) {
                    return Err(Rejected);
                }
            }
            let views = spells
                .prepare_recovered_house_transfer_views(&runtime, &attack, &recovered)
                .ok_or(Unavailable)?;
            let retained_fresh = if recovered.admission_restore {
                let state = house.clone().ok_or(Unavailable)?;
                let source_lease = CharacterLease::new(
                    recovered.current.character_id,
                    recovered
                        .ack
                        .lease_generation
                        .checked_sub(1)
                        .ok_or(Unavailable)?,
                )
                .map_err(|_| Unavailable)?;
                runtime
                    .restore_retained_house_admission(
                        recovered.source,
                        destination,
                        source_lease,
                        state,
                    )
                    .map_err(|_| Unavailable)?
            } else {
                None
            };
            let actor = match retained_fresh {
                Some(actor) => actor,
                None => runtime
                    .restore_transfer_actor(
                        recovered.source,
                        destination,
                        lease,
                        position,
                        house.clone(),
                    )
                    .map_err(|_| Unavailable)?,
            };
            timed.transfer_house_clocks(&mut clocks, recovered.source, destination);
            if let Some(views) = views {
                spells
                    .commit_house_transfer_views(&runtime, &mut attack, views)
                    .ok_or(Unavailable)?;
            }
            spells.replace_cooldown_transport(
                actor,
                destination,
                recovered.ack.connection_generation,
            );
            Ok(actor)
        };

        // A normal handoff keeps its reserved threshold until the first command.
        let request = if let Some(state) = &house
            && recovered.admission_restore
        {
            Some(crate::durability::house_interior::HouseStepReadRequest {
                fence,
                origin_channel: *self.channel_id.as_bytes(),
                house: HouseId::new(self.world_id, &state.house).ok_or(Rejected)?,
                content_digest: stored.record.server_artifact_digest,
                bundle: self.bundle_map().map(|map| map.overlay.base().digest()),
            })
        } else {
            None
        };
        #[cfg(any(test, feature = "test-support"))]
        if let Ok(barrier) = RECOVERED_HOUSE_TEST_BARRIER.try_with(Clone::clone) {
            barrier.installing.notify_one();
            barrier.install.notified().await;
        }
        let actor = loop {
            let mut busy = false;
            let installed = if let Some(request) = &request {
                let mut context = (&install, &mut busy, None);
                let result = self
                    .root
                    .with_house_step_read(
                        self.character,
                        self.holder,
                        request.clone(),
                        &mut context,
                        |read, (install, busy, result)| {
                            *result = Some(install(Some(read), busy));
                            false
                        },
                    )
                    .await;
                let (_, _, installed) = context;
                busy |= installed.is_none()
                    && result
                        .as_ref()
                        .is_err_and(|error| error.is_holder_unavailable());
                // SQL cleanup cannot undo a placement already published by the callback.
                installed.unwrap_or(match result {
                    Err(crate::durability::DurabilityError::CommitRejected) => Err(Rejected),
                    _ => Err(Unavailable),
                })
            } else {
                let mut installed = None;
                let read = self
                    .root
                    .with_current_handoff_session(
                        self.character,
                        fence,
                        controller.transport,
                        || {
                            installed = Some(install(None, &mut busy));
                        },
                    )
                    .await;
                if let Some(installed) = installed {
                    installed
                } else {
                    busy = read
                        .as_ref()
                        .is_err_and(|error| error.is_holder_unavailable());
                    match read {
                        Err(crate::durability::DurabilityError::CommitRejected) => Err(Rejected),
                        _ => Err(Unavailable),
                    }
                }
            };
            if !busy || !retry.retries_unavailable(Unavailable).await {
                break installed?;
            }
        };
        let retained_idle = self
            .states
            .gameplay_idle_presence
            .retained_idle(destination, actor)
            .or_else(|| {
                self.states
                    .gameplay_idle_presence
                    .retained_idle(recovered.source, actor)
            });
        let account = recovered.account;
        let mut admitted = AdmittedSession {
            runtime_actor: Some(actor),
            first_entry: FirstEntryOutcome::Reconciled,
            ..pending
        };
        oteryn_gameplay_dispatch_core::gameplay_transport::connection::join_recovery::retain_committed_session(admitted);
        if let Some(idle) = retained_idle {
            admitted.continuity.gameplay_idle = idle;
        }
        if recovered.ack.house.is_none() {
            self.carry_recovered_house_session_views(recovered.source, &admitted)
                .await?;
            self.initialize_transferred_channel(&retry, &admitted, &recovered.placement.record)
                .await
                .ok_or(Unavailable)?;
            let has_progression = self
                .states
                .progression_sessions
                .lock()
                .map_err(|_| Unavailable)?
                .contains_key(&destination);
            let has_quests = self
                .states
                .quest_sessions
                .lock()
                .map_err(|_| Unavailable)?
                .contains_key(&destination);
            if !has_progression {
                self.admit_progression_session(&mut admitted).await;
            }
            if !has_quests {
                self.host.admit_quest_session(&admitted).await;
            }
        }
        if recovered.ack.house.is_some() {
            self.admit_premium(account, admitted.game_session_id);
            self.host
                .restore_house(&retry, &admitted, &stored.record, false)
                .await
                .ok_or(Unavailable)?;
            self.restore_house_admission_views(&admitted, Some(recovered.source))
                .await?;
            self.host
                .recall_lost_houses(&retry)
                .await
                .ok_or(Unavailable)?;
            self.host
                .refresh(
                    actor,
                    oteryn_gameplay_dispatch_core::gameplay_transport::connection::UseCommand {
                        game_session_id: admitted.game_session_id,
                        command_id: admitted.continuity.next_command_id,
                        item_fence: admitted.item_fence,
                    },
                )
                .await
                .ok_or(Unavailable)?;
        }
        let mut checkpoint = stored.record;
        checkpoint.cell = LastPositionCell {
            x: position.x,
            y: position.y,
            floor: position.floor,
        };
        self.track_transferred_position(
            recovered.source,
            destination,
            actor,
            &checkpoint,
            fence.character_id,
        )
        .await
        .ok_or(Unavailable)?;
        self.states.command_ingress.admit(destination);
        self.states.gameplay_idle_presence.observe(admitted);
        self.states.gameplay_idle_presence.forget(recovered.source);
        Ok(admitted)
    }
}

impl<H: HouseHost> HouseOwner<'_, '_, '_, '_, H> {
    pub async fn initialize_transferred_channel(
        &self,
        budget: &oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget<'_>,
        admitted: &AdmittedSession,
        saved: &LastPositionRecord,
    ) -> Option<()> {
        let actor = admitted.runtime_actor?;
        {
            let runtime = self.runtime.lock().await;
            if self
                .states
                .spell_states
                .lock()
                .await
                .get(&runtime, actor, admitted.game_session_id)
                .is_some()
            {
                return Some(());
            }
        }
        let fence = admitted.item_fence?;
        let character = fence.character_id;
        let (facts, revision) = match self.host.load_character_cast_facts(
            self.root,
            self.character,
            character,
        )
        .await
        {
            oteryn_gameplay_dispatch_core::gameplay_transport::spell_character_facts::CastFactsLoad::Ready {
                facts,
                character_revision,
            }
            | oteryn_gameplay_dispatch_core::gameplay_transport::spell_character_facts::CastFactsLoad::NoVocation {
                facts,
                character_revision,
            } => (facts, character_revision),
            oteryn_gameplay_dispatch_core::gameplay_transport::spell_character_facts::CastFactsLoad::Unavailable => return None,
        };
        let monk = self
            .host
            .monk_values_of(facts.vocation, self.load_monk_state(character).await?);
        let combat_build = self
            .load_admission_combat_build(budget, fence, None)
            .await
            .ok()?;
        let stamina = self
            .root
            .read_hunting_stamina(self.character, character)
            .await
            .ok()?;
        let gourmet = self
            .root
            .read_gourmet_conditions(self.character, character)
            .await
            .ok()?;
        let stance = self
            .root
            .read_character_stance(self.character, character)
            .await
            .ok()?;
        let effects = self
            .host
            .read_admission_effects(admitted.game_session_id)
            .await
            .ok()?;
        let wheel_bonus = self
            .host
            .admission_wheel_vital_bonuses(
                character,
                Some(admitted.controller?.account_id),
                combat_build.build.vocation(),
                facts.level,
            )
            .await;
        let latest = self
            .root
            .read_current_character(self.character, character)
            .await
            .ok()?;
        let (current, _) = FreshAdmissionStore::from_root(self.root.clone())
            .current_session_at(admitted.game_session_id)
            .await
            .ok()?;
        if latest.revision != revision
            || current.current_transport() != Some(admitted.controller?.transport)
            || oteryn_gameplay_dispatch_core::gameplay_transport::item_fence_of(current)
                != admitted.item_fence
        {
            return None;
        }
        self.reserve_precondition().await.ok()?;
        let runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        let gourmet_created = !states
            .actors
            .iter()
            .any(|(held, session, _)| *held == actor && *session == admitted.game_session_id);
        states.initialize_admitted(
            &runtime,
            actor,
            admitted.game_session_id,
            facts,
            monk,
            self.owner_now(),
            saved.vitals.map(|v| (v.health(), v.mana())),
            saved.rest,
            wheel_bonus,
        )?;
        if gourmet_created {
            let state = states.get_mut(&runtime, actor, admitted.game_session_id)?;
            crate::spell::actor_conditions::restore_gourmet_food(
                state,
                gourmet,
                self.owner_now().get() / 1000,
            )
            .ok()?;
            self.host.remember(
                &mut states,
                actor,
                admitted.game_session_id,
                gourmet,
                self.owner_now().get(),
            );
        }
        if !states.load_owned_stance(
            &runtime,
            actor,
            admitted.game_session_id,
            &stance,
            self.spells,
        ) {
            return None;
        }
        combat_build.install(states.get_mut(&runtime, actor, admitted.game_session_id)?)?;
        states.load_stamina(&runtime, actor, admitted.game_session_id, stamina);
        drop(states);
        self.host
            .install_admission_suppressions(&runtime, actor, admitted.game_session_id, effects)
            .await?;
        Some(())
    }
}
