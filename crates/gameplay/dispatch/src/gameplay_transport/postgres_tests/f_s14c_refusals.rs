//! S14c leader decisions through admitted connections and the composed owner.
// The shared support file resolves these private helpers relative to its harness.
#[allow(clippy::duplicate_mod)]
#[path = "team_finder_members/fresh_request.rs"]
mod fresh_request;
#[allow(clippy::duplicate_mod)]
#[path = "team_finder_members/relog.rs"]
mod relog;
mod support {
    include!("team_finder_members/support.rs");

    impl Peer {
        // Queue an intent while the previous one can still be in flight.
        pub(super) async fn send_decision_without_reading_reply(
            &mut self,
            payload: &[u8],
        ) -> TestResult<u64> {
            let command_id = self.next;
            self.next = command_id
                .checked_add(1)
                .ok_or("decision command ordinal")?;
            let frame = encode_client_command(
                self.admitted.continuity.connection_generation,
                &ClientCommandValue {
                    command_id,
                    command_type: wire::COMMAND_TYPE_TEAM_FINDER_LEADER_ACTION,
                    payload,
                },
            )
            .map_err(debug)?;
            write_frame(&mut self.stream, &frame).await?;
            Ok(command_id)
        }

        pub(super) async fn decision_reply(
            &mut self,
            id: u64,
        ) -> TestResult<(CommandStatus, Vec<u8>)> {
            loop {
                let frame = read_frame(&mut self.stream).await?;
                let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                if envelope.message_type() == MessageType::CommandResult {
                    let result = decode_command_result(envelope.payload()).map_err(debug)?;
                    assert_eq!(result.command_id, id);
                    return Ok((result.status, result.payload.to_vec()));
                }
            }
        }
    }
}

use crate::bestiary_postgres_harness::{self as fixture, Harness, TestResult, debug};

// The shared scenario takes an optional client exercise; these cases run without one.
type TeamClientExercise = for<'a, 'f, 's, 'r> fn(
    &'a Harness,
    &'a crate::gameplay_transport::ComposedFreshAdmission<'f, 's, 'r>,
    [crate::gameplay_transport::connection::AdmittedSession; 3],
) -> std::pin::Pin<Box<dyn std::future::Future<Output = TestResult> + 'a>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Case {
    Refusals,
    FinalSlot,
    // The reused fixture also branches on these cases in its original caller.
    #[allow(dead_code)]
    Cancel,
    #[allow(dead_code)]
    Logout,
    Notices,
    #[allow(dead_code)]
    WaitForLane,
    #[allow(dead_code)]
    Lapse,
    #[allow(dead_code)]
    LostNotice,
}

#[test]
fn malformed_unselected_and_stale_leader_decisions_leave_members_and_party_unchanged() -> TestResult
{
    run(
        Case::Refusals,
        "malformed_unselected_and_stale_leader_decisions_leave_members_and_party_unchanged",
    )
}

#[test]
fn leader_decision_matrix_updates_both_views_and_invites_before_membership() -> TestResult {
    run(
        Case::Notices,
        "leader_decision_matrix_updates_both_views_and_invites_before_membership",
    )
}

#[test]
fn final_slot_acceptance_race_preserves_one_invite_when_the_winner_ack_is_unread() -> TestResult {
    run(
        Case::FinalSlot,
        "final_slot_acceptance_race_preserves_one_invite_when_the_winner_ack_is_unread",
    )
}

fn run(case: Case, name: &'static str) -> TestResult {
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            fixture::runtime().map_err(debug)?.block_on(async move {
                super::reset();
                let h = Harness::create(admin, "s14c_decisions", false)
                    .await
                    .map_err(debug)?;
                let result = support::scenario(&h, case, None).await.map_err(debug);
                h.cleanup().await.map_err(debug)?;
                result
            })
        })?
        .join()
        .map_err(|_| "S14c leader decision thread panicked")??;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

