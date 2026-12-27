//! Resolve an unpublished join using independently read receipts and live fences.
use super::super::super::house_query::host::{JoinAction, UnpublishedJoin};
use super::*;
use crate::durability::DurabilityError;
use crate::foundation::GameSessionId;
pub(super) use oteryn_gameplay_dispatch_house::gameplay_transport::house_transfer::admission::unpublished::{SavedHousePlacement};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn reconcile_unpublished_join(
        &self,
        pending: &mut UnpublishedJoin,
        ended: AdmittedSession,
    ) -> Result<AdmittedSession, ()> {
        self.house()
            .reconcile_unpublished_join(pending, ended)
            .await
    }

    pub(in crate::gameplay_transport) async fn reconcile_interrupted_resume(
        &self,
        pending: &UnpublishedJoin,
    ) -> Result<AdmittedSession, ()> {
        use super::super::super::house_query::host::GraceExpiryResult;
        use crate::foundation::CompleteReconnectOutcomeV1;
        let mut source = pending.source;
        let inactive = AdmittedSession {
            runtime_actor: None,
            ..source
        };
        let store = FreshAdmissionStore::from_root(self.root.clone());
        match &pending.action {
            JoinAction::Fresh { .. } => Err(()),
            JoinAction::NativeActivity => Ok(inactive),
            JoinAction::CapabilityMismatch {
                epoch,
                activity_store,
            } => {
                let scoped = self.resolve_runtime_view(source).await?;
                let owner = scoped.as_ref().unwrap_or(self);
                let outcome = match activity_store {
                    Some(store) => {
                        owner
                            .release_terminal_with_store(
                                source,
                                super::super::super::house_query::host::TerminalRelease::CapabilityMismatch(
                                    *epoch,
                                ),
                                (**store).clone(),
                                false,
                            )
                            .await
                    }
                    None => owner.release_capability_mismatch(source, *epoch).await,
                };
                if outcome == GraceExpiryResult::Released {
                    owner.forget_lost(
                        source.game_session_id,
                        source.continuity.connection_generation,
                    );
                }
                match outcome {
                    GraceExpiryResult::Unknown => Err(()),
                    _ => Ok(inactive),
                }
            }
            JoinAction::Resume {
                identity,
                operation,
                epoch,
                house,
            } => {
                let committed = match operation {
                    Some(operation) => store
                        .reconcile_complete_reconnect(operation)
                        .await
                        .map_err(|_| ())?
                        .is_some_and(|receipt| {
                            matches!(
                                receipt.outcome,
                                CompleteReconnectOutcomeV1::Committed { .. }
                            )
                        }),
                    None => false,
                };
                if !committed {
                    store
                        .abort_complete_reconnect(identity)
                        .await
                        .map_err(|_| ())?;
                    return Ok(inactive);
                }
                let current = store
                    .current_session(source.game_session_id)
                    .await
                    .map_err(|_| ())?;
                if current.session_state() != GameSessionState::Active
                    || current.current_transport()
                        != source.controller.map(|controller| controller.transport)
                    || super::super::super::house_query::host::item_fence_of(current)
                        != source.item_fence
                {
                    return Ok(inactive);
                }
                let scoped = self.resolve_runtime_view(source).await?;
                let owner = scoped.as_ref().unwrap_or(self);
                if *house
                    && !owner
                        .read_house_resume(source.runtime_actor.ok_or(())?, source.game_session_id)
                        .await
                        .map_err(|_| ())?
                {
                    return match owner.release_abandoned_session(source).await {
                        GraceExpiryResult::Unknown => Err(()),
                        _ => Ok(inactive),
                    };
                }
                let predecessor = source
                    .continuity
                    .connection_generation
                    .checked_sub(1)
                    .ok_or(())?;
                owner
                    .restore_committed_resume(source, *epoch, *house, predecessor)
                    .await
                    .map_err(|_| ())?;
                self.activity_runtimes.remember(source)?;
                Ok(source)
            }
            JoinAction::NativeHouse {
                expected,
                paused_views,
            } => {
                let current = store
                    .current_session(source.game_session_id)
                    .await
                    .map_err(|_| ())?;
                if let (Some(actor), Some(paused)) = (source.runtime_actor, paused_views) {
                    // current_session serializes on the admission relations with
                    // the deciding transaction, including an unacknowledged commit.
                    self.states
                        .spell_states
                        .lock()
                        .await
                        .resolve_transport_views(
                            actor,
                            source.game_session_id,
                            paused,
                            Some(current.current_connection_generation().get()),
                        );
                }
                if current.session_state() != GameSessionState::Active
                    || current.current_transport()
                        != source.controller.map(|controller| controller.transport)
                {
                    return Ok(inactive);
                }
                let fence =
                    super::super::super::house_query::host::item_fence_of(current).ok_or(())?;
                let Some(mut recovered) = self
                    .root
                    .house_transfer_recovery(source.game_session_id)
                    .await
                    .map_err(|_| ())?
                else {
                    return Err(());
                };
                if recovered.ack != expected.ack
                    || recovered.source != expected.source
                    || recovered.command != expected.command
                    || recovered.account != expected.account
                    || recovered.started
                    || Some(CurrentCharacterItemFence {
                        connection_generation: source.item_fence.ok_or(())?.connection_generation,
                        ..fence
                    }) != source.item_fence
                {
                    return Err(());
                }
                recovered.ack.connection_generation = fence.connection_generation.get();
                source.continuity.connection_generation = fence.connection_generation.get();
                source.item_fence = Some(fence);
                self.reserve_precondition().await.map_err(|_| ())?;
                self.install_recovered_house(recovered, source)
                    .await
                    .map_err(|_| ())
            }
        }
    }

    pub(in crate::gameplay_transport) async fn release_refused_house_placement(
        &self,
        source: AdmittedSession,
        inactive: AdmittedSession,
        actor: ExactActorRef,
        fence: CurrentCharacterItemFence,
    ) -> Result<AdmittedSession, ()> {
        let controller = source.controller.ok_or(())?;
        // The source is terminal even if destination cleanup must be retried.
        self.release_premium(controller.account_id, source.game_session_id);
        self.root
            .release_unplaced_house_admission(
                self.holder,
                fence,
                controller.transport,
                &super::super::super::house_query::host::canonical_uuid(&controller.account_id),
            )
            .await
            .map_err(|_| ())?;
        let destination = fence.game_session_id;
        let current = FreshAdmissionStore::from_root(self.root.clone())
            .current_session(destination)
            .await
            .map_err(|_| ())?;
        if current.session_state() == GameSessionState::Terminal {
            // Placement can publish before its collision read is acknowledged. If
            // access changed during recovery, retire the already-moved actor too.
            self.retire_refused_house_actor(controller.account_id, destination, actor)
                .await?;
        }
        self.retire_refused_house_actor(controller.account_id, source.game_session_id, actor)
            .await?;
        Ok(inactive)
    }

    async fn retire_refused_house_actor(
        &self,
        account: [u8; 16],
        session: GameSessionId,
        actor: ExactActorRef,
    ) -> Result<(), ()> {
        self.release_premium(account, session);
        let absent = self
            .runtime
            .lock()
            .await
            .prove_player_session_absent(session)
            .map_err(|_| ())?
            .is_some();
        if absent {
            self.states.forget_session(session);
        } else if self.retire_reconciled(account, session, actor).await
            == super::super::super::house_query::host::GraceExpiryResult::Unknown
        {
            return Err(());
        }
        Ok(())
    }

    pub(in crate::gameplay_transport) async fn place_saved_house(
        &self,
        fence: CurrentCharacterItemFence,
        house: &HouseId,
        placement: &SavedHousePlacement,
    ) -> Result<bool, DurabilityError> {
        let read = crate::durability::house_interior::HouseStepReadRequest {
            fence,
            origin_channel: *self.channel_id.as_bytes(),
            house: house.clone(),
            content_digest: placement.record.server_artifact_digest,
            bundle: self.bundle_map().map(|map| map.overlay.base().digest()),
        };
        let mut install = (self, placement, None);
        let result = self
            .root
            .with_house_step_read(
                self.character,
                self.holder,
                read,
                &mut install,
                move |read, (owner, placement, result)| {
                    // SQL has locked the collision facts. Contention on runtime
                    // is retryable because no placement decision was made.
                    let Some(_lane) = owner.spell_lane.try_acquire() else {
                        return false;
                    };
                    let (Ok(mut runtime), Ok(doors)) =
                        (owner.runtime.try_lock(), owner.door.try_lock())
                    else {
                        return false;
                    };
                    let SavedHousePlacement {
                        source,
                        source_lease,
                        actor,
                        house,
                        record,
                    } = *placement;
                    let destination = fence.game_session_id;
                    if let Ok(held) = runtime.house_actor_state(*actor, destination) {
                        if held == *house {
                            *result = Some(Ok(true));
                        }
                        return false;
                    }
                    let valid = PlacementCheck {
                        owner,
                        runtime: &runtime,
                        candidate: house,
                        record,
                        doors: doors.blocking_cells(),
                        except: Some(*actor),
                        retain_hireling_overlap: false,
                        allow_entry_threshold: false,
                    }
                    .validates(
                        &crate::durability::house_transfer::HouseAdmissionRead {
                            interior: read.interior,
                            hirelings: read.hirelings,
                            door_access: read.door_access,
                            released_solids: read.released_solids,
                        },
                    );
                    *result = Some(if valid {
                        runtime
                            .restore_admitted_house_actor(
                                *actor,
                                *source,
                                destination,
                                *source_lease,
                                house.clone(),
                            )
                            .map(|()| true)
                            .map_err(|_| DurabilityError::Unavailable)
                    } else {
                        Ok(false)
                    });
                    false
                },
            )
            .await;
        match (install.2, result) {
            (Some(decision), _) => decision,
            (None, Err(DurabilityError::CommitRejected)) => Ok(false),
            (None, result) => result.and(Err(DurabilityError::RootNotReady)),
        }
    }
}
