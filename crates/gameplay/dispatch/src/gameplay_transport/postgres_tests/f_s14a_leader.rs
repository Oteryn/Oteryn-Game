//! S14a advertisement authoring through the admitted wire and PostgreSQL owner.
use super::fixture::{self, Harness, debug};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::{MessageType, decode_wire_envelope};
use crate::gameplay_transport::{
    ComposedFreshAdmission,
    capabilities::{BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities},
    connection::{
        AdmittedSession, ConnectionEnd, ControllerBinding, FirstEntryOutcome, IDLE_LIVENESS,
        serve_admitted,
    },
    item_fence_of,
    tcp_tls::{read_frame, write_frame},
};
use oteryn_protocol_oteryn::team_finder::{
    CAPABILITY_TEAM_FINDER_LEADER_V1, COMMAND_TYPE_TEAM_FINDER_LEADER_UPSERT, LeaderListing,
    TeamTarget, encode_upsert,
};
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, decode_command_result, encode_client_command,
};
use std::time::Duration;

const BASE_LISTING: LeaderListing = LeaderListing {
    min_level: 1,
    max_level: 1,
    vocation_mask: 1,
    slots: 1,
    free_slots: 1,
    party_members_join: false,
    timestamp: 0,
    target: TeamTarget::Boss(1),
};

type Listing = (i32, i32, i16, i32, i32, bool, i64, i16, i32, Option<i32>);

async fn listing(h: &Harness) -> TestResult<Option<Listing>> {
    Ok(sqlx::query_as("SELECT min_level,max_level,vocation_mask,team_slots,free_slots,party_members_join,client_timestamp,team_type,target_id,hunt_area FROM game_team_finder_leader_listings")
        .fetch_optional(&h.pool).await?)
}

async fn counts(h: &Harness) -> TestResult<(i64, i64)> {
    Ok(sqlx::query_as("SELECT (SELECT count(*) FROM game_team_finder_active_listings), (SELECT count(*) FROM game_team_finder_leader_receipts)")
        .fetch_one(&h.pool).await?)
}

async fn exchange(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    id: u64,
    payload: &[u8],
) -> TestResult<Option<CommandStatus>> {
    let (mut server, mut client) = tokio::io::duplex(4096);
    let before = *admitted;
    let serve = async {
        let end = serve_admitted(&mut server, before, owner, IDLE_LIVENESS).await;
        drop(server);
        end
    };
    let drive = async move {
        loop {
            let frame = read_frame(&mut client).await?;
            if decode_wire_envelope(&frame).map_err(debug)?.message_type()
                == MessageType::SnapshotCommit
            {
                break;
            }
        }
        write_frame(
            &mut client,
            &encode_client_command(
                before.continuity.connection_generation,
                &ClientCommandValue {
                    command_id: id,
                    command_type: COMMAND_TYPE_TEAM_FINDER_LEADER_UPSERT,
                    payload,
                },
            )
            .map_err(debug)?,
        )
        .await?;
        loop {
            let frame = match read_frame(&mut client).await {
                Ok(frame) => frame,
                Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => break Ok(None),
                Err(error) => break Err(error.into()),
            };
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            if envelope.message_type() == MessageType::CommandResult {
                let result = decode_command_result(envelope.payload()).map_err(debug)?;
                assert_eq!(result.command_id, id);
                assert!(result.payload.is_empty());
                break Ok(Some(result.status));
            }
        }
    };
    let (end, result): (_, TestResult<Option<CommandStatus>>) =
        tokio::time::timeout(Duration::from_secs(30), fixture::join_two(serve, drive)).await?;
    match end {
        ConnectionEnd::AdmittedThenDisconnected(current) => *admitted = current,
        other => return Err(format!("unexpected Team Finder connection end: {other:?}").into()),
    }
    result
}