mod cases {
    use super::{
        Case,
        support::{Peer, as_command},
    };
    use crate::bestiary_postgres_harness::{Harness, TestResult, debug};
    use crate::gameplay_transport::{
        ComposedFreshAdmission,
        capabilities::{BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities},
        connection::FreshAdmissionAuthority,
        team_finder_members::SessionTeamFinderView,
    };
    use oteryn_protocol_oteryn::{
        CommandStatus,
        party::{self, PartyDisposition, PartyIntent},
        team_finder::{self, LeaderListing, TeamTarget},
        team_finder_members::{self as wire, *},
    };

    pub(super) const LISTING: LeaderListing = LeaderListing {
        min_level: 8,
        max_level: 120,
        vocation_mask: 15,
        slots: 1,
        free_slots: 1,
        party_members_join: false,
        timestamp: 1_700_000_000,
        target: TeamTarget::Boss(1234),
    };

    fn applicant_handle(result: TeamFinderResult) -> TestResult<u64> {
        let TeamFinderResult::Applicants {
            members,
            occupied_slots,
            ..
        } = result
        else {
            return Err("expected Applicants".into());
        };
        assert_eq!(occupied_slots, 0);
        Ok(members
            .iter()
            .find(|member| member.status == MemberStatus::Pending)
            .ok_or("pending applicant")?
            .handle)
    }

    async fn assert_state(h: &Harness, expected: Option<i16>, receipts: i64) -> TestResult {
        let states: Vec<i16> = sqlx::query_scalar("SELECT status FROM game_team_finder_members")
            .fetch_all(&h.pool)
            .await?;
        assert_eq!(states, expected.into_iter().collect::<Vec<_>>());
        assert_eq!(h.count("game_party_members").await?, 0);
        assert_eq!(h.count("game_party_invitations").await?, 0);
        assert_eq!(h.count("game_team_finder_member_receipts").await?, receipts);
        Ok(())
    }

    // The shared fixture branches to this only for its own Lapse case.
    #[allow(dead_code)]
    pub(super) async fn lapse(
        _h: &Harness,
        _owner: &ComposedFreshAdmission<'_, '_, '_>,
        _expire: impl FnOnce(),
        _peers: [Peer; 3],
    ) -> TestResult {
        Err("the Premium lapse case is driven by team_finder_members".into())
    }

    // The shared fixture branches to this only for its own LostNotice case.
    #[allow(dead_code)]
    pub(super) async fn drive_lost_notice(
        _h: &Harness,
        _owner: &ComposedFreshAdmission<'_, '_, '_>,
        _characters: &[[u8; 16]],
        _peers: [Peer; 3],
        _lost: tokio::sync::oneshot::Receiver<crate::gameplay_transport::connection::AdmittedSession>,
    ) -> TestResult {
        Err("the lost-notice case is driven by team_finder_members".into())
    }

