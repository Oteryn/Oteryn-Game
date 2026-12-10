//! The applicant panel browses, requests, and cancels against durable Team Finder membership.
use super::super::weather_wire_fixtures::fixture_access::with_client;
use super::{Harness, TestResult, cases::LISTING, debug, run_client};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_runtime::raw_feature::{self, FeatureCommand};
use oteryn_client_runtime::server_mechanic::ServerMechanicCommand;
use oteryn_client_ui::{team_finder_leader as leader, team_finder_members as panel};
use panel::{MemberStatus, TeamFinderResult};
use tokio::io::DuplexStream;

pub(super) type Client = oteryn_session::Session<DuplexStream>;

#[test]
fn team_browse_requests_and_cancels_with_duplicate_refusal_postgres() -> TestResult {
    run_client(|h, owner, sessions| Box::pin(exercise(h, owner, sessions)))
}

pub(super) fn character(admitted: AdmittedSession) -> TestResult<oteryn_session::CharacterId> {
    let id = admitted.item_fence.ok_or("Team Finder fence")?.character_id;
    oteryn_session::CharacterId::decode(id.as_bytes()).map_err(|error| debug(error).into())
}

pub(super) async fn send(
    client: &mut Client,
    command: Option<ServerMechanicCommand>,
) -> TestResult<oteryn_client_runtime::server_mechanic::ServerMechanicResponse> {
    let command = command.ok_or("Team Finder command")?;
    Ok(raw_feature::send(
        client,
        &FeatureCommand {
            capability: command.capability,
            kind: command.command_type,
            payload: command.payload,
        },
    )
    .await?)
}

pub(super) async fn advertise(client: &mut Client) -> TestResult {
    let mut state = leader::Panel {
        selected: true,
        ..Default::default()
    };
    let reply = send(client, leader::protocol::request(&mut state, Some(LISTING))).await?;
    leader::protocol::apply_result(&mut state, &reply);
    assert_eq!(state.confirmed, Some(LISTING));
    Ok(())
}

pub(super) async fn browse(
    client: &mut Client,
    state: &mut panel::Panel,
) -> TestResult<MemberStatus> {
    let reply = send(client, panel::query(state, false, false)).await?;
    assert!(panel::apply_result(state, &reply));
    let Some(TeamFinderResult::Browse {
        listings,
        next: None,
    }) = state.result.as_ref()
    else {
        return Err("Team Finder listings".into());
    };
    assert_eq!(listings.len(), 1);
    assert_eq!(listings[0].listing, LISTING);
    Ok(listings[0].status)
}

async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    [leader, member]: [AdmittedSession; 2],
) -> TestResult {
    with_client(
        owner,
        leader,
        character(leader)?,
        async |mut leader_client| {
            advertise(&mut leader_client).await?;
            with_client(owner, member, character(member)?, async |mut client| {
                let mut state = panel::Panel {
                    selected: true,
                    ..Default::default()
                };
                assert_eq!(browse(&mut client, &mut state).await?, MemberStatus::None);
                let reply = send(&mut client, panel::member(&mut state, false)).await?;
                panel::apply_result(&mut state, &reply);
                assert_eq!(
                    browse(&mut client, &mut state).await?,
                    MemberStatus::Pending
                );
                let reply = send(&mut client, panel::member(&mut state, false)).await?;
                panel::apply_result(&mut state, &reply);
                assert_eq!(state.feedback, "The server refused the request");
                let status: i16 = sqlx::query_scalar("SELECT status FROM game_team_finder_members")
                    .fetch_one(&h.pool)
                    .await?;
                assert_eq!(status, MemberStatus::Pending as i16);
                assert_eq!(
                    browse(&mut client, &mut state).await?,
                    MemberStatus::Pending
                );
                let reply = send(&mut client, panel::member(&mut state, true)).await?;
                panel::apply_result(&mut state, &reply);
                assert_eq!(browse(&mut client, &mut state).await?, MemberStatus::None);
                assert_eq!(h.count("game_team_finder_members").await?, 0);
                Ok(())
            })
            .await
        },
    )
    .await
}
