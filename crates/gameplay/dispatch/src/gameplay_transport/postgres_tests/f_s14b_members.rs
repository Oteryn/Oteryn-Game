use super::{Dependencies, TestResult};
use crate::bestiary_postgres_harness::{self as fixture, Harness, debug};
use crate::foundation::GameSessionAuthoritySnapshot;
use crate::gameplay_transport::{
    ComposedFreshAdmission,
    capabilities::{BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities},
    connection::{AdmittedSession, FirstEntryOutcome, FreshAdmissionAuthority},
    team_finder_members::SessionTeamFinderView,
};
use oteryn_protocol_oteryn::{
    team_finder::{LeaderListing, TeamTarget},
    team_finder_members as wire,
};

const LISTING: LeaderListing = LeaderListing {
    min_level: 100,
    max_level: 120,
    vocation_mask: 8,
    slots: 4,
    free_slots: 3,
    party_members_join: false,
    timestamp: 5,
    target: TeamTarget::Boss(1),
};

fn run(
    name: &'static str,
    scenario: impl AsyncFnOnce(
        &Harness,
        &ComposedFreshAdmission<'_, '_, '_>,
        [AdmittedSession; 2],
    ) -> TestResult
    + Send
    + 'static,
) -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    std::thread::Builder::new()
        .name(name.into())
        .stack_size(64 << 20)
        .spawn(move || {
            fixture::runtime().map_err(debug)?.block_on(async move {
                super::reset();
                let h = Harness::create(admin, "f_s14b_members", false).await.map_err(debug)?;
                let result = async {
                    let now = sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
                        .fetch_one(&h.pool)
                        .await?;
                    let world = crate::foundation::WorldId::decode(&fixture::id(fixture::WORLD)).map_err(debug)?;
                    let mut deps = Dependencies::with_content_and_capacity(
                        oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin::test(world),
                        crate::content::qualify_native_entry_room(world).map_err(debug)?,
                        crate::spell::cast::v1_spell_book().map_err(debug)?,
                        3,
                    )?;
                    let leader = crate::world_party_runtime_postgres_cases::committed_fresh_player(&h, 60, 63, 70, now).await?;
                    let applicant = crate::world_party_runtime_postgres_cases::committed_fresh_player(&h, 61, 64, 71, now).await?;
                    let admitted = [
                        admit(&mut deps, leader, 63)?,
                        admit(&mut deps, applicant, 64)?,
                    ];
                    let seal = h.recovery.seal_current().map_err(debug)?;
                    let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
                    let (generation, _pin) =
                        super::death_ml_loss_composed_fixtures::production_generation_with_pin(world, "content-1")?;
                    let mut owner = deps.owner_from(&h.root, &h.node, &authority);
                    owner.active_generation = Some(generation.active().ok_or("active generation")?);
                    scenario(&h, &owner, admitted).await
                }.await;
                h.cleanup().await.map_err(debug)?;
                result.map_err(debug)
            })
        })?
        .join()
        .map_err(|_| "S14b PostgreSQL scenario panicked")??;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

fn admit(
    deps: &mut Dependencies,
    current: GameSessionAuthoritySnapshot<crate::foundation::AuthenticatedTransportRefV1>,
    account: u8,
) -> TestResult<AdmittedSession> {
    let runtime = deps.runtime.get_mut();
    let session = current.current_game_session_id();
    let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
    let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .bind_attacker_lease(actor, session, current.current_character_lease())
        .map_err(debug)?;
    runtime
        .initialize_first_entry_position(actor)
        .map_err(debug)?;
    let mut admitted = deps.admitted;
    admitted.game_session_id = session;
    admitted.runtime_actor = Some(actor);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.controller = Some(crate::gameplay_transport::connection::ControllerBinding {
        transport: current.current_transport().ok_or("committed transport")?,
        account_id: fixture::id(account),
    });
    admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &[6, 7, 21, 42, 200, 232])
            .ok_or("Team Finder selection")?;
    Ok(admitted)
}

async fn browse(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    view: &mut SessionTeamFinderView,
    id: u64,
) -> TestResult<Vec<wire::BrowseListing>> {
    let (listings, next) = browse_page(owner, admitted, view, id, None).await?;
    assert_eq!(next, None);
    Ok(listings)
}