fn run_case(
    name: &'static str,
    case: impl AsyncFnOnce(
        &Harness,
        &ComposedFreshAdmission<'_, '_, '_>,
        &mut AdmittedSession,
        &Dependencies,
    ) -> TestResult
    + Send
    + 'static,
) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async move |admin| {
        super::reset();
        let h = Harness::create_with_admission_seed(admin, name, false, false).await?;
        h.run_case(async |h| {
            prepare_current_session(h).await?;
            let world = super::fence(1)?.runtime_scope.world_id();
            let (controller, activated) =
                super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                    world,
                    "content-1",
                )?;
            let room = activated.qualified_room().clone();
            let active = controller.active().ok_or("active native content")?;
            let deps = Dependencies::with_content(
                activated.into_channel_pin(),
                room,
                active
                    .native_gameplay()
                    .ok_or("native gameplay")?
                    .spell_book()
                    .clone(),
            )?;
            let source = super::house_transfer_fixtures::RecoverySource::start(h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let account = fixture::id(40);
            let premium = super::team_finder_premium_fixtures::coordinator(&h.root, account, &[]);
            let mut owner = deps.owner(h, &authority);
            owner.premium_coordinator = Some(&premium);
            owner.admit_premium(account, deps.admitted.game_session_id);
            assert!(
                owner
                    .session_premium_gate(deps.admitted.game_session_id)
                    .await
                    .premium_current()
            );
            owner.active_generation = Some(active);
            owner.evidence = &source.evidence;
            deps.initialize(&owner).await;
            let mut admitted = deps.admitted;
            admitted.first_entry = FirstEntryOutcome::Positioned;
            let current =
                crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                    .current_session_at(admitted.game_session_id)
                    .await?
                    .0;
            {
                let mut runtime = owner.runtime.lock().await;
                runtime
                    .initialize_first_entry_position(deps.actor)
                    .map_err(debug)?;
                runtime
                    .bind_attacker_lease(
                        deps.actor,
                        admitted.game_session_id,
                        current.current_character_lease(),
                    )
                    .map_err(debug)?;
            }
            admitted.item_fence = item_fence_of(current);
            admitted.controller = Some(ControllerBinding {
                transport: current.current_transport().ok_or("current controller")?,
                account_id: fixture::id(40),
            });
            admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                BUNDLE_WORLD_OFFERED_CAPABILITIES,
                &[CAPABILITY_TEAM_FINDER_LEADER_V1],
            )
            .filter(|selected| selected.contains(CAPABILITY_TEAM_FINDER_LEADER_V1))
            .ok_or("Team Finder capability")?;
            owner.admit_progression_session(&mut admitted).await;
            owner.admit_loop_training(&mut admitted).await;
            let result = case(h, &owner, &mut admitted, &deps).await;
            drop(owner);
            drop(authority);
            drop(seal);
            drop(source);
            result
        })
        .await
    })?;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

