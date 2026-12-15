use super::super::{AdmittedSession, FreshAdmissionAuthority};
use super::Dispatch;
use oteryn_protocol_oteryn::analyser::CAPABILITY_ANALYSER_V1;
use oteryn_protocol_oteryn::analyser_catalogue::{
    CAPABILITY_ANALYSER_NPC_PRICES_V1, COMMAND_TYPE_ANALYSER_NPC_PRICES, decode_npc_price_request,
    decode_request,
};
use oteryn_protocol_oteryn::refusal_detail::{RefusalDetail, append_command_refusal_detail};

pub(in super::super) async fn route<A: FreshAdmissionAuthority>(
    authority: &A,
    admitted: &AdmittedSession,
    command: oteryn_protocol_oteryn::ClientCommandView<'_>,
) -> Dispatch {
    let npc_prices = command.command_type == COMMAND_TYPE_ANALYSER_NPC_PRICES;
    if npc_prices
        && !admitted
            .continuity
            .selected_capabilities
            .contains(CAPABILITY_ANALYSER_NPC_PRICES_V1)
    {
        return Dispatch::Reply(crate::foundation::CommandStatus::Rejected, Vec::new());
    }
    if !admitted
        .continuity
        .selected_capabilities
        .contains(CAPABILITY_ANALYSER_V1)
    {
        return Dispatch::Reply(crate::foundation::CommandStatus::Rejected, Vec::new());
    }
    let request = if npc_prices {
        decode_npc_price_request(command.payload)
    } else {
        decode_request(command.payload).map(|ids| (ids, false))
    };
    let Ok((ids, npc_sell_price)) = request else {
        return refuse(admitted, RefusalDetail::InvalidRequest);
    };
    let reply = if npc_prices {
        authority
            .analyser_npc_prices_query(*admitted, &ids, npc_sell_price)
            .await
    } else {
        authority.analyser_catalogue_query(*admitted, &ids).await
    };
    match reply {
        Ok(payload) => Dispatch::Reply(crate::foundation::CommandStatus::Accepted, payload),
        Err(reason) => refuse(admitted, reason),
    }
}

fn refuse(admitted: &AdmittedSession, reason: RefusalDetail) -> Dispatch {
    let mut payload = Vec::new();
    append_command_refusal_detail(
        &mut payload,
        admitted.continuity.selected_capabilities.as_slice(),
        reason,
    );
    Dispatch::Reply(crate::foundation::CommandStatus::Rejected, payload)
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "analyser_catalogue/tests.rs"]
mod tests;
