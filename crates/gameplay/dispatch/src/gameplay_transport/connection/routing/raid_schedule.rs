use super::super::super as transport;
use super::super::{AdmittedSession, FreshAdmissionAuthority};
use super::Dispatch;
use oteryn_protocol_oteryn::ClientCommandView;
use oteryn_protocol_oteryn::raid_schedule::{
    COMMAND_TYPE_RAID_SCHEDULE_QUERY, decode_raid_schedule_query,
};
use oteryn_protocol_oteryn::refusal_detail::{RefusalDetail, append_refusal_detail};
pub(in super::super) async fn route<A: FreshAdmissionAuthority>(
    authority: &A,
    admitted: &AdmittedSession,
    command: ClientCommandView<'_>,
) -> Option<Dispatch> {
    if command.command_type == COMMAND_TYPE_RAID_SCHEDULE_QUERY
        && decode_raid_schedule_query(command.payload).is_err()
    {
        // A malformed query is a client error; a negotiated session learns it is not possible.
        let mut bytes = Vec::new();
        append_refusal_detail(
            &mut bytes,
            admitted.continuity.selected_capabilities.as_slice(),
            Some(RefusalDetail::NotPossible),
        );
        return Some(Dispatch::Reply(
            crate::foundation::CommandStatus::Rejected,
            bytes,
        ));
    }
    Some(
        match transport::raid_schedule::dispatch(authority, *admitted, command).await {
            Some(Ok(bytes)) => Dispatch::Reply(crate::foundation::CommandStatus::Accepted, bytes),
            Some(Err(())) => {
                Dispatch::Reply(crate::foundation::CommandStatus::Rejected, Vec::new())
            }
            None => return None,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::{Dispatch, route};
    use crate::foundation::{ChannelId, GameSessionId, WorldId};
    use crate::gameplay_transport::{
        AdmissionRefusal, FirstEntryOutcome, FreshAdmissionAttempt, SessionContinuity,
    };
    use crate::gameplay_transport::connection::{AdmittedSession, FreshAdmissionAuthority};
    use crate::gameplay_transport::capabilities::{
        BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
    };
    use oteryn_protocol_oteryn::raid_schedule::{
        CAPABILITY_RAID_SCHEDULE_V1, COMMAND_TYPE_RAID_SCHEDULE_QUERY,
    };
    use oteryn_protocol_oteryn::refusal_detail::{
        CAPABILITY_REFUSAL_DETAIL_V1, RefusalDetail, split_refusal_detail,
    };
    use oteryn_protocol_oteryn::{ClientCommandView, CommandStatus};

    struct Owner;
    impl FreshAdmissionAuthority for Owner {
        async fn admit(
            &self,
            _: FreshAdmissionAttempt<'_>,
        ) -> Result<AdmittedSession, AdmissionRefusal> {
            Err(AdmissionRefusal::Rejected)
        }
    }

    #[tokio::test]
    async fn malformed_raid_schedule_query_returns_typed_refusal()
    -> Result<(), Box<dyn std::error::Error>> {
        let id = |tag| [tag, 0, 0, 0, 0, 0, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 0];
        let offered = [CAPABILITY_REFUSAL_DETAIL_V1, CAPABILITY_RAID_SCHEDULE_V1];
        let command = ClientCommandView {
            command_id: 1,
            command_type: COMMAND_TYPE_RAID_SCHEDULE_QUERY,
            payload: &[0],
        };
        for (requested, expected) in [
            (&offered[..], Some(RefusalDetail::NotPossible)),
            (&offered[1..], None),
        ] {
            let admitted = AdmittedSession {
                game_session_id: GameSessionId::decode(&id(1))?,
                world_id: WorldId::decode(&id(2))?,
                channel_id: ChannelId::decode(&id(3))?,
                runtime_actor: None,
                first_entry: FirstEntryOutcome::NotApplicable,
                controller: None,
                continuity: SessionContinuity {
                    selected_capabilities: SelectedCapabilities::select(
                        BUNDLE_WORLD_OFFERED_CAPABILITIES,
                        requested,
                    )
                    .ok_or("select raid query capabilities")?,
                    ..SessionContinuity::FRESH
                },
                item_fence: None,
            };
            let Some(Dispatch::Reply(CommandStatus::Rejected, bytes)) =
                route(&Owner, &admitted, command).await
            else {
                return Err("malformed raid query did not return Rejected".into());
            };
            assert_eq!(split_refusal_detail(&bytes), Ok((&[][..], expected)));
        }
        Ok(())
    }
}