#[test]
fn accepts_canonical_target_categories_and_refuses_invalid_listing_boundaries() -> TestResult {
    run_case("s14a_boundaries", async |h, owner, admitted, _| {
        // Crystal 201189f8 src/server/network/protocol/protocolgame.cpp:2979-3010
        // reads u16 levels and slots, a u8 vocation mask, and one target ID
        // for Boss/Quest or two u16 values for Hunt. Oteryn also requires
        // positive ordered levels, a nonempty mask and free slots <= capacity.
        let valid = encode_upsert(BASE_LISTING).map_err(debug)?;
        let overflow_u16: &[u8] = &[0x80, 0x80, 0x04];
        let invalid_fields = [
            (1, &[0][..]),
            (1, &[2][..]),
            (2, overflow_u16),
            (3, &[0][..]),
            (3, &[0x80, 0x02][..]),
            (4, &[0][..]),
            (4, overflow_u16),
            (5, &[2][..]),
            (5, overflow_u16),
            (6, &[2][..]),
            (8, &[0][..]),
            (8, &[2][..]),
            (8, &[4][..]),
            (9, overflow_u16),
        ];
        for (id, (field, value)) in (1..).zip(invalid_fields) {
            let mut payload = valid.clone();
            let field_index = payload
                .as_chunks::<2>()
                .0
                .iter()
                .position(|pair| pair[0] == field << 3)
                .ok_or("missing one-byte fixture field")?;
            let offset = field_index * 2 + 1;
            drop(payload.splice(offset..=offset, value.iter().copied()));
            assert_eq!(
                exchange(owner, admitted, id, &payload).await?,
                Some(CommandStatus::Rejected),
                "field {field} with encoded value {value:?}"
            );
            assert_eq!(listing(h).await?, None);
            assert_eq!(counts(h).await?, (0, 0));
        }
        let extra_area_id = u64::try_from(invalid_fields.len())? + 1;
        let mut extra_area = valid;
        extra_area.extend([10 << 3, 1]);
        assert_eq!(
            exchange(owner, admitted, extra_area_id, &extra_area).await?,
            Some(CommandStatus::Rejected)
        );
        assert_eq!(listing(h).await?, None);
        assert_eq!(counts(h).await?, (0, 0));

        let canonical_listings = [
            (BASE_LISTING, (1, 1, 1, 1, 1, false, 0, 1, 1, None)),
            (
                LeaderListing {
                    max_level: u16::MAX,
                    vocation_mask: u8::MAX,
                    slots: u16::MAX,
                    free_slots: u16::MAX,
                    party_members_join: true,
                    timestamp: u32::MAX,
                    target: TeamTarget::Hunt {
                        kind: 7,
                        area: u16::MAX,
                    },
                    ..BASE_LISTING
                },
                (
                    1,
                    65535,
                    255,
                    65535,
                    65535,
                    true,
                    4294967295,
                    2,
                    7,
                    Some(65535),
                ),
            ),
            (
                LeaderListing {
                    min_level: u16::MAX,
                    max_level: u16::MAX,
                    vocation_mask: 128,
                    free_slots: 0,
                    target: TeamTarget::Quest(u16::MAX),
                    ..BASE_LISTING
                },
                (65535, 65535, 128, 1, 0, false, 0, 3, 65535, None),
            ),
        ];
        for (id, (value, expected)) in (extra_area_id + 1..).zip(canonical_listings) {
            assert_eq!(
                exchange(owner, admitted, id, &encode_upsert(value).map_err(debug)?).await?,
                Some(CommandStatus::Accepted)
            );
            assert_eq!(listing(h).await?, Some(expected));
        }
        assert_eq!(counts(h).await?, (1, 3));
        Ok(())
    })
}

#[test]
fn leaves_upsert_unsettled_and_rolls_back_when_postgres_refuses_commit() -> TestResult {
    use crate::gameplay_transport::connection::FreshAdmissionAuthority;

    run_case("s14a_commit_failure", async |h, owner, admitted, _| {
        // The deferred constraint fires after the template, advertisement and
        // receipt writes, when the real owner tries to commit the transaction.
        sqlx::raw_sql(
            "
            CREATE SEQUENCE s14a_commit_attempt;
            CREATE FUNCTION s14a_refuse_commit() RETURNS trigger LANGUAGE plpgsql AS
            $$ BEGIN
                PERFORM nextval('s14a_commit_attempt');
                RAISE EXCEPTION 'S14a fixture refuses commit';
            END; $$;
            CREATE CONSTRAINT TRIGGER s14a_refuse_commit
            AFTER INSERT ON game_team_finder_leader_receipts
            DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION s14a_refuse_commit();
        ",
        )
        .execute(&h.pool)
        .await?;
        let payload = encode_upsert(BASE_LISTING).map_err(debug)?;
        assert_eq!(exchange(owner, admitted, 1, &payload).await?, None);
        assert!(
            sqlx::query_scalar::<_, bool>("SELECT is_called FROM s14a_commit_attempt")
                .fetch_one(&h.pool)
                .await?
        );
        assert_eq!(listing(h).await?, None);
        assert_eq!(counts(h).await?, (0, 0));

        sqlx::query("DROP TRIGGER s14a_refuse_commit ON game_team_finder_leader_receipts")
            .execute(&h.pool)
            .await?;
        super::maintain_ready(&h.root).await?;
        assert_eq!(
            owner
                .team_finder_leader(*admitted, 1, Some(BASE_LISTING))
                .await,
            Some(true)
        );
        assert_eq!(
            listing(h).await?,
            Some((1, 1, 1, 1, 1, false, 0, 1, 1, None))
        );
        assert_eq!(counts(h).await?, (1, 1));
        Ok(())
    })
}

