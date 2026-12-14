//! The applicant panel browses, requests, and cancels against durable Team Finder membership.
use super::super::weather_wire_fixtures::fixture_access::with_client;
use super::{Harness, TestResult, cases::LISTING, debug, run_client};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_runtime::raw_feature::{self, CommandStatus, FeatureCommand};
use oteryn_client_runtime::server_mechanic::ServerMechanicCommand;
use oteryn_client_ui::{team_finder as panel, team_finder_leader as leader};
use panel::{MemberStatus, TeamFinderResult};
use tokio::io::DuplexStream;

pub(super) type Client = oteryn_session::Session<DuplexStream>;

#[test]
fn team_browse_requests_and_cancels_with_duplicate_refusal_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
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

async fn refuse_second_request(
    client: &mut Client,
    state: &mut panel::Panel,
    other_client: &mut Client,
) -> TestResult {
    let other_listing = leader::LeaderListing {
        target: leader::TeamTarget::Quest(7),
        ..LISTING
    };
    let mut other_panel = leader::Panel {
        selected: true,
        ..Default::default()
    };
    let reply = send(
        other_client,
        leader::protocol::request(&mut other_panel, Some(other_listing)),
    )
    .await?;
    leader::protocol::apply_result(&mut other_panel, &reply);
    assert_eq!(other_panel.confirmed, Some(other_listing));

    let reply = send(client, panel::query(state, false, false)).await?;
    assert!(panel::apply_result(state, &reply));
    let Some(TeamFinderResult::Browse {
        listings,
        next: None,
    }) = state.result.as_ref()
    else {
        return Err("both Team Finder listings".into());
    };
    assert_eq!(listings.len(), 2);
    let other_row = listings
        .iter()
        .position(|row| row.listing == other_listing)
        .ok_or("second Team Finder listing")?;
    assert_eq!(listings[other_row].status, MemberStatus::None);
    state.selected_row = other_row;
    let reply = send(client, panel::member(state, false)).await?;
    assert_eq!(reply.status, CommandStatus::Rejected);
    panel::apply_result(state, &reply);
    assert_eq!(state.feedback, "The server refused the request");

    let reply = send(
        other_client,
        leader::protocol::request(&mut other_panel, None),
    )
    .await?;
    assert_eq!(reply.status, CommandStatus::Accepted);
    leader::protocol::apply_result(&mut other_panel, &reply);
    assert!(other_panel.confirmed.is_none());
    Ok(())
}

async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    [leader, member, other]: [AdmittedSession; 3],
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
                with_client(owner, other, character(other)?, async |mut other_client| {
                    refuse_second_request(&mut client, &mut state, &mut other_client).await
                })
                .await?;
                assert_eq!(h.count("game_team_finder_members").await?, 1);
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
