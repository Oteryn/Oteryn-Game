//! STORE_V1 catalogue page 183 and purchase 185; connection dispatch enforces capability 154.
use super::super::{AdmittedSession, FreshAdmissionAuthority};
use super::{DecidedRoute as _, Dispatch};
use oteryn_protocol_oteryn::{ClientCommandView, CommandStatus, store as wire};

pub(in super::super) fn handles_command(command_type: u32) -> bool {
    matches!(
        command_type,
        wire::COMMAND_TYPE_STORE_CATALOGUE_PAGE
            | wire::COMMAND_TYPE_STORE_HISTORY_PAGE
            | wire::COMMAND_TYPE_STORE_PURCHASE_HISTORY_PAGE
            | wire::COMMAND_TYPE_STORE_PURCHASE
            | wire::COMMAND_TYPE_STORE_INBOX_CLAIM
            | wire::COMMAND_TYPE_NAME_INPUT
            | wire::browse::COMMAND_TYPE
            | wire::browse::COMMAND_TYPE_RECENT
            | wire::browse::COMMAND_TYPE_BANNERS
            | wire::cosmetic_tokens::BALANCE
            | wire::cosmetic_tokens::PURCHASE
    )
}

pub(in super::super) async fn route<A: FreshAdmissionAuthority>(
    authority: &A,
    admitted: &AdmittedSession,
    command: ClientCommandView<'_>,
) -> Dispatch {
    let outcome = authority
        .store_command_receipt(
            *admitted,
            command.command_id,
            command.command_type,
            command.payload.to_vec(),
        )
        .await;
    outcome
        .map(|(status, payload)| Dispatch::Reply(status, payload))
        .route_if_not_issued(&mut crate::gameplay_transport::WriteState::not_issued())
        .unwrap_or(Dispatch::Reply(CommandStatus::Rejected, Vec::new()))
}

pub(in super::super) fn is_committed_claim(
    command_type: u32,
    status: CommandStatus,
    payload: &[u8],
) -> bool {
    command_type == wire::COMMAND_TYPE_STORE_INBOX_CLAIM
        && status == CommandStatus::Accepted
        && wire::decode_claim_receipt(payload)
            .is_ok_and(|receipt| receipt.result == wire::StoreClaimCode::Committed)
}

pub(in super::super) fn committed_character_service(
    command: ClientCommandView<'_>,
    status: CommandStatus,
    payload: &[u8],
) -> Option<&'static str> {
    if command.command_type != wire::COMMAND_TYPE_STORE_PURCHASE
        || status != CommandStatus::Accepted
        || wire::decode_purchase_result(payload).ok()?.code != wire::StorePurchaseCode::Accepted
    {
        return None;
    }
    match wire::decode_purchase_request(command.payload)
        .ok()?
        .offer_key
        .as_str()
    {
        wire::CHARACTER_NAME_CHANGE_OFFER => Some(wire::CHARACTER_NAME_CHANGE_OFFER),
        crate::durability::store::CHARACTER_SEX_CHANGE_OFFER => {
            Some(crate::durability::store::CHARACTER_SEX_CHANGE_OFFER)
        }
        _ => None,
    }
}
