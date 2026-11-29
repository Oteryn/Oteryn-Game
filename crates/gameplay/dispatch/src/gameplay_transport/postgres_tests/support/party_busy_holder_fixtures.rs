// MP01 fixture: named visibility and party invites when the shared holder is busy.
use crate::bestiary_postgres_harness::{Harness, TestResult, debug};
use crate::gameplay_transport::{
    ComposedFreshAdmission,
    connection::{AdmissionRefusal, AdmittedSession, FreshAdmissionAuthority},
    party_command::SessionPartyView,
};
use oteryn_protocol_oteryn::{party::*, world_spatial_entities::EntityRef};
use std::{future::Future, task::Poll};

pub(super) async fn check(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut [AdmittedSession],
    targets: &[EntityRef],
    h: &Harness,
) -> TestResult {
    let observer = admitted[0].runtime_actor.ok_or("party observer")?;
    let held = owner.root.try_issue_semantic_pass()?;
    let projection = owner.observe_named_visible_entities_result(observer).await;
    assert!(
        matches!(projection, Err(AdmissionRefusal::Unavailable)),
        "named visibility erased the current holder contention: {projection:?}"
    );
    drop(held);
    let caught_up = owner
        .observe_named_visible_entities_result(observer)
        .await
        .map_err(debug)?;
    assert!(
        caught_up.entities.iter().any(|entity| {
            entity.identity == targets[1].identity
                && entity.generation == targets[1].generation
                && entity.display_name.is_some()
        }),
        "the next projection must publish the already-admitted peer's name"
    );

    let mut view = SessionPartyView::default();
    let payload = encode_party_intent(PartyIntent::Invite(targets[1])).map_err(debug)?;
    let held = owner.root.try_issue_semantic_pass()?;
    let mut invite = std::pin::pin!(owner.party_wire_command(
        admitted[0],
        700,
        COMMAND_TYPE_PARTY_INTENT,
        &payload,
        &mut view
    ));
    let first = std::future::poll_fn(|cx| Poll::Ready(invite.as_mut().poll(cx))).await;
    match first {
        Poll::Ready(reply) => {
            let result = decode_party_result(&reply.ok_or("invite reply")?).map_err(debug)?;
            return Err(format!("busy holder was not retried: {:?}", result.disposition).into());
        }
        Poll::Pending => drop(held),
    }
    let reply = tokio::time::timeout(std::time::Duration::from_secs(2), invite)
        .await?
        .ok_or("invite reply")?;
    assert_eq!(
        decode_party_result(&reply).map_err(debug)?.disposition,
        PartyDisposition::Ok
    );
    let result = super::party_membership_fixtures::roundtrip(
        owner,
        &mut admitted[1],
        &[
            super::party_membership_fixtures::Step::Query,
            super::party_membership_fixtures::Step::Accept,
        ],
    )
    .await?;
    assert_eq!(result[0].invitations.len(), 1);
    assert_eq!(result[1].disposition, PartyDisposition::Ok);
    let members: i64 = sqlx::query_scalar("SELECT count(*) FROM game_party_members")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(members, 2);
    Ok(())
}