    pub(super) async fn drive(
        h: &Harness,
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        characters: &[[u8; 16]],
        case: Case,
        [mut leader, mut applicant, mut other]: [Peer; 3],
        // Only the Team Finder lapse cases of the shared fixture expire Premium.
        _expire_applicant: impl FnOnce(),
    ) -> TestResult {
        // The shared scenario has already read every peer's initial snapshot.
        leader
            .action(
                team_finder::COMMAND_TYPE_TEAM_FINDER_LEADER_UPSERT,
                &team_finder::encode_upsert(LISTING).map_err(debug)?,
                CommandStatus::Accepted,
            )
            .await?;
        if case == Case::Notices {
            leader
                .expect_notice("The team listing was updated.")
                .await?;
        }
        let TeamFinderResult::Browse { listings, .. } = applicant
            .query(TeamFinderQuery::Browse { after: None })
            .await?
        else {
            return Err("expected Browse".into());
        };
        assert_eq!(listings.len(), 1);
        let listing = listings[0].leader_handle;
        applicant
            .action(
                COMMAND_TYPE_TEAM_FINDER_MEMBER_ACTION,
                &wire::encode_member_action(MemberAction::Request { leader: listing })
                    .map_err(debug)?,
                CommandStatus::Accepted,
            )
            .await?;

        if case == Case::FinalSlot {
            return final_slot_race(
                h,
                owner,
                [&characters[1], &characters[2]],
                leader,
                applicant,
                other,
            )
            .await;
        }
        let query = TeamFinderQuery::Applicants { after: None };
        let handle = applicant_handle(leader.query(query).await?)?;
        if case == Case::Notices {
            return matrix(h, leader, applicant, other, handle, listing).await;
        }
        let accept =
            wire::encode_leader_action(LeaderAction::Accept { member: handle }).map_err(debug)?;
        let mut malformed = accept.clone();
        malformed[1] = MemberStatus::Pending as u8;
        assert_state(h, Some(1), 1).await?;
        leader
            .action(
                COMMAND_TYPE_TEAM_FINDER_LEADER_ACTION,
                &malformed,
                CommandStatus::Rejected,
            )
            .await?;
        assert_state(h, Some(1), 1).await?;

        let mut view = SessionTeamFinderView::default();
        let query_payload = wire::encode_query(query).map_err(debug)?;
        // The live peers share the holder with these direct owner calls.
        let (accepted, result) = as_command(owner, async || {
            owner
                .team_finder_members_command(
                    leader.admitted,
                    900,
                    COMMAND_TYPE_TEAM_FINDER_QUERY,
                    &query_payload,
                    &mut view,
                )
                .await
        })
        .await?
        .ok_or("owner query unsettled")?;
        assert!(accepted);
        assert_eq!(
            applicant_handle(wire::decode_result(&result).map_err(debug)?)?,
            handle
        );

        let mut unselected = leader.admitted;
        unselected.continuity.selected_capabilities =
            SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &[6, 7, 21, 42, 200])
                .ok_or("selection without Team Finder members")?;
        assert_eq!(
            owner
                .team_finder_members_command(
                    unselected,
                    901,
                    COMMAND_TYPE_TEAM_FINDER_LEADER_ACTION,
                    &accept,
                    &mut view
                )
                .await,
            Some((false, Vec::new()))
        );
        assert_state(h, Some(1), 1).await?;

        sqlx::query(
            "ALTER TABLE game_team_finder_member_receipts RENAME TO s14c_unavailable_receipts",
        )
        .execute(&h.pool)
        .await?;
        let unavailable = owner
            .team_finder_members_command(
                leader.admitted,
                902,
                COMMAND_TYPE_TEAM_FINDER_LEADER_ACTION,
                &accept,
                &mut view,
            )
            .await;
        sqlx::query(
            "ALTER TABLE s14c_unavailable_receipts RENAME TO game_team_finder_member_receipts",
        )
        .execute(&h.pool)
        .await?;
        assert_eq!(unavailable, None);
        assert_state(h, Some(1), 1).await?;
        super::super::maintain_ready(owner.root).await?;

        applicant
            .action(
                COMMAND_TYPE_TEAM_FINDER_MEMBER_ACTION,
                &wire::encode_member_action(MemberAction::Cancel { leader: listing })
                    .map_err(debug)?,
                CommandStatus::Accepted,
            )
            .await?;
        // The leader still holds a resolvable target, but the application no longer exists.
        let decision = leader
            .action(
                COMMAND_TYPE_TEAM_FINDER_LEADER_ACTION,
                &accept,
                CommandStatus::Rejected,
            )
            .await?;
        let receipt: bool = sqlx::query_scalar("SELECT accepted FROM game_team_finder_member_receipts WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric(20,0)")
            .bind(leader.admitted.game_session_id.as_bytes().as_slice())
            .bind(decision.to_string()).fetch_one(&h.pool).await?;
        assert!(!receipt);
        assert_state(h, None, 3).await?;

        // Refreshing Applicants evicts the cancelled applicant's handle.
        let TeamFinderResult::Applicants { members, .. } = leader.query(query).await? else {
            return Err("expected refreshed Applicants".into());
        };
        assert_eq!(members.len(), 1);
        assert_eq!(members[0].status, MemberStatus::Accepted);
        leader
            .action(
                COMMAND_TYPE_TEAM_FINDER_LEADER_ACTION,
                &accept,
                CommandStatus::Rejected,
            )
            .await?;
        assert_state(h, None, 3).await?;