async fn browse_page(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    view: &mut SessionTeamFinderView,
    id: u64,
    after: Option<u64>,
) -> TestResult<(Vec<wire::BrowseListing>, Option<u64>)> {
    let query = wire::encode_query(wire::TeamFinderQuery::Browse { after }).map_err(debug)?;
    let (accepted, bytes) = owner
        .team_finder_members_command(
            admitted,
            id,
            wire::COMMAND_TYPE_TEAM_FINDER_QUERY,
            &query,
            view,
        )
        .await
        .ok_or("browse unavailable")?;
    assert!(accepted);
    let wire::TeamFinderResult::Browse { listings, next } =
        wire::decode_result(&bytes).map_err(debug)?
    else {
        return Err("expected Browse result".into());
    };
    if let Some(after) = after {
        eprintln!("F_S14B_NEXT_PAGE {after} {bytes:02x?}");
    }
    Ok((listings, next))
}

async fn action(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    view: &mut SessionTeamFinderView,
    id: u64,
    intent: wire::MemberAction,
) -> TestResult<Option<(bool, Vec<u8>)>> {
    let payload = wire::encode_member_action(intent).map_err(debug)?;
    Ok(owner
        .team_finder_members_command(
            admitted,
            id,
            wire::COMMAND_TYPE_TEAM_FINDER_MEMBER_ACTION,
            &payload,
            view,
        )
        .await)
}

#[test]
fn f_s14b_unselected_members_capability_refuses_browse_and_request() -> TestResult {
    run(
        "f_s14b_unselected_members_capability_refuses_browse_and_request",
        async |h, owner, [leader, applicant]| {
            assert_eq!(
                owner.team_finder_leader(leader, 1, Some(LISTING)).await,
                Some(true)
            );
            let mut view = SessionTeamFinderView::default();
            let page = browse(owner, applicant, &mut view, 1).await?;
            assert_eq!(page.len(), 1);
            let mut unselected = applicant;
            unselected.continuity.selected_capabilities = SelectedCapabilities::select(
                BUNDLE_WORLD_OFFERED_CAPABILITIES,
                &[6, 7, 21, 42, 200],
            )
            .ok_or("leader-only selection")?;
            let query =
                wire::encode_query(wire::TeamFinderQuery::Browse { after: None }).map_err(debug)?;
            assert_eq!(
                owner
                    .team_finder_members_command(
                        unselected,
                        2,
                        wire::COMMAND_TYPE_TEAM_FINDER_QUERY,
                        &query,
                        &mut view,
                    )
                    .await,
                Some((false, Vec::new()))
            );
            assert_eq!(
                action(
                    owner,
                    unselected,
                    &mut view,
                    3,
                    wire::MemberAction::Request {
                        leader: page[0].leader_handle,
                    }
                )
                .await?,
                Some((false, Vec::new()))
            );
            assert_eq!(h.count("game_team_finder_members").await?, 0);
            assert_eq!(h.count("game_team_finder_member_receipts").await?, 0);
            Ok(())
        },
    )
}

