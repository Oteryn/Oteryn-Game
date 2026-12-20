//! S14b/S14c qualification through persistent admitted client connections and committed rows.
#[path = "team_finder_members/cases.rs"]
mod cases;
#[path = "team_finder_members/fences.rs"]
mod fences;
#[path = "team_finder_members/fresh_request.rs"]
mod fresh_request;
#[path = "team_finder_members/relog.rs"]
mod relog;
#[path = "client_e2e/s14b.rs"]
mod s14b;
#[path = "client_e2e/s14c.rs"]
mod s14c;
#[path = "team_finder_members/support.rs"]
mod support;

use crate::bestiary_postgres_harness::{self as fixture, Harness, TestResult, debug};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Case {
    Request,
    Cancel,
    Invite,
    Accept,
    Deny,
    Notices,
    LostNotice,
    Remove,
    Logout,
    Refusals,
    WaitForLane,
    Lapse,
    LapsedApplicant,
}

impl Case {
    fn tag(self) -> &'static str {
        match self {
            Self::Request => "tf_request",
            Self::Cancel => "tf_cancel",
            Self::Invite => "tf_invite",
            Self::Accept => "tf_accept",
            Self::Deny => "tf_deny",
            Self::Notices => "tf_notices",
            Self::LostNotice => "tf_lost_notice",
            Self::Remove => "tf_remove",
            Self::Logout => "tf_logout",
            Self::Refusals => "tf_refusals",
            Self::WaitForLane => "tf_wait_for_lane",
            Self::Lapse => "tf_lapse",
            Self::LapsedApplicant => "tf_lapsed_applicant",
        }
    }
}

fn run_case(case: Case) -> TestResult {
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    run_with_admin(admin, case)
}

type TeamClientExercise = for<'a, 'f, 's, 'r> fn(
    &'a Harness,
    &'a crate::gameplay_transport::ComposedFreshAdmission<'f, 's, 'r>,
    [crate::gameplay_transport::connection::AdmittedSession; 3],
) -> std::pin::Pin<Box<dyn std::future::Future<Output = TestResult> + 'a>>;

fn run_client(exercise: TeamClientExercise) -> TestResult {
    let Some(admin) = fixture::configured_admin() else { return Ok(()); };
    run_with_client(admin, Case::Request, Some(exercise))
}

fn run_with_admin(admin: String, case: Case) -> TestResult {
    run_with_client(admin, case, None)
}

fn run_with_client(admin: String, case: Case, client: Option<TeamClientExercise>) -> TestResult {
    std::thread::Builder::new()
        .name(case.tag().into())
        .stack_size(64 << 20)
        .spawn(move || {
            fixture::runtime().map_err(debug)?.block_on(async move {
                super::reset();
                let h = Harness::create(admin, case.tag(), false)
                    .await
                    .map_err(debug)?;
                let result = support::scenario(&h, case, client).await.map_err(debug);
                h.cleanup().await.map_err(debug)?;
                result
            })
        })?
        .join()
        .map_err(|_| "team finder PostgreSQL scenario thread panicked")??;
    eprintln!("S14BC {} POSTGRES_CASE_COMPLETED", case.tag());
    Ok(())
}

#[test]
fn team_finder_runtime_wait_leaves_the_durability_holder_ready() -> TestResult {
    use crate::gameplay_transport::{
        connection::FreshAdmissionAuthority, team_finder_members::SessionTeamFinderView,
    };
    use oteryn_protocol_oteryn::team_finder_members as wire;
    use crate::durability::ROOT_RECOVERY_WINDOW;
    use crate::gameplay_transport::team_finder_members::RUNTIME_WAIT;
    use std::sync::Arc;

    run_client(|_, owner, [admitted, ..]| {
        Box::pin(async move {
            let payload = wire::encode_query(wire::TeamFinderQuery::Browse { after: None })
                .map_err(debug)?;
            let mut view = SessionTeamFinderView::default();
            let guard = owner.runtime.lock().await;
            assert!(owner.root.is_ready());
            let wait = Arc::new(tokio::sync::Notify::new());
            let query = owner.team_finder_members_command(
                admitted,
                admitted.continuity.next_command_id,
                wire::COMMAND_TYPE_TEAM_FINDER_QUERY,
                &payload,
                &mut view,
            );
            let mut query = std::pin::pin!(RUNTIME_WAIT.scope(Arc::clone(&wait), query));
            tokio::time::timeout(ROOT_RECOVERY_WINDOW, async {
                tokio::select! {
                    biased;
                    _ = &mut query => Err("Team Finder ended before its runtime lock"),
                    () = wait.notified() => Ok(()),
                }
            })
            .await??;
            assert!(owner.root.is_ready(), "Team Finder took the holder before it had the runtime");
            drop(guard);
            let reply = tokio::time::timeout(ROOT_RECOVERY_WINDOW, query)
                .await
                .map_err(|_| "Team Finder query stalled after runtime release")?
                .ok_or("Team Finder query returned no reply")?;
            assert!(reply.0, "Team Finder query was refused");
            Ok(())
        })
    })
}

#[test]
fn team_finder_members_request_single_pending_and_durable_replay() -> TestResult {
    run_case(Case::Request)
}

#[test]
fn team_finder_members_cancel_deletes_only_the_applicant_entry() -> TestResult {
    run_case(Case::Cancel)
}

#[test]
fn team_finder_members_invite_records_status_two_without_party_membership() -> TestResult {
    run_case(Case::Invite)
}

#[test]
fn team_finder_members_accept_uses_party_invite_then_normal_accept_and_capacity() -> TestResult {
    run_case(Case::Accept)
}

#[test]
fn team_finder_members_deny_preserves_status_until_cancellation() -> TestResult {
    run_case(Case::Deny)
}

#[test]
fn team_finder_members_remove_cascades_requests_and_rejects_retained_handle() -> TestResult {
    run_case(Case::Remove)
}

#[test]
fn team_finder_members_real_logout_closes_advertisement_but_retains_template() -> TestResult {
    run_case(Case::Logout)
}

#[test]
fn team_finder_members_refuses_malformed_wrong_owner_unknown_handle_and_stale_fence() -> TestResult
{
    run_case(Case::Refusals)
}

#[test]
fn team_finder_changes_push_categorized_notices_to_owner_and_applicant() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else { return Ok(()) };
    run_with_admin(admin, Case::Notices)
}

#[test]
fn team_finder_resume_publishes_owner_notice_after_lost_commit_reply() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    run_with_admin(admin, Case::LostNotice)
}

#[test]
fn team_finder_rechecks_premium_after_waiting_for_spell_lane() -> TestResult {
    run_case(Case::WaitForLane)
}

#[test]
fn team_finder_lapse_ends_advertisement_and_allows_fenced_remove() -> TestResult {
    run_case(Case::Lapse)
}


#[test]
fn team_finder_lapsed_applicant_can_refresh_a_handle_and_cancel() -> TestResult {
    run_case(Case::LapsedApplicant)
}
