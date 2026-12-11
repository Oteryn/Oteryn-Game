//! The leader sees a pending applicant, refuses a stale decision and records a denial.
use super::super::weather_wire_fixtures::fixture_access::with_client;
use super::s14b::{Client, advertise, browse, character, send};
use super::{Harness, TestResult, debug, run_client};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_runtime::raw_feature::{self, CommandStatus, FeatureCommand};
use oteryn_client_ui::team_finder as panel;
use panel::{LeaderAction, MemberStatus, TeamFinderResult};

#[test]
fn team_leader_denial_updates_applicant_and_refuses_unknown_handle_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_client(|h, owner, [leader, member, _]| Box::pin(exercise(h, owner, [leader, member])))
}

async fn applicant(client: &mut Client, state: &mut panel::Panel) -> TestResult<MemberStatus> {
    let reply = send(client, panel::query(state, true, false)).await?;
    assert!(panel::apply_result(state, &reply));
    let Some(TeamFinderResult::Applicants {
        members,
        next: None,
        ..
    }) = state.result.as_ref()
    else {
        return Err("Team Finder applicants".into());
    };
    assert_eq!(members.len(), 2, "leader followed by one applicant");
    assert_eq!(members[0].status, MemberStatus::Accepted);
    assert_ne!(members[0].handle, members[1].handle);
    state.selected_row = 1;
    Ok(members[1].status)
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
            with_client(
                owner,
                member,
                character(member)?,
                async |mut member_client| {
                    let mut member_panel = panel::Panel {
                        selected: true,
                        ..Default::default()
                    };
                    assert_eq!(
                        browse(&mut member_client, &mut member_panel).await?,
                        MemberStatus::None
                    );
                    let reply =
                        send(&mut member_client, panel::member(&mut member_panel, false)).await?;
                    panel::apply_result(&mut member_panel, &reply);

                    let mut leader_panel = panel::Panel {
                        selected: true,
                        ..Default::default()
                    };
                    assert_eq!(
                        applicant(&mut leader_client, &mut leader_panel).await?,
                        MemberStatus::Pending
                    );
                    let command = panel::leader(&mut leader_panel, 4).ok_or("deny applicant")?;
                    let invalid = FeatureCommand {
                        capability: command.capability,
                        kind: command.command_type,
                        payload: panel::encode_leader_action(LeaderAction::Deny {
                            member: u64::MAX,
                        })
                        .map_err(debug)?,
                    };
                    let reply = raw_feature::send(&mut leader_client, &invalid).await?;
                    assert_eq!(reply.status, CommandStatus::Rejected);
                    panel::apply_result(&mut leader_panel, &reply);
                    assert_eq!(leader_panel.feedback, "The server refused the request");
                    assert_eq!(
                        applicant(&mut leader_client, &mut leader_panel).await?,
                        MemberStatus::Pending
                    );

                    let reply =
                        send(&mut leader_client, panel::leader(&mut leader_panel, 4)).await?;
                    assert_eq!(reply.status, CommandStatus::Accepted);
                    panel::apply_result(&mut leader_panel, &reply);
                    assert_eq!(
                        applicant(&mut leader_client, &mut leader_panel).await?,
                        MemberStatus::Denied
                    );
                    assert_eq!(
                        browse(&mut member_client, &mut member_panel).await?,
                        MemberStatus::Denied
                    );
                    let status: i16 =
                        sqlx::query_scalar("SELECT status FROM game_team_finder_members")
                            .fetch_one(&h.pool)
                            .await?;
                    assert_eq!(status, MemberStatus::Denied as i16);
                    Ok(())
                },
            )
            .await
        },
    )
    .await
}