#[test]
fn f_s14b_cancel_releases_pending_and_reapply_restores_status() -> TestResult {
    run(
        "f_s14b_cancel_releases_pending_and_reapply_restores_status",
        async |h, owner, [mut leader, mut applicant]| {
            owner.admit_progression_session(&mut leader).await;
            owner.admit_progression_session(&mut applicant).await;
            assert!(owner.progression_binding(leader.game_session_id).is_some());
            assert!(
                owner
                    .progression_binding(applicant.game_session_id)
                    .is_some()
            );
            assert_eq!(
                owner.team_finder_leader(leader, 1, Some(LISTING)).await,
                Some(true)
            );
            let mut view = SessionTeamFinderView::default();
            // Crystal 201189f8 src/server/network/protocol/protocolgame.cpp:2823-2890,
            // 3125-3157: browse carries filter metadata, request sets status 1 and cancel erases it.
            let page = browse(owner, applicant, &mut view, 1).await?;
            assert_eq!(page.len(), 1);
            assert_eq!(page[0].listing, LISTING);
            assert_eq!(page[0].status, wire::MemberStatus::None);
            let handle = page[0].leader_handle;
            let mut leader_view = SessionTeamFinderView::default();
            let applicants = wire::encode_query(wire::TeamFinderQuery::Applicants { after: None })
                .map_err(debug)?;
            let hub = &owner.states.server_messages;
            use oteryn_protocol_oteryn::zones_nologout::{
                CAPABILITY_SERVER_MESSAGE_CATEGORY_V1, CAPABILITY_ZONES_NOLOGOUT_V1,
            };
            applicant.continuity.selected_capabilities = SelectedCapabilities::select(
                BUNDLE_WORLD_OFFERED_CAPABILITIES,
                &[
                    6,
                    7,
                    21,
                    42,
                    CAPABILITY_ZONES_NOLOGOUT_V1,
                    200,
                    232,
                    CAPABILITY_SERVER_MESSAGE_CATEGORY_V1,
                ],
            )
            .ok_or("Team Finder and categorized server messages selection")?;
            assert!(hub.join_selected(
                applicant.game_session_id,
                applicant.continuity.connection_generation,
                &applicant.continuity.selected_capabilities,
            ));
            for (id, intent, status, count, message) in [
                (
                    2,
                    wire::MemberAction::Request { leader: handle },
                    wire::MemberStatus::Pending,
                    1,
                    "Your request to join the team was sent.",
                ),
                (
                    4,
                    wire::MemberAction::Cancel { leader: handle },
                    wire::MemberStatus::None,
                    0,
                    "Your request to join the team was withdrawn.",
                ),
                (
                    6,
                    wire::MemberAction::Request { leader: handle },
                    wire::MemberStatus::Pending,
                    1,
                    "Your request to join the team was sent.",
                ),
            ] {
                assert_eq!(
                    action(owner, applicant, &mut view, id, intent).await?,
                    Some((true, Vec::new()))
                );
                let page = browse(owner, applicant, &mut view, id + 1).await?;
                assert_eq!(page.len(), 1);
                assert_eq!(page[0].leader_handle, handle);
                assert_eq!(page[0].status, status);
                assert_eq!(page[0].occupied_slots, 1);
                let (accepted, bytes) = owner
                    .team_finder_members_command(
                        leader,
                        id,
                        wire::COMMAND_TYPE_TEAM_FINDER_QUERY,
                        &applicants,
                        &mut leader_view,
                    )
                    .await
                    .ok_or("applicant view unavailable")?;
                assert!(accepted);
                let wire::TeamFinderResult::Applicants {
                    listing,
                    occupied_slots,
                    members,
                    next,
                } = wire::decode_result(&bytes).map_err(debug)?
                else {
                    return Err("expected applicant page".into());
                };
                assert_eq!(listing, Some(LISTING));
                assert_eq!(occupied_slots, 1);
                assert_eq!(next, None);
                // Crystal 201189f8 src/server/network/protocol/protocolgame.cpp:2893-2970.
                let expected = if count == 0 {
                    vec![wire::MemberStatus::Accepted]
                } else {
                    vec![wire::MemberStatus::Accepted, wire::MemberStatus::Pending]
                };
                assert_eq!(
                    members
                        .iter()
                        .map(|member| member.status)
                        .collect::<Vec<_>>(),
                    expected
                );
                assert_eq!(h.count("game_team_finder_members").await?, count);
                let notice = hub
                    .take_notification(applicant.game_session_id, 1)
                    .ok_or("applicant notice")?;
                use oteryn_protocol_oteryn::zones_nologout::{
                    ServerMessage, ServerMessageCategory,
                };
                assert_eq!(notice.category, ServerMessageCategory::TeamFinder);
                assert_eq!(notice.message, ServerMessage::StatusText(message.into()));
                assert!(
                    hub.take_notification(applicant.game_session_id, 1)
                        .is_none()
                );
                if id == 4 {
                    let payload =
                        oteryn_protocol_oteryn::zones_nologout::encode_server_notification(&notice)
                            .map_err(debug)?;
                    eprintln!("F_S14B_CANCEL_NOTICE {payload:02x?}");
                }
            }
            Ok(())
        },
    )
}

#[test]
fn f_s14b_closed_listing_refuses_retained_handle_and_disappears() -> TestResult {
    run(
        "f_s14b_closed_listing_refuses_retained_handle_and_disappears",
        async |h, owner, [leader, applicant]| {
            assert_eq!(
                owner.team_finder_leader(leader, 1, Some(LISTING)).await,
                Some(true)
            );
            let mut view = SessionTeamFinderView::default();
            let page = browse(owner, applicant, &mut view, 1).await?;
            assert_eq!(page.len(), 1);
            assert_eq!(owner.team_finder_leader(leader, 2, None).await, Some(true));
            assert_eq!(
                action(
                    owner,
                    applicant,
                    &mut view,
                    2,
                    wire::MemberAction::Request {
                        leader: page[0].leader_handle,
                    }
                )
                .await?,
                Some((false, Vec::new()))
            );
            assert!(browse(owner, applicant, &mut view, 3).await?.is_empty());
            assert_eq!(h.count("game_team_finder_members").await?, 0);
            let receipt: bool =
                sqlx::query_scalar("SELECT accepted FROM game_team_finder_member_receipts")
                    .fetch_one(&h.pool)
                    .await?;
            assert!(!receipt);
            Ok(())
        },
    )
}