#[test]
fn lost_upsert_ack_replays_once_without_replacing_or_reviving_the_advertisement() -> TestResult {
    use crate::foundation::AuthenticatedTransportRefV1;
    use crate::gameplay_transport::connection::{
        ControlLossResult, FreshAdmissionAuthority, ResumeAttempt,
    };

    run_case("s14a_lost_ack", async |h, owner, admitted, _| {
        let original = LeaderListing {
            target: TeamTarget::Quest(312),
            ..BASE_LISTING
        };
        let replacement = LeaderListing {
            target: TeamTarget::Boss(79),
            ..original
        };
        let command_id = admitted.continuity.next_command_id;
        let (mut server, mut client) = tokio::io::duplex(4096);
        let serve = serve_admitted(&mut server, *admitted, owner, IDLE_LIVENESS);
        let drop_ack = async {
            let applied_sequence = loop {
                let frame = read_frame(&mut client).await?;
                let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                if envelope.message_type() == MessageType::SnapshotCommit {
                    break envelope.server_sequence();
                }
            };
            let payload = encode_upsert(original).map_err(debug)?;
            write_frame(
                &mut client,
                &encode_client_command(
                    admitted.continuity.connection_generation,
                    &ClientCommandValue {
                        command_id,
                        command_type: COMMAND_TYPE_TEAM_FINDER_LEADER_UPSERT,
                        payload: &payload,
                    },
                )
                .map_err(debug)?,
            )
            .await?;
            // Leave the command result unread. The receipt becomes visible to
            // this independent connection only after the real owner's commit.
            while counts(h).await? != (1, 1) {
                tokio::task::yield_now().await;
            }
            drop(client);
            Ok::<_, Box<dyn std::error::Error>>(applied_sequence)
        };
        let (end, applied_sequence) =
            tokio::time::timeout(Duration::from_secs(30), fixture::join_two(serve, drop_ack))
                .await?;
        let applied_sequence = applied_sequence?;
        let ConnectionEnd::AdmittedThenDisconnected(lost) = end else {
            return Err(format!("lost acknowledgement connection ended {end:?}").into());
        };
        let expected = Some((1, 1, 1, 1, 1, false, 0, 3, 312, None));
        assert_eq!(listing(h).await?, expected);
        let revision: String =
            sqlx::query_scalar("SELECT xmin::text FROM game_team_finder_leader_listings")
                .fetch_one(&h.pool)
                .await?;
        let fence = owner
            .current_quest_fence(lost.game_session_id)
            .await
            .map_err(debug)?
            .ok_or("lost connection fence")?;
        assert!(owner.track_restored(
            lost.game_session_id,
            lost.runtime_actor.ok_or("lost connection actor")?,
            &crate::gameplay_transport::last_position::AdmissionPosition::FirstLogin,
            fence,
        ));
        assert_eq!(
            owner.lose_control(lost, Duration::ZERO, None).await,
            ControlLossResult::Recorded
        );
        assert_eq!(counts(h).await?, (1, 1));
        let token = super::house_transfer_fixtures::RecoverySource::token(92)?;
        let mut resumed = owner
            .resume(ResumeAttempt {
                game_session_id: lost.game_session_id,
                recovery_material: token.as_bytes(),
                transport: AuthenticatedTransportRefV1::decode(&[92; 16]).map_err(debug)?,
                last_applied_server_sequence: applied_sequence,
                supported_capabilities: lost.continuity.selected_capabilities.as_slice(),
            })
            .await
            .map_err(debug)?;
        assert_eq!(resumed.game_session_id, lost.game_session_id);
        assert_eq!(
            resumed.continuity.connection_generation,
            lost.continuity.connection_generation + 1
        );
        resumed.continuity.selected_capabilities = lost.continuity.selected_capabilities;
        assert_eq!(
            counts(h).await?,
            (0, 1),
            "successor generation retires the old advertisement"
        );

        // Exercise the cold owner receipt as well as the resumed wire. A live
        // ingress replay can answer from its retained frame without reading SQL.
        assert_eq!(
            owner
                .team_finder_leader(resumed, command_id, Some(replacement))
                .await,
            None
        );
        assert_eq!(
            owner
                .team_finder_leader(lost, command_id + 1, Some(replacement))
                .await,
            None
        );
        assert_eq!(
            owner
                .team_finder_leader(resumed, command_id, Some(original))
                .await,
            Some(true)
        );
        let payload = encode_upsert(original).map_err(debug)?;
        assert_eq!(
            exchange(owner, &mut resumed, command_id, &payload).await?,
            Some(CommandStatus::DuplicateReplay)
        );
        assert_eq!(listing(h).await?, expected);
        assert_eq!(counts(h).await?, (0, 1));

        super::party_skull_fixtures::logout(owner, &mut resumed).await?;
        // A former controller cannot replay or publish after durable logout.
        resumed.continuity.selected_capabilities = lost.continuity.selected_capabilities;
        assert_eq!(
            owner
                .team_finder_leader(resumed, command_id, Some(original))
                .await,
            None
        );
        assert_eq!(
            owner
                .team_finder_leader(resumed, command_id + 2, Some(replacement))
                .await,
            None
        );
        assert_eq!(listing(h).await?, expected);
        assert_eq!(counts(h).await?, (0, 1));
        assert_eq!(
            sqlx::query_scalar::<_, String>(
                "SELECT xmin::text FROM game_team_finder_leader_listings"
            )
            .fetch_one(&h.pool)
            .await?,
            revision,
        );
        Ok(())
    })
}

