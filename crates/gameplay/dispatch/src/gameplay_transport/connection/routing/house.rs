//! House command body; predicate and connection control flow stay in `connection.rs`.

use super::super::super as transport;
use super::super::{AdmittedSession, ExactActorRef, FreshAdmissionAuthority, UseCommand};
use super::Dispatch;
use oteryn_protocol_oteryn::{ClientCommandView, refusal_detail::RefusalDetail};

pub(in super::super) async fn route<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    admitted: &AdmittedSession,
    command: ClientCommandView<'_>,
) -> Dispatch {
    use oteryn_protocol_oteryn::house as wire;
    let selected = admitted.continuity.selected_capabilities.as_slice();
    let include_kind = selected.contains(&wire::CAPABILITY_GUILDHALL_V1);
    let use_command = UseCommand {
        game_session_id: admitted.game_session_id,
        command_id: command.command_id,
        item_fence: admitted.item_fence,
    };
    if command.command_type == wire::COMMAND_TYPE_HOUSE_QUERY {
        return Dispatch::House(
            transport::house_query::dispatch(
                authority,
                actor,
                use_command,
                command.payload,
                include_kind,
                false,
                selected.contains(&wire::CAPABILITY_HOUSE_GUILD_ACL_SNAPSHOT_V1),
            )
            .await,
        );
    }
    let include_guild_acl = selected.contains(&wire::CAPABILITY_HOUSE_GUILD_ACL_V1);
    if !include_kind
        && wire::decode_house_intent_selected(command.payload, include_guild_acl).is_ok_and(
            |intent| {
                transport::house_query::source_house_kind(&intent.house)
                    == Some(transport::house_query::CatalogueKind::Guildhall)
            },
        )
    {
        return Dispatch::House(Some(transport::house_intent::rejected(
            selected,
            RefusalDetail::AccessDenied,
        )));
    }
    if command.command_type == wire::COMMAND_TYPE_HOUSE_INTENT
        && super::receipt::remember_house_guild_command(authority, admitted, command).is_none()
    {
        return Dispatch::House(None);
    }
    Dispatch::House(
        transport::house_intent::dispatch(
            authority,
            actor,
            use_command,
            command.payload,
            selected,
        )
        .await,
    )
}

pub(in super::super) async fn auction_list<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    admitted: &AdmittedSession,
    command: ClientCommandView<'_>,
) -> Dispatch {
    use oteryn_protocol_oteryn::house as wire;
    Dispatch::House(
        transport::house_query::dispatch(
            authority,
            actor,
            UseCommand {
                game_session_id: admitted.game_session_id,
                command_id: command.command_id,
                item_fence: admitted.item_fence,
            },
            command.payload,
            admitted
                .continuity
                .selected_capabilities
                .contains(wire::CAPABILITY_GUILDHALL_V1),
            true,
            false,
        )
        .await,
    )
}

pub(in super::super) async fn guild_acl<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    admitted: &AdmittedSession,
    command: ClientCommandView<'_>,
) -> Dispatch {
    use oteryn_protocol_oteryn::house as wire;
    let selected = admitted.continuity.selected_capabilities.as_slice();
    let rejected =
        |reason| Dispatch::House(Some(transport::house_intent::rejected(selected, reason)));
    let Ok(intent) = wire::decode_house_guild_acl(command.payload) else {
        return rejected(RefusalDetail::InvalidRequest);
    };
    if !admitted
        .continuity
        .selected_capabilities
        .contains(wire::CAPABILITY_GUILDHALL_V1)
        && transport::house_query::source_house_kind(&intent.house)
            == Some(transport::house_query::CatalogueKind::Guildhall)
    {
        return rejected(RefusalDetail::AccessDenied);
    }
    if super::receipt::remember_house_guild_command(authority, admitted, command).is_none() {
        return Dispatch::House(None);
    }
    Dispatch::House(
        authority
            .house_intent(
                actor,
                UseCommand {
                    game_session_id: admitted.game_session_id,
                    command_id: command.command_id,
                    item_fence: admitted.item_fence,
                },
                intent,
                selected,
            )
            .await,
    )
}
