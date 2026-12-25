//! IDLEKICK uses the ordinary logout owner and its existing terminal reconciliation.
use super::*;
use oteryn_protocol_oteryn::tutorial_notices::TutorialNotice;
use std::time::Duration;

// canary:src/creatures/players/player.cpp:8644; Global timing: tibia-manual/interface.md:235.
const WARNING: &str = "There was no variation in your behaviour for 15 minutes. You will be disconnected in one minute if there is no change in your actions until then.";

pub(super) async fn tick<S, A>(
    stream: &mut S,
    authority: &A,
    session: &mut ServeState,
    deadline: tokio::time::Instant,
    probe_due: &mut bool,
) -> Result<(), ServeEnd>
where
    S: AsyncRead + AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
{
    let admitted = session.admitted;
    let exemptions = inbound::wait_with_probes(
        stream,
        session,
        probe_due,
        tokio::time::timeout_at(deadline, authority.gameplay_idle_exemptions(admitted)),
    )
    .await?;
    let Ok(Some((training, no_logout))) = exemptions else {
        // Like other periodic observations, unavailable facts defer this pass.
        // Never authorize removal or refresh the idle clock without exemption facts.
        return Ok(());
    };
    let now = authority.gameplay_idle_now();
    let policy = authority.gameplay_idle_policy();
    session
        .admitted
        .continuity
        .gameplay_idle
        .training(now, training);
    authority.observe_gameplay_idle(session.admitted);
    // NOLOGOUT suppresses the warning/removal check, as in both pinned donors, but
    // does not refresh the clock. Leaving the tile re-evaluates the retained deadline.
    if training || no_logout {
        return Ok(());
    }
    if session
        .admitted
        .continuity
        .gameplay_idle
        .warning_due(now, policy)
    {
        // Reuse the negotiated status-text channel; no new unsolicited wire message.
        // Operator overrides must not advertise the default fifteen/one-minute timing.
        let warning = if policy == GameplayIdlePolicy::default() {
            WARNING
        } else {
            "You have been inactive. You will be disconnected soon unless you perform a gameplay action."
        };
        tokio::time::timeout_at(
            deadline,
            tutorial_notices_transport::emit_notice(
                stream,
                &mut session.admitted,
                &mut session.sequence,
                &TutorialNotice::StatusText(warning.into()),
            ),
        )
        .await
        .ok()
        .flatten()
        .ok_or_else(|| command::disconnected("idle.tick.emit_notice", "none"))?;
    }
    if session.admitted.continuity.gameplay_idle.elapsed(now)
        >= Duration::from_millis(policy.removal_after_ms)
    {
        // The warning above may have advanced the session continuity.
        let admitted = session.admitted;
        let logout = tokio::time::timeout_at(deadline, async {
            let Some(_input) = authority.enter_input(admitted.game_session_id).await else {
                return LogoutReply::Result(LogoutResult::Busy);
            };
            authority.logout_idle(admitted).await
        })
        .await
        .map_err(|_| ServeEnd::Disconnected)?;
        match logout {
            LogoutReply::Result(LogoutResult::Accepted) => return Err(ServeEnd::LoggedOut),
            // Keep the expired timer armed. A NOLOGOUT tile, fight lock or busy release is
            // retried at the next cadence, without repeating the warning.
            LogoutReply::NoLogout
            | LogoutReply::Result(LogoutResult::InFight { .. } | LogoutResult::Busy) => {}
            LogoutReply::Unknown => {
                return Err(command::disconnected("idle.tick.logout_unknown", "unknown"));
            }
        }
    }
    Ok(())
}
