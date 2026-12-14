use super::*;
use oteryn_protocol_oteryn::pvp_expert::{
    STATE_DOMAIN_EXPERT_FIGHT_MODES, encode_expert_fight_modes,
};

pub(super) async fn refresh<S, A>(
    stream: &mut S,
    authority: &A,
    session: &mut ServeState,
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
    // Combat already ran. An optional refresh gets no retry turn on this cadence.
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_millis(25);
    let observation =
        authority.observe_expert_modes(session.actor, session.admitted.game_session_id);
    let Ok(Some(state)) = tokio::time::timeout_at(deadline, observation).await else {
        return Ok(());
    };
    let combat = &mut session.admitted.continuity.combat;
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
