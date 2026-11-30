//! HOUSE-1b owner commands composed from the admitted actor and current Channel owner.
use super::{ComposedFreshAdmission, connection::AdmittedSession};
use crate::durability::{house_disposition::HouseDispositionError, house_scope_handoff::HouseId};
use crate::foundation::{CommandId, CommandRef, RuntimeScopeRefV1};
use oteryn_gameplay_housing::house_move_out::HouseMoveOutCommand;
use oteryn_protocol_oteryn::{house_move_out as wire, refusal_detail::RefusalDetail};

#[derive(Debug)]
pub enum HouseMoveOutReply {
    Rejected(RefusalDetail),
    Payload(Vec<u8>),
    Unavailable,
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn house_move_out_wire(
        &self,
        admitted: AdmittedSession,
        id: u64,
        kind: u32,
        payload: &[u8],
    ) -> HouseMoveOutReply {
        use RefusalDetail as Reason;
        let Ok(request) = wire::decode_house_move_out_request(payload) else {
            return HouseMoveOutReply::Rejected(Reason::InvalidRequest);
        };
        let Ok(command) = CommandId::new(id) else {
            return HouseMoveOutReply::Rejected(Reason::InvalidRequest);
        };
        let Some(house) = HouseId::new(admitted.world_id, &request.house) else {
            return HouseMoveOutReply::Rejected(Reason::InvalidRequest);
        };
        let Some(fence) = admitted.item_fence else {
            return HouseMoveOutReply::Rejected(Reason::AuthorityChanged);
        };
        let runtime = self.runtime.lock().await;
        let binding = runtime.binding();
        let actor_current = admitted
            .runtime_actor
            .is_some_and(|actor| match fence.runtime_scope {
                RuntimeScopeRefV1::Channel { .. } => {
                    Some(admitted.channel_id) == binding.channel_id()
                        && fence.runtime_scope == binding.runtime_scope()
                        && fence.scope_ownership_generation == binding.scope_generation()
                        && runtime.owner_fence().is_ok()
                        && runtime
                            .player_control_facts(actor, admitted.game_session_id)
                            .is_ok_and(|facts| facts.control_loss.is_none())
                }
                RuntimeScopeRefV1::Instance { .. } => {
                    runtime
                        .house_actor_state(actor, admitted.game_session_id)
                        .is_ok_and(|state| {
                            state.scope == fence.runtime_scope
                                && state.generation == fence.scope_ownership_generation
                                && state.lease.character_id().as_bytes()
                                    == fence.character_id.as_bytes()
                                && state.lease.generation() == fence.character_lease_generation
                        })
                        && runtime
                            .house_player_control_facts(actor, admitted.game_session_id)
                            .is_ok_and(|facts| facts.control_loss.is_none())
                }
            });
        if !admitted
            .continuity
            .selected_capabilities
            .contains(wire::CAPABILITY_HOUSE_MOVE_OUT_V1)
            || fence.game_session_id != admitted.game_session_id
            || fence.connection_generation.get() != admitted.continuity.connection_generation
            || admitted.world_id != binding.world_id()
            || !actor_current
        {
            return HouseMoveOutReply::Rejected(Reason::AuthorityChanged);
        }
        let command = CommandRef::new(admitted.game_session_id, command);
        let result = match (kind, request.action) {
            (wire::COMMAND_TYPE_HOUSE_MOVE_OUT_QUERY, 0) => {
                self.root
                    .read_house_move_out_owner(self.character, self.holder, fence, house, command)
                    .await
            }
            (wire::COMMAND_TYPE_HOUSE_MOVE_OUT, 1 | 2) => {
                let action = if request.action == 1 {
                    HouseMoveOutCommand::Notice {
                        due_at_unix_ms: request.due_at_unix_ms,
                    }
                } else {
                    HouseMoveOutCommand::Cancel
                };
                self.retain_house_guild_command(
                    command, fence,
                    super::use_receipt_recovery::HouseGuildCommandReceipt::MoveOut(house.clone(), action),
                );
                self.root
                    .apply_house_move_out_command(
                        self.character,
                        self.holder,
                        fence,
                        command,
                        house,
                        action,
                    )
                    .await
            }
            _ => return HouseMoveOutReply::Rejected(Reason::InvalidRequest),
        };
        let reason = match result {
            Ok(result) => {
                return wire::encode_house_move_out_reply(&result)
                    .map_or(HouseMoveOutReply::Unavailable, HouseMoveOutReply::Payload);
            }
            Err(HouseDispositionError::InvalidRequest) => Reason::InvalidRequest,
            Err(HouseDispositionError::Rejected | HouseDispositionError::AuthorityChanged) => {
                Reason::AuthorityChanged
            }
            Err(HouseDispositionError::NotHouseOwner) => Reason::NotHouseOwner,
            Err(HouseDispositionError::InvalidNoticeWindow) => Reason::InvalidNoticeWindow,
            Err(HouseDispositionError::MoveOutAlreadyPending) => Reason::MoveOutAlreadyPending,
            Err(HouseDispositionError::NoCancellableNotice) => Reason::NoCancellableNotice,
            Err(HouseDispositionError::HouseSalePending) => Reason::HouseSalePending,
            Err(HouseDispositionError::Conflict) => Reason::ReplayConflict,
            Err(HouseDispositionError::Unavailable(
                crate::durability::DurabilityError::CommitTransactionTimeout | crate::durability::DurabilityError::CommitRejected,
            )) => Reason::Unavailable,
            Err(HouseDispositionError::Unavailable(_)) => return HouseMoveOutReply::Unavailable,
        };
        HouseMoveOutReply::Rejected(reason)
    }

