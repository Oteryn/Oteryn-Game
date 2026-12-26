use super::super::super as transport;
use super::super::{AdmittedSession, FreshAdmissionAuthority};
use super::Dispatch;
use crate::foundation::CommandStatus;
use oteryn_protocol_oteryn::{
    COMMAND_BUSY_REFUSAL, ClientCommandView, prey as wire,
    refusal_detail::{RefusalDetail, append_command_refusal_detail},
};

pub(in super::super) async fn route<A: FreshAdmissionAuthority>(
    authority: &A,
    admitted: &AdmittedSession,
    command: ClientCommandView<'_>,
) -> Option<Dispatch> {
    Some(
        match authority
            .prey_command_detailed(*admitted, command.command_id, command.payload)
            .await
        {
            Ok(transport::guild_intent::GuildReply::Payload(bytes)) => Dispatch::Guild(bytes),
            Ok(transport::guild_intent::GuildReply::Rejected) => Dispatch::Unregistered,
            Ok(transport::guild_intent::GuildReply::Unavailable) => return None,
            Err(reason) => {
                if let Some(answer) = busy_answer(command.payload, reason) {
                    return Some(answer);
                }
                let mut payload = Vec::new();
                append_command_refusal_detail(
                    &mut payload,
                    &admitted.continuity.selected_capabilities.to_vec(),
                    reason,
                );
                if payload.is_empty() {
                    Dispatch::Unregistered
                } else {
                    Dispatch::Reply(CommandStatus::Rejected, payload)
                }
            }
        },
    )
}

/// A Prey command that ended because the database was busy. The owner also reports a refused
/// checkpoint read as `Unavailable`, which tells the player that Prey itself is not there. The
/// attempt repeats if it wrote nothing; otherwise the player is told that the server is busy. An
/// attempt that may have sent the command's own write keeps its answer.
fn busy_answer(payload: &[u8], reason: RefusalDetail) -> Option<Dispatch> {
    if !matches!(reason, RefusalDetail::Busy | RefusalDetail::Unavailable)
        || transport::current_write().has_issued_write()
    {
        return None;
    }
    // Whether the latest holder request was refused at all, whatever ran before it.
    let _refused = crate::durability::checkout_refusal_ended_attempt(true)?;
    let query = matches!(wire::decode_request(payload), Ok(wire::Request::Query));
    if let Some(busy) = crate::durability::checkout_refusal_ended_attempt(query) {
        return Some(Dispatch::Retry(busy));
    }
    Some(Dispatch::Reply(
        CommandStatus::Rejected,
        COMMAND_BUSY_REFUSAL.to_vec(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_refused_checkpoint_read_repeats_and_a_real_refusal_keeps_its_reason()
    -> Result<(), String> {
        for request in [
            wire::Request::Query,
            wire::Request::ListReroll { slot: 1 },
            wire::Request::Select { slot: 1, index: 1 },
        ] {
            let payload = wire::encode_request(&request).map_err(|error| format!("{error:?}"))?;
            for reason in [RefusalDetail::Unavailable, RefusalDetail::Busy] {
                let refused = crate::durability::track_holder_use(async {
                    crate::durability::note_refused_checkout_for_test();
                    busy_answer(&payload, reason)
                })
                .await;
                assert!(
                    matches!(refused, Some(Dispatch::Retry(_))),
                    "{request:?} {reason:?}"
                );
            }
            // A rule of the owner stays its answer, whatever the holder did before.
            let ruled = crate::durability::track_holder_use(async {
                crate::durability::note_refused_checkout_for_test();
                busy_answer(&payload, RefusalDetail::SlotLocked)
            })
            .await;
            assert!(ruled.is_none(), "{request:?}");
            // `Unavailable` with a free database is what the owner means.
            let unavailable = crate::durability::track_holder_use(async {
                busy_answer(&payload, RefusalDetail::Unavailable)
            })
            .await;
            assert!(unavailable.is_none(), "{request:?}");
        }
        Ok(())
    }
}