#[test]
fn control_database_role_cannot_commit_a_leader_advertisement() -> TestResult {
    use crate::gameplay_transport::connection::FreshAdmissionAuthority;

    run_case("s14a_wrong_role", async |h, owner, admitted, _| {
        // The fixture Root retains a single holder. Change its SQL role only;
        // the independent admin pool continues to observe committed rows.
        crate::gameplay_transport::fixture_checkout(h.root.checkout_semantic_pass())?
            .run(|holder, _| {
                Box::pin(async move {
                    sqlx::query("SET ROLE oteryn_game_control")
                        .execute(&mut **holder)
                        .await?;
                    let role: String = sqlx::query_scalar("SELECT current_user")
                        .fetch_one(&mut **holder)
                        .await?;
                    assert_eq!(role, "oteryn_game_control");
                    Ok(())
                })
            })
            .await?;
        let id = admitted.continuity.next_command_id;
        let outcome = owner
            .team_finder_leader(*admitted, id, Some(BASE_LISTING))
            .await;
        assert_eq!(outcome, None);
        assert_eq!(listing(h).await?, None);
        assert_eq!(counts(h).await?, (0, 0));
        Ok(())
    })
}

#[test]
fn expired_reconnect_grace_cannot_publish_a_leader_advertisement() -> TestResult {
    use crate::gameplay_transport::connection::FreshAdmissionAuthority;

    run_case("s14a_expired_grace", async |h, owner, admitted, deps| {
        // Model a recorded control loss with a deadline already in the past,
        // using the same fixture as the dispatch grace-expiry cases.
        let now = deps.loss(h, -1).await?;
        let expired: bool = sqlx::query_scalar(
            "SELECT session_state=1 AND original_grace_deadline < $1
             FROM game_durability_reconnect_sessions
             WHERE game_session_id=encode($2,'hex')::uuid",
        )
        .bind(now)
        .bind(admitted.game_session_id.as_bytes().as_slice())
        .fetch_one(&h.pool)
        .await?;
        assert!(expired);
        assert_eq!(
            owner
                .team_finder_leader(*admitted, 1, Some(BASE_LISTING))
                .await,
            None
        );
        assert_eq!(listing(h).await?, None);
        assert_eq!(counts(h).await?, (0, 0));
        Ok(())
    })
}

#[test]
fn failed_recovery_open_releases_sequencer_fixture() -> TestResult {
    super::fixture::run(Harness::verify_recovery_open_cleanup)
}

#[test]
fn failed_recovery_open_releases_bestiary_fixture() -> TestResult {
    super::fixture::run(crate::bestiary_postgres_harness::Harness::verify_recovery_open_cleanup)
}