async fn request_then_drop_ack(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut applicant: AdmittedSession,
) -> TestResult<u64> {
    use crate::gameplay_transport::{
        connection::{ConnectionEnd, IDLE_LIVENESS, serve_admitted},
        last_position::AdmissionPosition,
        tcp_tls::{read_frame, write_frame},
    };
    use oteryn_protocol_oteryn::{
        ClientCommandValue, CommandStatus, MessageType, decode_command_result,
        decode_wire_envelope, encode_client_command,
    };

    owner.admit_progression_session(&mut applicant).await;
    owner.admit_loop_training(&mut applicant).await;
    let fence = owner
        .current_quest_fence(applicant.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("applicant gameplay fence")?;
    assert!(owner.track_restored(
        applicant.game_session_id,
        applicant.runtime_actor.ok_or("applicant actor")?,
        &AdmissionPosition::FirstLogin,
        fence,
    ));
    let (mut server, mut client) = tokio::io::duplex(65_536);
    let generation = applicant.continuity.connection_generation;
    let serving = async move { serve_admitted(&mut server, applicant, owner, IDLE_LIVENESS).await };
    let driving = async move {
        loop {
            let bytes = read_frame(&mut client).await?;
            if decode_wire_envelope(&bytes).map_err(debug)?.message_type()
                == MessageType::SnapshotCommit
            {
                break;
            }
        }
        let payload =
            wire::encode_query(wire::TeamFinderQuery::Browse { after: None }).map_err(debug)?;
        write_frame(
            &mut client,
            &encode_client_command(
                generation,
                &ClientCommandValue {
                    command_id: 1,
                    command_type: wire::COMMAND_TYPE_TEAM_FINDER_QUERY,
                    payload: &payload,
                },
            )
            .map_err(debug)?,
        )
        .await?;
        let handle = loop {
            let bytes = read_frame(&mut client).await?;
            let envelope = decode_wire_envelope(&bytes).map_err(debug)?;
            if envelope.message_type() == MessageType::CommandResult {
                let reply = decode_command_result(envelope.payload()).map_err(debug)?;
                assert_eq!(
                    (reply.command_id, reply.status),
                    (1, CommandStatus::Accepted)
                );
                let wire::TeamFinderResult::Browse { listings, next } =
                    wire::decode_result(reply.payload).map_err(debug)?
                else {
                    return Err("expected Browse response".into());
                };
                assert_eq!(next, None);
                assert_eq!(listings.len(), 1);
                break listings[0].leader_handle;
            }
        };
        let payload = wire::encode_member_action(wire::MemberAction::Request { leader: handle })
            .map_err(debug)?;
        write_frame(
            &mut client,
            &encode_client_command(
                generation,
                &ClientCommandValue {
                    command_id: 2,
                    command_type: wire::COMMAND_TYPE_TEAM_FINDER_MEMBER_ACTION,
                    payload: &payload,
                },
            )
            .map_err(debug)?,
        )
        .await?;
        while h.count("game_team_finder_members").await? == 0 {
            tokio::task::yield_now().await;
        }
        // The committed pending row is the barrier. Drop without reading the
        // request's CommandResult, even if the server already buffered it.
        drop(client);
        Ok::<_, Box<dyn std::error::Error>>(handle)
    };
    let (end, handle) = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        tokio::join!(Box::pin(serving), driving)
    })
    .await?;
    let handle = handle?;
    assert!(
        matches!(
            end,
            ConnectionEnd::AdmittedThenDisconnected(_) | ConnectionEnd::AdmittedThenClosed(_, _)
        ),
        "{end:?}"
    );
    Ok(handle)
}

