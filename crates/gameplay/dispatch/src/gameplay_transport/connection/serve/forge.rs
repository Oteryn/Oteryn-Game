//! Refresh the existing inventory and container views after a Forge or imbuement item mutation.
use super::*;

pub(super) fn changes_inventory(command: oteryn_protocol_oteryn::ClientCommandView<'_>) -> bool {
    command.command_type == oteryn_protocol_oteryn::item_forge::COMMAND_TYPE_ITEM_FORGE
        && oteryn_protocol_oteryn::item_forge::Request::decode(command.payload)
            .is_some_and(|request| request.operation.changes_inventory())
}

/// Whether an imbuement command placed or cleared one. Only an answered query carries a window.
pub(super) fn imbuement_committed(
    command: oteryn_protocol_oteryn::ClientCommandView<'_>,
    payload: &[u8],
) -> bool {
    use oteryn_protocol_oteryn::imbuement as wire;
    command.command_type == wire::COMMAND_TYPE_IMBUEMENT
        && wire::decode_imbuement_reply(payload)
            .is_ok_and(|reply| reply.result == wire::ImbuementResult::Ok && reply.window.is_none())
}

pub(super) async fn refresh<S, A>(
    stream: &mut S,
    authority: &A,
    session: &mut ServeState,
) -> Result<(), ServeEnd>
where
    S: AsyncRead + AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
{
    let Some(view) = session.item_view.as_mut() else {
        return Err(command::disconnected("forge.refresh.item_view", "none"));
    };
    item_use_view_refresh::refresh(
        stream,
        authority,
        session.actor,
        &mut session.admitted,
        view,
        session.container_views.as_mut(),
        &mut session.sequence,
    )
    .await
    .ok_or_else(|| command::disconnected("forge.refresh.inventory_refresh", "none"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use oteryn_protocol_oteryn::{ClientCommandView, imbuement as wire};

    #[test]
    fn only_a_placed_or_cleared_imbuement_changes_the_inventory()
    -> Result<(), Box<dyn std::error::Error>> {
        let command = |command_type| ClientCommandView {
            command_id: 1,
            command_type,
            payload: &[],
        };
        let imbuement = command(wire::COMMAND_TYPE_IMBUEMENT);
        let encode = |result, window| {
            wire::encode_imbuement_reply(&wire::ImbuementReply { result, window })
                .map_err(|error| format!("{error:?}"))
        };
        let committed = encode(wire::ImbuementResult::Ok, None)?;
        assert!(imbuement_committed(imbuement, &committed));
        assert!(!imbuement_committed(command(0), &committed));
        assert!(!imbuement_committed(
            imbuement,
            &encode(wire::ImbuementResult::MaterialsMissing, None)?
        ));
        let window = wire::ImbuementWindow {
            slot_count: 1,
            applied: Vec::new(),
            offers: Vec::new(),
            clear_gold: 0,
        };
        assert!(!imbuement_committed(
            imbuement,
            &encode(wire::ImbuementResult::Ok, Some(window))?
        ));
        Ok(())
    }
}
