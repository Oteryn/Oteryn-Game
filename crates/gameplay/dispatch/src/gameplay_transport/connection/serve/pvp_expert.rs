use super::*;
use oteryn_protocol_oteryn::pvp_expert::{
    STATE_DOMAIN_EXPERT_FIGHT_MODES, encode_expert_fight_modes,
};

/// How long a refresh waits for the lane and the holder. A read that has started is finished.
const HOLDER_WAIT: std::time::Duration = std::time::Duration::from_millis(25);

/// Sends the expert modes when they changed. `set` follows an accepted expert command, whose
/// modes were checked against the World and the skull just now and need no second read. A read
/// that finds no free holder stays due, so the next combat tick repeats it.
pub(super) async fn refresh<S, A>(
    stream: &mut S,
    authority: &A,
    session: &mut ServeState,
    set: bool,
) -> Result<(), ServeEnd>
where
    S: AsyncRead + AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
{
    if !session
        .admitted
        .continuity
        .selected_capabilities
        .domain_selected(STATE_DOMAIN_EXPERT_FIGHT_MODES)
    {
        return Ok(());
    }
    let game_session_id = session.admitted.game_session_id;
    let held = authority
        .held_expert_modes(session.actor, game_session_id)
        .await;
    let now = tokio::time::Instant::now();
    let state = match held {
        Some(state) if set => state,
        _ if !session
            .admitted
            .continuity
            .combat
            .expert_read_due(held, now) =>
        {
            return Ok(());
        }
        _ => {
            // The result is already out, so a busy holder must not park its command.
            let (state, _) = crate::gameplay_transport::observe_parking(
                crate::durability::with_holder_deadline(
                    now + HOLDER_WAIT,
                    authority.observe_expert_modes(session.actor, game_session_id),
                ),
            )
            .await;
            let Some(state) = state else {
                return Ok(());
            };
            state
        }
    };
    let combat = &mut session.admitted.continuity.combat;
    combat.expert_read(state, now);
    if combat.expert_sent == Some(state) {
        return Ok(());
    }
    let from = combat.expert_revision;
    let to = from
        .checked_add(1)
        .ok_or_else(|| command::disconnected("pvp_expert.refresh.revision", "none"))?;
    let sequence = session
        .sequence
        .checked_add(1)
        .ok_or_else(|| command::disconnected("pvp_expert.refresh.sequence", "none"))?;
    let frame = oteryn_protocol_oteryn::encode_state_delta(
        session.generation,
        sequence,
        STATE_DOMAIN_EXPERT_FIGHT_MODES,
        from,
        to,
        1,
        &encode_expert_fight_modes(&state),
    )
    .map_err(|error| {
        command::disconnected("pvp_expert.refresh.encode_delta", format_args!("{error:?}"))
    })?;
    combat.expert_revision = to;
    combat.expert_sent = Some(state);
    session.sequence = sequence;
    session.admitted.continuity.server_sequence = sequence;
    write_frame(stream, &frame).await.map_err(|error| {
        command::disconnected(
            "pvp_expert.refresh.write_delta",
            format_args!("{:?}", error.kind()),
        )
    })
}
