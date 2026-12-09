use super::cyclopedia_fixtures::support::exchange;
use super::fixture::{Harness, id, run};
use super::{Dependencies, TestResult, debug, prepare_current_session, reset};
use crate::gameplay_transport::capabilities::{OfferedCapability, SelectedCapabilities};
use crate::gameplay_transport::connection::FirstEntryOutcome;
use oteryn_protocol_oteryn::CommandStatus;
use oteryn_protocol_oteryn::cyclopedia_character::{
    Badge, CAPABILITY_CYCLOPEDIA_CHARACTER_V1, COMMAND_TYPE_CYCLOPEDIA_BADGES as BADGES,
    badge_visibility as wire,
};

#[test]
fn badge_visibility_refuses_invalid_edits_without_writing() -> TestResult {
    run_case(
        "badge_visibility_refuses_invalid_edits_without_writing",
        refusals,
    )
}

fn run_case(name: &str, scenario: fn() -> TestResult) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || scenario().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| format!("{name} panicked"))??;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

fn refusals() -> TestResult {
    run(async |admin| {
        reset();
        let h = Harness::create_with_admission_seed(admin, "p12b_refusals", true, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        deps.runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        let owner = deps.owner(&h, &authority);
        deps.initialize(&owner).await;
        let current =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(deps.admitted.game_session_id)
                .await?
                .0;
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = crate::gameplay_transport::item_fence_of(current);

        loyalty(&h, 101, 1).await?;

        let badge = Badge::TibiaLoyalistGrade1;
        let hide = wire::Request::Set {
            badge,
            public: false,
        }
        .encode();
        assert_eq!(
            exchange(&owner, &mut admitted, 1, BADGES, &hide).await?,
            (CommandStatus::Rejected, vec![]),
            "an unnegotiated badge edit"
        );

        admitted.continuity.selected_capabilities = badge_capability()?;
        let query = wire::Request::Query(None).encode();
        let (status, original) = exchange(&owner, &mut admitted, 2, BADGES, &query).await?;
        assert_eq!(status, CommandStatus::Accepted);
        let reply = wire::Reply::decode(&original).map_err(debug)?;
        assert!(reply.earned.contains(&badge));
        assert!(reply.hidden.is_empty());

        let mut malformed = hide.clone();
        malformed.push(0);
        assert_eq!(
            exchange(&owner, &mut admitted, 3, BADGES, &malformed).await?,
            (CommandStatus::Rejected, vec![]),
            "a visibility edit with trailing bytes"
        );

        let live_fence = admitted.item_fence.ok_or("badge fence")?;
        admitted.item_fence = Some(
            crate::durability::item_transfer::CurrentCharacterItemFence {
                character_lease_generation: live_fence.character_lease_generation - 1,
                ..live_fence
            },
        );
        assert_eq!(
            exchange(&owner, &mut admitted, 4, BADGES, &hide).await?,
            (CommandStatus::Rejected, vec![]),
            "a visibility edit carrying an older character lease"
        );

        admitted.item_fence = Some(
            crate::durability::item_transfer::CurrentCharacterItemFence {
                connection_generation: crate::foundation::ConnectionGeneration::new(
                    live_fence.connection_generation.get() + 1,
                )
                .map_err(debug)?,
                ..live_fence
            },
        );
        assert!(
            owner
                .cyclopedia_character_wire(admitted, 5, BADGES, &hide)
                .await
                .is_err(),
            "the badge handler refuses a fence from a different connection generation"
        );

        admitted.item_fence = Some(live_fence);
        assert_eq!(
            exchange(&owner, &mut admitted, 5, BADGES, &query).await?,
            (CommandStatus::Accepted, original)
        );
        let edits: (i64, i64) = sqlx::query_as(
            "SELECT (SELECT count(*) FROM game_account_badge_visibility), (SELECT count(*) FROM game_account_badge_visibility_receipts)",
        ).fetch_one(&h.pool).await?;
        assert_eq!(edits, (0, 0));
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

fn badge_capability() -> TestResult<SelectedCapabilities> {
    let capability = CAPABILITY_CYCLOPEDIA_CHARACTER_V1;
    SelectedCapabilities::select(
        &[OfferedCapability {
            id: capability,
            requires: &[],
        }],
        &[capability],
    )
    .ok_or_else(|| "badge capability".into())
}

async fn consent(h: &Harness) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_vip_consents(account_id,world_id,inviter_character_id,character_id,consent,invite_expires_at) SELECT account_id,world_id,character_id,encode($2,'hex')::uuid,2,now()+interval '1 day' FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid")
        .bind(id(super::chat_world_fixture::RECIPIENT).as_slice())
        .bind(id(41).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

async fn loyalty(h: &Harness, points: i64, revision: i64) -> TestResult {
    sqlx::query("INSERT INTO game_account_loyalty_projections(account_id,loyalty_points,platform_revision) SELECT account_id,$2,$3 FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid ON CONFLICT (account_id) DO UPDATE SET loyalty_points=EXCLUDED.loyalty_points,platform_revision=EXCLUDED.platform_revision")
        .bind(id(41).as_slice()).bind(points).bind(revision).execute(&h.pool).await?;
    Ok(())
}

#[test]
fn badge_visibility_lost_hide_reply_replays_after_reconnect_and_show() -> TestResult {
    run_case(
        "badge_visibility_lost_hide_reply_replays_after_reconnect_and_show",
        lost_reply,
    )
}

fn lost_reply() -> TestResult {
    use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session};
    use crate::durability::fresh_admission::FreshAdmissionStore;
    use crate::gameplay_transport::connection::ResumeAttempt;

    run(async |admin| {
        reset();
        let h = Harness::create_with_admission_seed(admin, "p12b_lost_reply", true, false).await?;
        let recovery = RecoverySource::start(&h).await?;
        prepare_owned_session(&h).await?;
        let (peer_node, peer_deps) = super::chat_world_fixture::admit_second_node(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        let mut owner = deps.owner(&h, &authority);
        owner.evidence = &recovery.evidence;
        let store = FreshAdmissionStore::from_root(h.root.clone());
        let session = deps.admitted.game_session_id;
        let current = store.current_session(session).await?;
        {
            let mut runtime = deps.runtime.lock().await;
            runtime
                .initialize_first_entry_position(deps.actor)
                .map_err(debug)?;
            runtime
                .bind_attacker_lease(deps.actor, session, current.current_character_lease())
                .map_err(debug)?;
        }
        deps.initialize(&owner).await;
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
        admitted.continuity.selected_capabilities = badge_capability()?;
        consent(&h).await?;
        loyalty(&h, 1001, 1).await?;

        let badge = Badge::TibiaLoyalistGrade1;
        let hide = wire::Request::Set {
            badge,
            public: false,
        }
        .encode();
        let show = wire::Request::Set {
            badge,
            public: true,
        }
        .encode();
        let before_hide = admitted.continuity.server_sequence;
        // Drop the reply at the client boundary, before advancing its applied sequence.
        drop(
            super::cyclopedia_fixtures::support::exchange_frame(
                &owner,
                &mut admitted,
                1,
                BADGES,
                &hide,
            )
            .await?,
        );
        type VisibilityReceipt = (String, Vec<u8>, Vec<u8>);
        let writes = async || -> TestResult<Vec<VisibilityReceipt>> {
            Ok(sqlx::query_as("SELECT command_id::text,request,result FROM game_account_badge_visibility_receipts WHERE game_session_id=encode($1,'hex')::uuid ORDER BY command_id")
                .bind(session.as_bytes().as_slice()).fetch_all(&h.pool).await?)
        };
        let original = writes().await?;
        let [(command, request, hide_reply)] = original.as_slice() else {
            return Err("expected exactly one committed hide receipt".into());
        };
        assert_eq!(command, "1");
        assert_eq!(request, &hide);
        assert_eq!(
            wire::Reply::decode(hide_reply).map_err(debug)?.hidden,
            [badge]
        );

        let peer = peer_deps.owner_from(&h.root, &peer_node, &authority);
        peer_deps.initialize(&peer).await;
        let mut viewer = peer_deps.admitted;
        viewer.continuity.selected_capabilities = badge_capability()?;
        let target = wire::Request::Query(Some(id(41))).encode();
        assert_eq!(
            exchange(&peer, &mut viewer, 1, BADGES, &target).await?,
            (CommandStatus::Accepted, vec![0xf0, 1, 7, 0])
        );
        assert_eq!(hide_reply, &[0xf0, 2, 6, 7, 1, 6]);

        assert_eq!(
            owner
                .lose_control_for_cause(admitted, std::time::Duration::ZERO, None)
                .await,
            crate::gameplay_transport::connection::ControlLossResult::Recorded
        );
        let token = RecoverySource::token(88)?;
        let mut resumed = owner
            .resume_session(ResumeAttempt {
                game_session_id: session,
                recovery_material: token.as_bytes(),
                transport: crate::foundation::AuthenticatedTransportRefV1::decode(&[88; 16])
                    .map_err(debug)?,
                last_applied_server_sequence: before_hide,
                supported_capabilities: admitted.continuity.selected_capabilities.as_slice(),
            })
            .await
            .map_err(debug)?;
        assert_eq!(resumed.game_session_id, session);
        assert_eq!(
            resumed.continuity.connection_generation,
            admitted.continuity.connection_generation + 1
        );
        let (status, shown) = exchange(&owner, &mut resumed, 2, BADGES, &show).await?;
        assert_eq!(status, CommandStatus::Accepted);
        assert!(
            wire::Reply::decode(&shown)
                .map_err(debug)?
                .hidden
                .is_empty()
        );

        // The transport retains only its latest result, so recover the earlier
        // acknowledgement from the durable edit owner using the resumed fence.
        let recovered = h
            .root
            .account_badge_visibility(
                &authority,
                &h.node,
                resumed.item_fence.ok_or("resumed badge fence")?,
                1,
                wire::Request::Set {
                    badge,
                    public: false,
                },
            )
            .await
            .map_err(debug)?;
        assert_eq!(recovered.encode().map_err(debug)?, *hide_reply);
        let (status, public) = exchange(&peer, &mut viewer, 2, BADGES, &target).await?;
        assert_eq!(status, CommandStatus::Accepted);
        let public = wire::Reply::decode(&public).map_err(debug)?;
        assert!(public.earned.contains(&badge));
        assert!(public.hidden.is_empty());
        assert_eq!(
            writes().await?,
            [original[0].clone(), ("2".into(), show, shown),]
        );
        drop(peer);
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

#[test]
fn badge_visibility_publishes_exact_ids_in_order_at_qualification_boundaries() -> TestResult {
    run_case(
        "badge_visibility_publishes_exact_ids_in_order_at_qualification_boundaries",
        qualification_boundaries,
    )
}

fn qualification_boundaries() -> TestResult {
    run(async |admin| {
        reset();
        let h = Harness::create_with_admission_seed(admin, "p12b_boundaries", true, false).await?;
        prepare_current_session(&h).await?;
        let (peer_node, peer_deps) = super::chat_world_fixture::admit_second_node(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        deps.runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        let owner = deps.owner(&h, &authority);
        deps.initialize(&owner).await;
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        let store =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone());
        admitted.item_fence = crate::gameplay_transport::item_fence_of(
            store.current_session(admitted.game_session_id).await?,
        );
        admitted.continuity.selected_capabilities = badge_capability()?;
        let peer = peer_deps.owner_from(&h.root, &peer_node, &authority);
        peer_deps.initialize(&peer).await;
        let mut viewer = peer_deps.admitted;
        viewer.continuity.selected_capabilities = badge_capability()?;
        consent(&h).await?;

        // Deliberately query from both perspectives. The owner refreshes the awards,
        // and the consenting viewer receives the public list stored by that refresh.
        let own = wire::Request::Query(None).encode();
        let target = wire::Request::Query(Some(id(41))).encode();
        let ids = |reply: Vec<u8>| -> TestResult<Vec<u8>> {
            let decoded = wire::Reply::decode(&reply).map_err(debug)?;
            assert!(decoded.hidden.is_empty());
            Ok(decoded.earned.into_iter().map(Badge::id).collect())
        };

        // Crystal 201189f8 src/game/game.cpp:294-298 lists the age grades.
        // Oteryn's account-age rule measures calendar years from the UUIDv7 timestamp.
        let fence = admitted.item_fence.ok_or("badge fence")?;
        for (index, years) in [1_i32, 5, 10, 15, 20].into_iter().enumerate() {
            let anniversary = sqlx::query_scalar::<_, i64>(
                "SELECT (extract(epoch FROM (to_timestamp((('x'||lpad(substr(replace(account_id::text,'-',''),1,12),16,'0'))::bit(64)::bigint)/1000.0) + make_interval(years => $2))) * 1000)::bigint FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid",
            ).bind(id(41).as_slice()).bind(years).fetch_one(&h.pool).await?;
            for (instant, count) in [(anniversary - 1, index), (anniversary, index + 1)] {
                let earned = h
                    .root
                    .refresh_account_badges(&authority, &h.node, fence, instant)
                    .await
                    .map_err(debug)?;
                let actual: Vec<_> = earned.into_iter().map(Badge::id).collect();
                assert_eq!(
                    actual,
                    (1..=u8::try_from(count)?).collect::<Vec<_>>(),
                    "{years}-year grade at {instant}"
                );
            }
        }

        let mut command = 0;
        let mut expected: Vec<u8> = (1..=5).collect();
        // Crystal 201189f8 src/game/game.cpp:300-306 lists loyalty and total-level grades.
        // Global descriptions use “more than” for both: https://tibia.fandom.com/wiki/Badges
        for (threshold, badge) in [(100, 6), (1000, 7), (5000, 8)] {
            for points in [threshold - 1, threshold, threshold + 1] {
                command += 1;
                loyalty(&h, points, i64::try_from(command)?).await?;
                if points > threshold {
                    expected.push(badge);
                }
                let (status, reply) =
                    exchange(&owner, &mut admitted, command, BADGES, &own).await?;
                assert_eq!(status, CommandStatus::Accepted);
                assert_eq!(ids(reply)?, expected, "loyalty points = {points}");
                let (status, reply) =
                    exchange(&peer, &mut viewer, command, BADGES, &target).await?;
                assert_eq!(status, CommandStatus::Accepted);
                assert_eq!(
                    ids(reply)?,
                    expected,
                    "public badge order at {points} loyalty points"
                );
            }
        }
        // Keep both characters below the threshold when their total first exceeds it.
        let sibling_level = 42;
        seed_progression(&h.pool, 59, sibling_level).await?;
        for (threshold, badge) in [(500, 9), (1000, 10), (2000, 11)] {
            for level in [threshold - 1, threshold, threshold + 1] {
                command += 1;
                set_level(&h.pool, 41, level - sibling_level).await?;
                if level > threshold {
                    expected.push(badge);
                }
                let (status, reply) =
                    exchange(&owner, &mut admitted, command, BADGES, &own).await?;
                assert_eq!(status, CommandStatus::Accepted);
                assert_eq!(ids(reply)?, expected, "total character level = {level}");
                let (status, reply) =
                    exchange(&peer, &mut viewer, command, BADGES, &target).await?;
                assert_eq!(status, CommandStatus::Accepted);
                assert_eq!(
                    ids(reply)?,
                    expected,
                    "public badge order at total level {level}"
                );
            }
        }
        // Crystal 201189f8 src/game/game.cpp:308-310 lists the class grades.
        // Global uses four original vocations and adds Extended Master Class and
        // Enlightened Student for Monk. https://tibia.fandom.com/wiki/Badges
        let players = [
            (60, "elder_druid"),
            (61, "elite_knight"),
            (62, "royal_paladin"),
            (63, "master_sorcerer"),
            (64, "exalted_monk"),
        ];
        for (character, vocation) in players {
            seed_progression(&h.pool, character, 1).await?;
            let mut tx = h.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role = replica")
                .execute(&mut *tx)
                .await?;
            sqlx::query("INSERT INTO game_character_build_state(character_id,vocation,magic_level,mana_spent,fist_level,fist_tries,club_level,club_tries,sword_level,sword_tries,axe_level,axe_tries,distance_level,distance_tries,shielding_level,shielding_tries,fishing_level,fishing_tries,committed_character_revision,last_build_occurrence_id) VALUES(encode($1,'hex')::uuid,$2,0,0,10,0,10,0,10,0,10,0,10,0,10,0,10,0,2,encode($1,'hex')::uuid)")
                .bind(id(character).as_slice()).bind(vocation).execute(&mut *tx).await?;
            tx.commit().await?;
        }
        for (level, class, extended, monk) in
            [(100, 12, 22, 25), (250, 13, 23, 26), (500, 14, 24, 27)]
        {
            for character in [60, 61, 62] {
                set_level(&h.pool, character, level).await?;
            }
            set_level(&h.pool, 63, level - 1).await?;
            set_level(&h.pool, 64, level - 1).await?;
            for (step, awards) in [
                (&[][..], &[][..]),
                (&[(64, level)][..], &[monk][..]),
                (&[(64, level - 1), (63, level)][..], &[class][..]),
                (&[(64, level)][..], &[extended][..]),
            ] {
                for &(character, at_level) in step {
                    set_level(&h.pool, character, at_level).await?;
                }
                expected.extend_from_slice(awards);
                expected.sort_unstable();
                command += 1;
                let (status, reply) =
                    exchange(&owner, &mut admitted, command, BADGES, &own).await?;
                assert_eq!(status, CommandStatus::Accepted);
                assert_eq!(
                    ids(reply)?,
                    expected,
                    "vocation grade {level}, raised {step:?}"
                );
                let (status, reply) =
                    exchange(&peer, &mut viewer, command, BADGES, &target).await?;
                assert_eq!(status, CommandStatus::Accepted);
                assert_eq!(
                    ids(reply)?,
                    expected,
                    "public vocation grade {level}, raised {step:?}"
                );
            }
        }
        drop(peer);
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

async fn seed_progression(pool: &sqlx::PgPool, character: u8, level: i64) -> TestResult {
    super::fixture::pvp_source_death_fixture::seed_root(pool, 41, character, 42).await?;
    let mut tx = pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_character_progression_state VALUES(encode($1,'hex')::uuid,1,$2,0,'profile-1','ruleset-1','content-1','simulation-1','evidence-1','declaration-1','policy-1','reward-1')")
        .bind(id(character).as_slice()).bind(level).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

async fn set_level(pool: &sqlx::PgPool, character: u8, level: i64) -> TestResult {
    let mut tx = pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE game_character_progression_state SET level=$2 WHERE character_id=encode($1,'hex')::uuid")
        .bind(id(character).as_slice()).bind(level).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}
