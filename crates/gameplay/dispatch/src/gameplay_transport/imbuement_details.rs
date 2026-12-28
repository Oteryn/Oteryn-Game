//! Material projection from the same admitted item window as IMBUE_V1.
use super::connection::AdmittedSession;
pub(super) use oteryn_gameplay_dispatch_progression::gameplay_transport::imbuement_details::offered;
use oteryn_gameplay_dispatch_progression::gameplay_transport::imbuement_details::project;
use oteryn_protocol_oteryn::{imbuement, imbuement_details as wire};

pub(super) async fn query<A: super::task_board::host::FreshAdmissionAuthority>(
    authority: &A,
    admitted: &super::task_board::host::AdmittedSession,
    command: oteryn_protocol_oteryn::ClientCommandView<'_>,
    item_view: Option<&super::task_board::host::SessionItemView>,
) -> super::imbuement::ImbuementReply {
    use super::imbuement::ImbuementReply as Outcome;
    let selected = admitted.continuity.selected_capabilities;
    let affordability = command.command_type == wire::COMMAND_TYPE_IMBUEMENT_AFFORDABILITY;
    if !admitted
            .continuity
            .selected_capabilities
            .contains(wire::CAPABILITY_IMBUEMENT_DETAILS_V1)
        || (affordability && !admitted.continuity.selected_capabilities.contains(wire::CAPABILITY_IMBUEMENT_AFFORDABILITY_V1))
        || (!affordability && command.command_type != wire::COMMAND_TYPE_IMBUEMENT_DETAILS)
    {
        return Outcome::Rejected;
    }
    let Ok(item) = wire::decode_query(command.payload) else {
        return Outcome::Rejected;
    };
    let Ok(payload) = imbuement::encode_imbuement_request(&imbuement::ImbuementRequest {
        item,
        action: imbuement::ImbuementAction::Query,
    }) else {
        return Outcome::Rejected;
    };
    match authority
        .imbuement_command(
            *admitted,
            command.command_id,
            imbuement::COMMAND_TYPE_IMBUEMENT,
            &payload,
            item_view,
        )
        .await
    {
        Outcome::Payload(bytes) => {
            let decoded = if selected.contains(imbuement::CAPABILITY_IMBUEMENT_SUCCESS_CHANCE_V1) {
                imbuement::decode_imbuement_reply_with_success(&bytes).map(|(reply, _)| reply)
            } else {
                imbuement::decode_imbuement_reply(&bytes)
            };
            let Ok(reply) = decoded else {
                return Outcome::Unavailable;
            };
            let Some(window) = reply.window else {
                return Outcome::Rejected;
            };
            let Some(reply) = project(item, &window) else {
                return Outcome::Unavailable;
            };
            let encoded = if affordability {
                let Some(spendable_gold) = authority.imbuement_funds(*admitted).await else {
                    return Outcome::Rejected;
                };
                wire::AffordabilityReply::from_funds(reply, spendable_gold).encode()
            } else {
                wire::encode_reply(&reply)
            };
            encoded.map_or(Outcome::Unavailable, Outcome::Payload)
        }
        other => other,
    }
}

impl super::ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn observe_imbuement_funds(&self, admitted: AdmittedSession) -> Option<u64> {
        self.progression().observe_imbuement_funds(admitted).await
    }
}

macro_rules! authority_methods {
    () => {
        fn imbuement_details_available(&self) -> bool {
            false
        }
        fn imbuement_funds(
            &self,
            _admitted: $crate::gameplay_transport::AdmittedSession,
        ) -> impl std::future::Future<Output = Option<u64>> {
            async { None }
        }
    };
}
pub(super) use authority_methods;

macro_rules! composed_methods {
    () => {
        async fn imbuement_funds(
            &self,
            admitted: $crate::gameplay_transport::AdmittedSession,
        ) -> Option<u64> {
            self.observe_imbuement_funds(admitted).await
        }

        fn imbuement_details_available(&self) -> bool {
            self.active_generation
                .and_then(|active| active.native_gameplay())
                .is_some()
        }
    };
}
pub(super) use composed_methods;
