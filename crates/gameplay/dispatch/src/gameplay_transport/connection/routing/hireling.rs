use super::super::{AdmittedSession, FreshAdmissionAuthority};
use super::Dispatch;
use oteryn_protocol_oteryn::{
    ClientCommandView, CommandStatus,
    hireling::{self, Request},
};

pub(in super::super) async fn route<A: FreshAdmissionAuthority>(
    authority: &A,
    admitted: &AdmittedSession,
    command: ClientCommandView<'_>,
) -> Option<Dispatch> {
    let request = Request::decode(command.payload)?;
    let active = authority
        .hireling(*admitted, command.command_id, request)
        .await?;
    Some(Dispatch::Reply(
        CommandStatus::Accepted,
        hireling::encode_reply(active),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gameplay_transport::{
        actor_spell::tests::runtime_with_player,
        capabilities::{OfferedCapability, SelectedCapabilities},
        connection::{
            AdmissionRefusal, FirstEntryOutcome, FreshAdmissionAttempt, SessionContinuity,
        },
    };
    use oteryn_protocol_oteryn::hireling::{CAPABILITY_HIRELING_V1, COMMAND_TYPE_HIRELING};

    struct InactiveHireling;

    impl FreshAdmissionAuthority for InactiveHireling {
        async fn admit(
            &self,
            _: FreshAdmissionAttempt<'_>,
        ) -> Result<AdmittedSession, AdmissionRefusal> {
            Err(AdmissionRefusal::Unavailable)
        }

        async fn hireling(&self, _: AdmittedSession, _: u64, _: Request) -> Option<bool> {
            Some(false)
        }
    }

    #[tokio::test]
    async fn hireling_route_preserves_v1_inactive_envelope() -> Result<(), String>
    {
        let (runtime, actor, session) = runtime_with_player(31);
        let admitted = AdmittedSession {
            game_session_id: session,
            world_id: runtime.binding().world_id(),
            channel_id: runtime.binding().channel_id().ok_or("channel")?,
            runtime_actor: Some(actor),
            first_entry: FirstEntryOutcome::Positioned,
            controller: None,
            continuity: SessionContinuity {
                selected_capabilities: SelectedCapabilities::select(
                    &[OfferedCapability {
                        id: CAPABILITY_HIRELING_V1,
                        requires: &[],
                    }],
                    &[CAPABILITY_HIRELING_V1],
                )
                .ok_or("hireling capability")?,
                ..SessionContinuity::FRESH
            },
            item_fence: None,
        };
        for (request, expected) in [
            (Request::Query, CommandStatus::Accepted),
            (Request::Dismiss, CommandStatus::Accepted),
            (
                Request::Summon {
                    x: 7,
                    y: 9,
                    floor: 1,
                },
                CommandStatus::Accepted,
            ),
        ] {
            let command = ClientCommandView {
                command_id: 1,
                command_type: COMMAND_TYPE_HIRELING,
                payload: &request.encode(),
            };
            let Some(Dispatch::Reply(status, bytes)) =
                route(&InactiveHireling, &admitted, command).await
            else {
                return Err(format!("missing reply to {request:?}"));
            };
            assert_eq!(status, expected, "{request:?}");
            assert_eq!(bytes, [0]);
            let frame = oteryn_protocol_oteryn::encode_command_result(1, 1, 1, status, &bytes)
                .map_err(|error| format!("{error:?}"))?;
            assert_eq!(frame, [8, 8, 16, 1, 24, 1, 34, 7, 8, 1, 16, 1, 42, 1, 0]);
        }
        Ok(())
    }
}
