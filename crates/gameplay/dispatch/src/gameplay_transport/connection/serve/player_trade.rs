//! Both players receive their own trade projection on the visibility cadence.
use super::*;
use oteryn_protocol_oteryn::player_trade as wire;
pub(super) async fn refresh<S: AsyncRead + AsyncWrite + Unpin, A: FreshAdmissionAuthority>(
    stream: &mut S,
    authority: &A,
    session: &mut ServeState,
) -> Result<(), ServeEnd> {
    if !session
        .selected_capabilities
        .contains(wire::CAPABILITY_PLAYER_TRADE_V1)
    {
        return Ok(());
    }
    let Some((revision, state, inventory)) = authority
        .player_trade_observation(session.admitted.game_session_id)
        .await
    else {
        return Ok(());
    };
    let base = session.admitted.continuity.player_trade_revision;
    if revision < base {
        return Err(command::disconnected(
            "player_trade.refresh.revision_regression",
            "stale",
        ));
    }
    if revision > base {
        let payload = wire::encode_state_negotiated(
            &state,
            session
                .selected_capabilities
                .contains(oteryn_protocol_oteryn::trade_details::CAPABILITY_TRADE_DETAILS_V1),
            session
                .selected_capabilities
                .contains(wire::CAPABILITY_PLAYER_TRADE_ARTWORK_V1),
        )
        .map_err(|error| {
            command::disconnected(
                "player_trade.refresh.encode_payload",
                format_args!("{error:?}"),
            )
        })?;
        let sequence = session
            .sequence
            .checked_add(1)
            .ok_or_else(|| command::disconnected("player_trade.refresh.sequence", "none"))?;
        let frame = oteryn_protocol_oteryn::encode_state_delta(
            session.generation,
            sequence,
            wire::STATE_DOMAIN_PLAYER_TRADE,
            base,
            revision,
            1,
            &payload,
        )
        .map_err(|error| {
            command::disconnected(
                "player_trade.refresh.encode_delta",
                format_args!("{error:?}"),
            )
        })?;
        write_frame(stream, &frame).await.map_err(|error| {
            command::disconnected(
                "player_trade.refresh.write_delta",
                format_args!("{:?}", error.kind()),
            )
        })?;
        session.sequence = sequence;
        session.admitted.continuity.server_sequence = sequence;
        session.admitted.continuity.player_trade_revision = revision;
    }
    if inventory {
        session.inventory_capacity_refresh_at = None;
        let view = session
            .item_view
            .as_mut()
            .ok_or_else(|| command::disconnected("player_trade.refresh.item_view", "none"))?;
        let Some(deltas) = authority
            .player_trade_inventory(session.admitted, view, session.container_views.as_mut())
            .await
        else {
            // Do not acknowledge delivery: the visibility cadence retries this inventory.
            return Ok(());
        };
        session.admitted.continuity.item_view = view.continuity();
        for delta in deltas {
            let (sequence, frame) = item_view_delta(session.generation, session.sequence, &delta)
                .ok_or_else(|| {
                command::disconnected("player_trade.refresh.item_delta", "none")
            })?;
            write_frame(stream, &frame).await.map_err(|error| {
                command::disconnected(
                    "player_trade.refresh.write_item_delta",
                    format_args!("{:?}", error.kind()),
                )
            })?;
            session.sequence = sequence;
            session.admitted.continuity.server_sequence = sequence;
        }
    }
    // This runs at every visibility cadence, mostly with nothing new to wait for.
    if revision > base || inventory {
        delivered(stream).await.map_err(|error| {
            command::disconnected(
                "player_trade.refresh.flush",
                format_args!("{:?}", error.kind()),
            )
        })?;
    }
    authority.player_trade_delivered(session.admitted.game_session_id, revision);
    Ok(())
}
