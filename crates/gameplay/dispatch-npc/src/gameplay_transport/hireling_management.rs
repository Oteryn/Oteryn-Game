//! Identity-specific management complements the existing command220 without guessing a Hireling.
use super::npc_command::host::{AdmittedSession, NpcHost, NpcOwner, OfferedCapability, UseCommand};
use oteryn_protocol_oteryn::hireling::{CAPABILITY_HIRELING_V1, management as wire};

pub fn offered(base: &[OfferedCapability], available: bool) -> Vec<OfferedCapability> {
    let mut offers: Vec<_> = base
        .iter()
        .copied()
        .filter(|c| c.id != wire::CAPABILITY_HIRELING_MANAGEMENT_V1)
        .collect();
    if available && offers.iter().any(|c| c.id == CAPABILITY_HIRELING_V1) {
        let at = offers.partition_point(|c| c.id < wire::CAPABILITY_HIRELING_MANAGEMENT_V1);
        offers.insert(
            at,
            OfferedCapability {
                id: wire::CAPABILITY_HIRELING_MANAGEMENT_V1,
                requires: &[CAPABILITY_HIRELING_V1],
            },
        );
    }
    offers
}
#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static OUTFIT_ACK_LOST: std::sync::Arc<std::sync::atomic::AtomicBool>;
}

pub async fn execute<H: NpcHost>(
    owner: &NpcOwner<'_, '_, '_, '_, H>,
    admitted: AdmittedSession,
    command: u64,
    request: wire::Request,
) -> Option<Vec<u8>> {
    if !admitted
        .continuity
        .selected_capabilities
        .contains(wire::CAPABILITY_HIRELING_MANAGEMENT_V1)
    {
        return None;
    }
    let fence = admitted.item_fence?;
    if !matches!(request, wire::Request::Projection) {
        let reference = crate::foundation::CommandRef::new(
            admitted.game_session_id,
            crate::foundation::CommandId::new(command).ok()?,
        );
        owner.host.mark_house_command(
            reference,
            fence,
            super::npc_command::host::HouseCommandReceipt::Management(request),
        );
    }
    let reply = match request {
        wire::Request::Projection => {
            let actor = admitted.runtime_actor?;
            super::hireling::refresh(
                owner,
                actor,
                UseCommand {
                    game_session_id: admitted.game_session_id,
                    command_id: command,
                    item_fence: Some(fence),
                },
            )
            .await?;
            let runtime = owner.runtime.lock().await;
            H::hireling_actor_bindings(&runtime, actor, admitted.game_session_id)?
        }
        wire::Request::List => owner
            .root
            .query_hirelings(
                owner.character,
                owner.holder,
                fence,
                *admitted.channel_id.as_bytes(),
                command,
            )
            .await
            .ok()?,
        wire::Request::ReturnToLamp { hireling } => {
            super::hireling::return_to_lamp(
                owner,
                admitted.runtime_actor?,
                UseCommand {
                    game_session_id: admitted.game_session_id,
                    command_id: command,
                    item_fence: Some(fence),
                },
                hireling,
            )
            .await?
        }
        wire::Request::Outfit { .. } => {
            let commit = owner.root.set_hireling_outfit(
                owner.character,
                owner.holder,
                fence,
                *admitted.channel_id.as_bytes(),
                command,
                request,
            );
            #[cfg(any(test, feature = "test-support"))]
            let result = if let Ok(reached) = OUTFIT_ACK_LOST.try_with(Clone::clone) {
                let (result, stalled) =
                    crate::durability::with_stalled_commit_response(commit).await;
                reached.store(stalled, std::sync::atomic::Ordering::Release);
                result
            } else {
                commit.await
            };
            #[cfg(not(any(test, feature = "test-support")))]
            let result = commit.await;
            let reply = match result {
                Ok(reply) => reply,
                Err(
                    crate::durability::DurabilityError::CommitTransactionTimeout
                    | crate::durability::DurabilityError::CommitRejected,
                ) => {
                    return encode_reply(wire::Reply::Refused(wire::Refusal::Conflict));
                }
                Err(_) => return None,
            };
            super::hireling::refresh_if_house(
                owner,
                admitted.runtime_actor?,
                UseCommand {
                    game_session_id: admitted.game_session_id,
                    command_id: command,
                    item_fence: Some(fence),
                },
            )
            .await?;
            reply
        }
    };
    encode_reply(reply)
}

pub fn encode_reply(mut reply: wire::Reply) -> Option<Vec<u8>> {
    if let wire::Reply::State(entries) = &mut reply {
        for entry in entries {
            if let Some((_, _, floor)) = &mut entry.position {
                if !(-15..=0).contains(floor) {
                    return None;
                }
                *floor = -*floor;
            }
        }
    }
    reply.encode_wire()
}