pub(super) async fn check_retry(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    players: &mut [AdmittedSession],
    target: EntityRef,
    h: &Harness,
    case: super::party_membership_fixtures::BusyCase,
) -> TestResult {
    use super::party_membership_fixtures::{BusyCase, Step, roundtrip_with_policy};
    use crate::gameplay_transport::{
        capabilities::SelectedCapabilities, connection::IDLE_LIVENESS,
    };
    use std::time::Duration;
    use tokio::time::timeout;

    let (leader, peers) = players.split_at_mut(1);
    let (leader, peer) = (&mut leader[0], &mut peers[0]);
    let mut leader_view = SessionPartyView::default();
    let invite = encode_party_intent(PartyIntent::Invite(target)).map_err(debug)?;
    if case == BusyCase::Invite {
        // The return occurs inside the one-second holder window, but after the
        // last full 200 ms backoff would fit. Use real time for PostgreSQL.
        let held = h.root.try_acquire_ready()?;
        let command = owner.party_wire_command(
            *leader,
            5,
            COMMAND_TYPE_PARTY_INTENT,
            &invite,
            &mut leader_view,
        );
        let mut command = std::pin::pin!(command);
        tokio::time::pause();
        let early = timeout(Duration::from_millis(900), &mut command).await;
        tokio::time::resume();
        release(held).await?;
        if let Ok(reply) = early {
            let reply = decode_party_result(&reply.ok_or("invite reply")?).map_err(debug)?;
            return Err(
                format!("invite ended before holder return: {:?}", reply.disposition).into(),
            );
        }
        let reply = timeout(Duration::from_secs(2), command)
            .await?
            .ok_or("invite reply")?;
        assert_eq!(
            decode_party_result(&reply).map_err(debug)?.disposition,
            PartyDisposition::Ok
        );
        return Ok(());
    }

    let reply = owner
        .party_wire_command(
            *leader,
            5,
            COMMAND_TYPE_PARTY_INTENT,
            &invite,
            &mut leader_view,
        )
        .await
        .ok_or("invite reply")?;
    assert_eq!(
        decode_party_result(&reply).map_err(debug)?.disposition,
        PartyDisposition::Ok
    );
    let mut peer_view = SessionPartyView::default();
    let reply = owner
        .party_wire_command(*peer, 5, COMMAND_TYPE_PARTY_QUERY, &[], &mut peer_view)
        .await
        .ok_or("invitation query reply")?;
    let invitations = decode_party_result(&reply).map_err(debug)?.invitations;
    assert_eq!(invitations.len(), 1);
    let accept = encode_party_intent(PartyIntent::Accept(invitations[0].handle)).map_err(debug)?;
    {
        let held = h.root.try_acquire_ready()?;
        let command =
            owner.party_wire_command(*peer, 6, COMMAND_TYPE_PARTY_INTENT, &accept, &mut peer_view);
        let mut command = std::pin::pin!(command);
        let first = std::future::poll_fn(|cx| Poll::Ready(command.as_mut().poll(cx))).await;
        release(held).await?;
        assert!(first.is_pending(), "accept must retry holder contention");
        let reply = timeout(Duration::from_secs(2), command)
            .await?
            .ok_or("accept reply")?;
        assert_eq!(
            decode_party_result(&reply).map_err(debug)?.disposition,
            PartyDisposition::Ok
        );
    }

    let queued: i64 = sqlx::query_scalar("SELECT count(*) FROM game_party_membership_notices")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(queued, 2, "join must queue for both active sessions");
    for member in [&mut *leader, &mut *peer] {
        member.continuity.selected_capabilities = SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[6, 21, 42, 92, CAPABILITY_PARTY_MEMBERSHIP_NOTICES_V1],
        )
        .filter(|selected| selected.contains(CAPABILITY_PARTY_MEMBERSHIP_NOTICES_V1))
        .ok_or("membership notices selected")?;
    }
    let steps = [Step::Notice(PartyMembershipChange::Joined), Step::Query];
    let (leader_result, peer_result) = timeout(Duration::from_secs(3), async {
        // The two serving connections have independent holder queue identities.
        tokio::join!(
            crate::durability::DurabilityRoot::with_holder_owner(roundtrip_with_policy(
                owner,
                leader,
                &steps,
                IDLE_LIVENESS
            ),),
            crate::durability::DurabilityRoot::with_holder_owner(roundtrip_with_policy(
                owner,
                peer,
                &steps,
                IDLE_LIVENESS
            ),),
        )
    })
    .await
    .map_err(|_| "Joined did not reach both peers before the first liveness probe")?;
    for roster in [leader_result?, peer_result?] {
        assert_eq!(roster[0].disposition, PartyDisposition::Ok);
        assert_eq!(roster[0].members.len(), 2);
    }
    Ok(())
}

async fn release(mut held: sqlx::pool::PoolConnection<sqlx::Postgres>) -> TestResult {
    let disposition = held
        .return_to_pool_observed_until(
            std::time::Instant::now() + crate::durability::DB_PASS_DEADLINE,
        )
        .await;
    assert_eq!(
        disposition,
        sqlx::pool::PoolConnectionReturnDisposition::ReturnedToIdle
    );
    Ok(())
}