    pub(super) async fn drain_source_house_dispositions(
        &self,
    ) -> Result<(), HouseDispositionError> {
        let start = self.background_start("house-recovery", 2);
        let mut failure = None;
        for index in (start..2).chain(0..start) {
            let result = self.background_unit("house-recovery", index + 1, async {
                if index == 0 {
                    self.drain_source_house_disposition_unit().await
                } else {
                    super::hireling::recall_lost_houses(self).await.ok_or(HouseDispositionError::Rejected)
                }
            }).await;
            if let Err(error) = result { failure = Some(error); }
        }
        failure.map_or(Ok(()), Err)
    }

    async fn drain_source_house_disposition_unit(&self) -> Result<(), HouseDispositionError> {
        let permit = self
            .optional_spell_lane_permit()
            .await
            .ok_or(HouseDispositionError::Rejected)?;
        let binding = {
            let runtime = self.runtime.lock().await;
            runtime
                .owner_fence()
                .map_err(|_| HouseDispositionError::Rejected)?;
            runtime.binding()
        };
        self.root
            .drain_house_dispositions(
                &permit,
                self.character,
                self.holder,
                binding.runtime_scope(),
                binding.scope_generation().get(),
            )
            .await
            .inspect_err(|_| {
                super::operator_event("house_disposition_deferred reason=delivery_failed items_retained");
            })?;
        drop(permit);
        Ok(())
    }
}
macro_rules! authority_methods {
    () => {
        fn house_move_out_command(
            &self,
            _admitted: $crate::gameplay_transport::connection::AdmittedSession,
            _id: u64,
            _kind: u32,
            _payload: &[u8],
        ) -> impl std::future::Future<
            Output = $crate::gameplay_transport::house_move_out::HouseMoveOutReply,
        > {
            async {
                $crate::gameplay_transport::house_move_out::HouseMoveOutReply::Rejected(
                    oteryn_protocol_oteryn::refusal_detail::RefusalDetail::Unavailable,
                )
            }
        }
    };
}
pub(super) use authority_methods;
macro_rules! composed_methods {
    () => {
        async fn house_move_out_command(
            &self,
            admitted: connection::AdmittedSession,
            id: u64,
            kind: u32,
            payload: &[u8],
        ) -> house_move_out::HouseMoveOutReply {
            self.house_move_out_wire(admitted, id, kind, payload).await
        }
    };
}
pub(super) use composed_methods;