        leader.shutdown().await?;
        applicant.shutdown().await?;
        other.shutdown().await?;
        Ok(())
    }

    async fn final_slot_race(
        h: &Harness,
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        characters: [&[u8; 16]; 2],
        mut leader: Peer,
        mut applicant: Peer,
        mut other: Peer,
    ) -> TestResult {
        // The contender uses the same durable caller without relying on a
        // third framed snapshot from the fixture's shared admission holder.
        let mut contender_view = SessionTeamFinderView::default();
        let browse = wire::encode_query(TeamFinderQuery::Browse { after: None }).map_err(debug)?;
        let second_listing = contender_browse(owner, &other, &mut contender_view, &browse, 1)
            .await?
            .leader_handle;
        let request = wire::encode_member_action(MemberAction::Request {
            leader: second_listing,
        })
        .map_err(debug)?;
        assert_eq!(
            as_command(owner, async || {
                owner
                    .team_finder_members_command(
                        other.admitted,
                        2,
                        COMMAND_TYPE_TEAM_FINDER_MEMBER_ACTION,
                        &request,
                        &mut contender_view,
                    )
                    .await
            })
            .await?,
            Some((true, Vec::new())),
        );
        let query = TeamFinderQuery::Applicants { after: None };
        let TeamFinderResult::Applicants {
            members,
            occupied_slots,
            ..
        } = leader.query(query).await?
        else {
            return Err("expected both applicants".into());
        };
        assert_eq!(occupied_slots, 0);
        assert_eq!(members.len(), 3);
        assert_eq!(members[1].status, MemberStatus::Pending);
        assert_eq!(members[2].status, MemberStatus::Pending);
        let mut accept = Vec::new();
        for character in characters {
            let name: String = sqlx::query_scalar(
                "SELECT name FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid",
            )
            .bind(character.as_slice())
            .fetch_one(&h.pool)
            .await?;
            let member = members
                .iter()
                .find(|member| member.name == name)
                .ok_or("missing applicant in leader projection")?
                .handle;
            accept
                .push(wire::encode_leader_action(LeaderAction::Accept { member }).map_err(debug)?);
        }
        let [first, second]: [Vec<u8>; 2] =
            accept.try_into().map_err(|_| "expected two accepts")?;
        let leader_session = leader.admitted;

        let mut blocker = h.pool.begin().await?;
        let blocker_pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
            .fetch_one(&mut *blocker)
            .await?;
        sqlx::query("LOCK TABLE game_team_finder_members IN ACCESS EXCLUSIVE MODE")
            .execute(&mut *blocker)
            .await?;
        let first_id = leader.send_decision_without_reading_reply(&first).await?;
        tokio::time::timeout(std::time::Duration::from_secs(1), async {
            loop {
                let waiting: bool = sqlx::query_scalar(
                    "SELECT EXISTS(SELECT 1 FROM pg_stat_activity WHERE datname=current_database() AND $1=ANY(pg_blocking_pids(pid)))",
                ).bind(blocker_pid).fetch_one(&h.pool).await?;
                if waiting { return Ok::<_, sqlx::Error>(()); }
                tokio::task::yield_now().await;
            }
        }).await??;

        // Both requests are in flight before the first can take the last slot.
        // Suppress the first reply at the caller boundary and observe the second.
        let second_id = leader.send_decision_without_reading_reply(&second).await?;
        blocker.commit().await?;
        drop(leader.decision_reply(first_id).await?);
        assert_eq!(
            leader.decision_reply(second_id).await?,
            (CommandStatus::Rejected, Vec::new()),
        );
        assert_eq!(h.count("game_party_invitations").await?, 1);
        let invitation = invitation_row(h).await?;
        assert_eq!(invitation.0.as_slice(), characters[0]);
        assert_eq!(h.count("game_party_members").await?, 1);
        assert_eq!(h.count("game_team_finder_member_receipts").await?, 4);
        let first_view = browse_row(&mut applicant).await?;
        let second_view = contender_browse(owner, &other, &mut contender_view, &browse, 3).await?;
        assert_eq!(
            (first_view.status, first_view.occupied_slots),
            (MemberStatus::Accepted, 1)
        );
        assert_eq!(
            (second_view.status, second_view.occupied_slots),
            (MemberStatus::Pending, 1)
        );

        let mut empty_view = SessionTeamFinderView::default();
        for (id, payload, accepted) in [(first_id, first, true), (second_id, second, false)] {
            assert_eq!(
                as_command(owner, async || {
                    owner
                        .team_finder_members_command(
                            leader_session,
                            id,
                            COMMAND_TYPE_TEAM_FINDER_LEADER_ACTION,
                            &payload,
                            &mut empty_view,
                        )
                        .await
                })
                .await?,
                Some((accepted, Vec::new()))
            );
        }
        assert_eq!(h.count("game_party_invitations").await?, 1);
        assert_eq!(invitation_row(h).await?, invitation);
        assert_eq!(h.count("game_party_members").await?, 1);
        assert_eq!(h.count("game_team_finder_member_receipts").await?, 4);
        leader.shutdown().await?;
        applicant.shutdown().await?;
        other.shutdown().await?;
        Ok(())
    }

    async fn invitation_row(h: &Harness) -> TestResult<(Vec<u8>, String, String, String)> {
        Ok(sqlx::query_as(
            "SELECT uuid_send(invitee), party_id::text, seq::text, expires_at::text FROM game_party_invitations",
        ).fetch_one(&h.pool).await?)
    }

    async fn contender_browse(
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        contender: &Peer,
        view: &mut SessionTeamFinderView,
        browse: &[u8],
        id: u64,
    ) -> TestResult<BrowseListing> {
        let (accepted, reply) = as_command(owner, async || {
            owner
                .team_finder_members_command(
                    contender.admitted,
                    id,
                    COMMAND_TYPE_TEAM_FINDER_QUERY,
                    browse,
                    view,
                )
                .await
        })
        .await?
        .ok_or("contender Browse unsettled")?;
        assert!(accepted);
        let TeamFinderResult::Browse { mut listings, next } =
            wire::decode_result(&reply).map_err(debug)?
        else {
            return Err("expected contender Browse".into());
        };
        assert_eq!(next, None);
        assert_eq!(listings.len(), 1);
        Ok(listings.remove(0))
    }

    async fn matrix(
        h: &Harness,
        mut leader: Peer,
        mut applicant: Peer,
        mut other: Peer,
        handle: u64,
        listing: u64,
    ) -> TestResult {
        use MemberStatus::{Accepted, Denied, Invited, Pending};
        leader
            .expect_notice("There is a new request to join your team.")
            .await?;
        applicant
            .expect_notice("Your request to join the team was sent.")
            .await?;
        // Crystal 201189f8 src/server/network/protocol/protocolgame.cpp:3075-3112.
        // Every existing status may be replaced by 2/3/4. Q2 makes status 3
        // issue an ordinary invitation before the applicant can join.
        let mut joined = false;
        for (previous, decisions) in [
            (Pending, [Invited, Accepted, Denied]),
            (Invited, [Invited, Accepted, Denied]),
            (Accepted, [Invited, Accepted, Denied]),
            (Denied, [Invited, Accepted, Denied]),
        ] {
            for desired in decisions {
                // Return to Pending using the applicant's real commands.
                let current = browse_row(&mut applicant).await?;
                if current.status != Pending {
                    for (action, leader_notice, applicant_notice) in [
                        (
                            MemberAction::Cancel { leader: listing },
                            "A request to join your team was withdrawn.",
                            "Your request to join the team was withdrawn.",
                        ),
                        (
                            MemberAction::Request { leader: listing },
                            "There is a new request to join your team.",
                            "Your request to join the team was sent.",
                        ),
                    ] {
                        applicant
                            .action(
                                COMMAND_TYPE_TEAM_FINDER_MEMBER_ACTION,
                                &wire::encode_member_action(action).map_err(debug)?,
                                CommandStatus::Accepted,
                            )
                            .await?;
                        leader.expect_notice(leader_notice).await?;
                        applicant.expect_notice(applicant_notice).await?;
                    }
                    // Cancellation and re-request preserve the session-scoped identity.
                    assert_eq!(
                        applicant_handle(
                            leader
                                .query(TeamFinderQuery::Applicants { after: None })
                                .await?
                        )?,
                        handle
                    );
                }
                if previous != Pending {
                    decide(&mut leader, &mut applicant, handle, Pending, previous).await?;
                }
                assert_eq!(browse_row(&mut applicant).await?.status, previous);
                decide(&mut leader, &mut applicant, handle, previous, desired).await?;
                let occupied = u16::from(desired == Accepted);
                let row = browse_row(&mut applicant).await?;
                assert_eq!(
                    (row.status, row.occupied_slots, row.listing),
                    (desired, occupied, LISTING)
                );
                let TeamFinderResult::Applicants {
                    listing,
                    occupied_slots,
                    members,
                    next,
                } = leader
                    .query(TeamFinderQuery::Applicants { after: None })
                    .await?
                else {
                    return Err("expected Apps after decision".into());
                };
                assert_eq!(
                    (listing, occupied_slots, next),
                    (Some(LISTING), occupied, None)
                );
                assert_eq!(members.len(), 2);
                assert_eq!((members[1].handle, members[1].status), (handle, desired));
                assert_eq!(
                    sqlx::query_scalar::<_, i16>("SELECT status FROM game_team_finder_members")
                        .fetch_one(&h.pool)
                        .await?,
                    desired as i16
                );
                if !joined && desired == Accepted {
                    let (_, status, bytes) = applicant
                        .command(party::COMMAND_TYPE_PARTY_QUERY, &[])
                        .await?;
                    assert_eq!(status, CommandStatus::Accepted);
                    let party_view = party::decode_party_result(&bytes).map_err(debug)?;
                    assert!(party_view.members.is_empty());
                    assert_eq!(party_view.invitations.len(), 1);
                    assert_eq!(h.count("game_party_invitations").await?, 1);
                    assert_eq!(h.count("game_party_members").await?, 1);
                    let payload = party::encode_party_intent(PartyIntent::Accept(
                        party_view.invitations[0].handle,
                    ))
                    .map_err(debug)?;
                    let (_, status, bytes) = applicant
                        .command(party::COMMAND_TYPE_PARTY_INTENT, &payload)
                        .await?;
                    assert_eq!(status, CommandStatus::Accepted);
                    assert_eq!(
                        party::decode_party_result(&bytes)
                            .map_err(debug)?
                            .disposition,
                        PartyDisposition::Ok
                    );
                    joined = true;
                }
                assert_eq!(h.count("game_party_invitations").await?, 0);
                assert_eq!(
                    h.count("game_party_members").await?,
                    if joined { 2 } else { 0 }
                );
            }
        }
        leader.shutdown().await?;
        applicant.shutdown().await?;
        other.shutdown().await?;
        Ok(())
    }

    async fn browse_row(applicant: &mut Peer) -> TestResult<BrowseListing> {
        let TeamFinderResult::Browse { mut listings, next } = applicant
            .query(TeamFinderQuery::Browse { after: None })
            .await?
        else {
            return Err("expected Browse after decision".into());
        };
        assert_eq!(next, None);
        assert_eq!(listings.len(), 1);
        Ok(listings.remove(0))
    }

    async fn decide(
        leader: &mut Peer,
        applicant: &mut Peer,
        handle: u64,
        previous: MemberStatus,
        desired: MemberStatus,
    ) -> TestResult {
        let (action, notice) = match desired {
            MemberStatus::Invited => (
                LeaderAction::Invite { member: handle },
                "You are invited to a new team.",
            ),
            MemberStatus::Accepted => (
                LeaderAction::Accept { member: handle },
                "Your team finder request was accepted.",
            ),
            MemberStatus::Denied => (
                LeaderAction::Deny { member: handle },
                "Your team finder request was denied.",
            ),
            _ => return Err("expected a leader decision".into()),
        };
        leader
            .action(
                COMMAND_TYPE_TEAM_FINDER_LEADER_ACTION,
                &wire::encode_leader_action(action).map_err(debug)?,
                CommandStatus::Accepted,
            )
            .await?;
        if previous != desired {
            leader
                .expect_notice("The team application was updated.")
                .await?;
            applicant.expect_notice(notice).await?;
        }
        Ok(())
    }
}