#[test]
fn f_s14b_replayed_receipt_survives_closed_advertisement_without_reopening_request() -> TestResult {
    run(
        "f_s14b_replayed_receipt_survives_closed_advertisement_without_reopening_request",
        async |h, owner, [leader, applicant]| {
            assert_eq!(
                owner.team_finder_leader(leader, 1, Some(LISTING)).await,
                Some(true)
            );
            let mut view = SessionTeamFinderView::default();
            let page = browse(owner, applicant, &mut view, 1).await?;
            assert_eq!(page.len(), 1);
            let handle = request_then_drop_ack(h, owner, applicant).await?;
            assert_eq!(handle, page[0].leader_handle);
            let intent = wire::MemberAction::Request { leader: handle };
            assert_eq!(h.count("game_team_finder_members").await?, 1);
            assert_eq!(h.count("game_team_finder_member_receipts").await?, 1);
            let edited = LeaderListing {
                max_level: LISTING.max_level + 1,
                ..LISTING
            };
            assert_eq!(
                owner.team_finder_leader(leader, 2, Some(edited)).await,
                Some(true)
            );
            let fence = applicant.item_fence.ok_or("applicant fence")?;
            let successor_generation = fence.connection_generation.get() + 1;
            super::set_receipt_replay_generation(&h.pool, fence, successor_generation).await?;
            let mut successor = applicant;
            successor.continuity.connection_generation = successor_generation;
            successor
                .item_fence
                .as_mut()
                .ok_or("successor fence")?
                .connection_generation =
                crate::foundation::ConnectionGeneration::new(successor_generation)
                    .map_err(debug)?;

            let mut successor_view = SessionTeamFinderView::default();
            assert_eq!(
                action(owner, successor, &mut successor_view, 2, intent).await?,
                Some((true, Vec::new()))
            );
            let current = browse(owner, successor, &mut successor_view, 3).await?;
            assert_eq!(current.len(), 1);
            assert_eq!(current[0].listing, edited);
            assert_eq!(current[0].status, wire::MemberStatus::Pending);
            assert_eq!(h.count("game_team_finder_members").await?, 1);
            assert_eq!(h.count("game_team_finder_member_receipts").await?, 1);

            assert_eq!(owner.team_finder_leader(leader, 3, None).await, Some(true));
            assert_eq!(h.count("game_team_finder_members").await?, 0);
            // The predecessor can no longer use its cached handle or observe the receipt.
            assert_eq!(action(owner, applicant, &mut view, 2, intent).await?, None);
            assert_eq!(h.count("game_team_finder_members").await?, 0);
            let mut empty_view = SessionTeamFinderView::default();
            assert_eq!(
                action(owner, successor, &mut empty_view, 2, intent).await?,
                Some((true, Vec::new()))
            );
            assert_eq!(h.count("game_team_finder_member_receipts").await?, 1);
            assert_eq!(h.count("game_team_finder_members").await?, 0);
            assert!(
                browse(owner, successor, &mut empty_view, 4)
                    .await?
                    .is_empty()
            );
            Ok(())
        },
    )
}

#[test]
fn f_s14b_unavailable_read_and_write_never_create_pending_request() -> TestResult {
    run(
        "f_s14b_unavailable_read_and_write_never_create_pending_request",
        async |h, owner, [leader, applicant]| {
            assert_eq!(
                owner.team_finder_leader(leader, 1, Some(LISTING)).await,
                Some(true)
            );
            let mut view = SessionTeamFinderView::default();
            let page = browse(owner, applicant, &mut view, 1).await?;
            assert_eq!(page.len(), 1);
            let query =
                wire::encode_query(wire::TeamFinderQuery::Browse { after: None }).map_err(debug)?;
            sqlx::query("ALTER TABLE game_team_finder_active_listings RENAME TO unavailable_team_finder_listings")
            .execute(&h.pool).await?;
            let read = owner
                .team_finder_members_command(
                    applicant,
                    2,
                    wire::COMMAND_TYPE_TEAM_FINDER_QUERY,
                    &query,
                    &mut view,
                )
                .await;
            sqlx::query("ALTER TABLE unavailable_team_finder_listings RENAME TO game_team_finder_active_listings")
            .execute(&h.pool).await?;
            assert_eq!(read, None);
            assert_eq!(h.count("game_team_finder_members").await?, 0);

            sqlx::query("ALTER TABLE game_team_finder_members ADD CONSTRAINT unavailable_pending_write CHECK (status <> 1)")
            .execute(&h.pool).await?;
            let intent = wire::MemberAction::Request {
                leader: page[0].leader_handle,
            };
            let write = action(owner, applicant, &mut view, 3, intent).await;
            sqlx::query(
                "ALTER TABLE game_team_finder_members DROP CONSTRAINT unavailable_pending_write",
            )
            .execute(&h.pool)
            .await?;
            assert_eq!(write?, None);
            assert_eq!(h.count("game_team_finder_members").await?, 0);
            assert_eq!(h.count("game_team_finder_member_receipts").await?, 0);
            assert_eq!(
                action(owner, applicant, &mut view, 3, intent).await?,
                Some((true, Vec::new()))
            );
            assert_eq!(h.count("game_team_finder_members").await?, 1);
            Ok(())
        },
    )
}

