use super::*;
use std::time::Duration;

pub(super) fn interval() -> tokio::time::Interval {
    const PERIOD: Duration = Duration::from_secs(1);
    let mut timer = tokio::time::interval_at(tokio::time::Instant::now() + PERIOD, PERIOD);
    timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    timer
}

pub(super) async fn refresh<S: AsyncWrite + Unpin, A: FreshAdmissionAuthority>(
    stream: &mut S,
    authority: &A,
    session: &mut ServeState,
) -> Result<(), ServeEnd> {
    use oteryn_protocol_oteryn::party::{
        DELTA_TYPE_PARTY_MEMBERSHIP_NOTICE_V1, PartyMembershipNotice,
        encode_party_membership_notice,
    };
    // Let the bounded durability pass settle its DELETE before timing the wire write.
    let notices = authority
        .take_party_membership_notices(session.admitted)
        .await;
    let write = async {
        for notice in notices {
            let Some(member_handle) = crate::gameplay_transport::party_command::party_member_handle(
                session.admitted,
                notice.character,
            ) else {
                continue;
            };
            let payload = encode_party_membership_notice(PartyMembershipNotice {
                member_handle,
                change: notice.change,
            })
            .ok()?;
            zones_nologout_transport::emit_delta(
                stream,
                &mut session.admitted,
                &mut session.sequence,
                DELTA_TYPE_PARTY_MEMBERSHIP_NOTICE_V1,
                &payload,
            )
            .await?;
        }
        Some(())
    };
    match tokio::time::timeout(session.policy.interval, write).await {
        Ok(Some(())) => Ok(()),
        Ok(None) => Err(ServeEnd::Disconnected),
        Err(_) => Err(ServeEnd::ControlLost("party_notice_write_timeout")),
    }
}