#[test]
fn f_s14b_browse_cursor_pages_in_character_order_and_expires_previous_handles() -> TestResult {
    run(
        "f_s14b_browse_cursor_pages_in_character_order_and_expires_previous_handles",
        async |h, owner, [leader, applicant]| {
            // Crystal 201189f8 src/server/network/protocol/protocolgame.cpp:2823-2890
            // sends the viewer's status in ascending leader GUID order
            // (src/game/game.hpp:950). The
            // native paging boundary is defined by team-finder-members-v1.md.
            assert_eq!(
                owner.team_finder_leader(leader, 1, Some(LISTING)).await,
                Some(true)
            );
            // The channel defaults to 100 players. Allow the extra advertisement,
            // its viewer, and the harness session to coexist across the page boundary.
            let capacity = i32::try_from(wire::MAX_PAGE_ENTRIES + 3)?;
            let configured = sqlx::query("UPDATE game_channel_pvp_types
                SET player_capacity=$3 WHERE world_id=encode($1,'hex')::uuid AND channel_id=encode($2,'hex')::uuid")
                .bind(leader.world_id.as_bytes().as_slice())
                .bind(leader.channel_id.as_bytes().as_slice())
                .bind(capacity)
                .execute(&h.pool)
                .await?;
            assert_eq!(configured.rows_affected(), 1);
            let mut expected = vec![(
                *leader
                    .item_fence
                    .ok_or("leader fence")?
                    .character_id
                    .as_bytes(),
                LISTING.timestamp,
            )];
            for seed in 80..180 {
                let now = sqlx::query_scalar(
                    "SELECT floor(extract(epoch FROM clock_timestamp()))::bigint",
                )
                .fetch_one(&h.pool)
                .await?;
                let current = crate::world_party_runtime_postgres_cases::committed_fresh_player(
                    h, seed, seed, seed, now,
                )
                .await?;
                let ad = AdmittedSession {
                    game_session_id: current.current_game_session_id(),
                    item_fence: crate::gameplay_transport::item_fence_of(current),
                    ..leader
                };
                let listing = LeaderListing {
                    timestamp: u32::from(seed),
                    ..LISTING
                };
                assert_eq!(
                    owner.team_finder_leader(ad, 1, Some(listing)).await,
                    Some(true)
                );
                expected.push((
                    *current.current_character_lease().character_id().as_bytes(),
                    listing.timestamp,
                ));
            }
            expected.sort_unstable();
            let timestamps: Vec<_> = expected
                .into_iter()
                .map(|(_, timestamp)| timestamp)
                .collect();
            let mut view = SessionTeamFinderView::default();
            let (first, cursor) = browse_page(owner, applicant, &mut view, 1, None).await?;
            assert_eq!(first.len(), wire::MAX_PAGE_ENTRIES);
            assert_eq!(cursor, first.last().map(|row| row.leader_handle));
            assert_eq!(
                first
                    .iter()
                    .map(|row| row.listing.timestamp)
                    .collect::<Vec<_>>(),
                timestamps[..wire::MAX_PAGE_ENTRIES]
            );
            assert!(
                first
                    .iter()
                    .all(|row| row.status == wire::MemberStatus::None)
            );
            let (last, next) = browse_page(owner, applicant, &mut view, 2, cursor).await?;
            assert_eq!(last.len(), 1);
            assert_eq!(next, None);
            assert_eq!(
                last[0].listing.timestamp,
                timestamps[wire::MAX_PAGE_ENTRIES]
            );
            assert_eq!(last[0].status, wire::MemberStatus::None);
            assert_eq!(
                action(
                    owner,
                    applicant,
                    &mut view,
                    3,
                    wire::MemberAction::Request {
                        leader: first[0].leader_handle,
                    }
                )
                .await?,
                Some((false, Vec::new()))
            );
            assert_eq!(h.count("game_team_finder_members").await?, 0);
            assert_eq!(h.count("game_team_finder_member_receipts").await?, 0);
            let pending = wire::MemberAction::Request {
                leader: last[0].leader_handle,
            };
            assert_eq!(
                action(owner, applicant, &mut view, 4, pending).await?,
                Some((true, Vec::new()))
            );
            let (_, refreshed) = browse_page(owner, applicant, &mut view, 5, None).await?;
            let (last_pending, next) =
                browse_page(owner, applicant, &mut view, 6, refreshed).await?;
            let mut expected_pending = last;
            expected_pending[0].status = wire::MemberStatus::Pending;
            assert_eq!(last_pending, expected_pending);
            assert_eq!(next, None);
            assert_eq!(h.count("game_team_finder_members").await?, 1);
            let cancel = wire::MemberAction::Cancel {
                leader: expected_pending[0].leader_handle,
            };
            assert_eq!(
                action(owner, applicant, &mut view, 7, cancel).await?,
                Some((true, Vec::new()))
            );
            let (_, refreshed) = browse_page(owner, applicant, &mut view, 8, None).await?;
            let (last_cancelled, next) =
                browse_page(owner, applicant, &mut view, 9, refreshed).await?;
            expected_pending[0].status = wire::MemberStatus::None;
            assert_eq!(last_cancelled, expected_pending);
            assert_eq!(next, None);
            assert_eq!(h.count("game_team_finder_members").await?, 0);
            Ok(())
        },
    )
}

#[test]
fn f_s14b_cross_world_or_expired_advertisement_is_hidden_and_cannot_receive_requests() -> TestResult
{
    run(
        "f_s14b_cross_world_or_expired_advertisement_is_hidden_and_cannot_receive_requests",
        async |h, owner, [leader, applicant]| {
            assert_eq!(
                owner.team_finder_leader(leader, 1, Some(LISTING)).await,
                Some(true)
            );
            let mut view = SessionTeamFinderView::default();
            let page = browse(owner, applicant, &mut view, 1).await?;
            assert_eq!(page.len(), 1);
            let foreign_world = fixture::id(99);
            let scope = leader.world_id.as_bytes();
            let intent = wire::MemberAction::Request {
                leader: page[0].leader_handle,
            };
            let changed = sqlx::query(
                "UPDATE game_team_finder_active_listings SET world_id=encode($1,'hex')::uuid",
            )
            .bind(foreign_world.as_slice())
            .execute(&h.pool)
            .await?;
            assert_eq!(changed.rows_affected(), 1);
            assert_eq!(
                action(owner, applicant, &mut view, 2, intent).await?,
                Some((false, Vec::new()))
            );
            assert!(browse(owner, applicant, &mut view, 3).await?.is_empty());
            let changed = sqlx::query(
                "UPDATE game_team_finder_active_listings SET world_id=encode($1,'hex')::uuid",
            )
            .bind(scope.as_slice())
            .execute(&h.pool)
            .await?;
            assert_eq!(changed.rows_affected(), 1);
            assert_eq!(browse(owner, applicant, &mut view, 4).await?, page);

            // Install elapsed control loss while leaving the old advertisement row
            // in place so the reads and writes must revalidate the session.
            let changed = sqlx::query(
                "UPDATE game_durability_reconnect_sessions
            SET session_state=1, current_transport_ref=NULL, control_loss_epoch=1,
                predecessor_generation=current_generation,
                original_grace_deadline=floor(extract(epoch FROM clock_timestamp()))::bigint - 1
            WHERE game_session_id=encode($1,'hex')::uuid",
            )
            .bind(leader.game_session_id.as_bytes().as_slice())
            .execute(&h.pool)
            .await?;
            assert_eq!(changed.rows_affected(), 1);
            assert_eq!(h.count("game_team_finder_active_listings").await?, 1);
            assert_eq!(
                action(owner, applicant, &mut view, 5, intent).await?,
                Some((false, Vec::new()))
            );
            assert!(browse(owner, applicant, &mut view, 6).await?.is_empty());
            assert_eq!(h.count("game_team_finder_members").await?, 0);
            let outcomes: Vec<bool> = sqlx::query_scalar(
                "SELECT accepted FROM game_team_finder_member_receipts ORDER BY command_id",
            )
            .fetch_all(&h.pool)
            .await?;
            assert_eq!(outcomes, [false, false]);
            Ok(())
        },
    )
}
