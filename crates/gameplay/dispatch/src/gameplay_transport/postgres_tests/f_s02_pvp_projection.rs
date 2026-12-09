//! Observer-relative PvP projection on a two-player Open PvP channel.
use super::appearance_change_postgres_fixtures::observer_visibility_tests as observer;
use super::fixture::{Harness, debug, id};
use super::house_transfer_fixtures::{RecoverySource, resume_same_session};
use super::party_membership_fixtures::{Step, read_live_frame, roundtrip};
use super::party_skull_fixtures::{check, icon_snapshot_revision};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::bestiary_postgres_harness::{configured_admin, runtime};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{
    CharacterId, CharacterLease, GameSessionId, MessageType, decode_wire_envelope,
};
use crate::gameplay_transport::{
    ComposedFreshAdmission,
    capabilities::SelectedCapabilities,
    connection::{
        AdmittedSession, ConnectionEnd, ControlLossResult, FirstEntryOutcome,
        FreshAdmissionAuthority, IDLE_LIVENESS, serve_admitted,
    },
    item_fence_of,
    tcp_tls::write_frame,
};
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, decode_command_result, encode_client_command,
    party::PartyDisposition,
    party_skull::{COMMAND_TYPE_PARTY_SKULL_QUERY, PvpStatus},
    world_spatial_entities::EntityRef,
};
use std::time::Duration;
use tokio::io::AsyncWriteExt;

const CHARACTERS: [u8; 2] = [41, 101];

#[test]
fn s02_expired_aggression_removes_only_the_incoming_yellow_skull() -> TestResult {
    run(
        "s02_expired_aggression_removes_only_the_incoming_yellow_skull",
        async |h, owner, admitted, targets| {
            // Crystal 201189f8 src/creatures/players/player.cpp:6322-6333, 7090-7117.
            // Yellow is relative to the victim, and disappears when the attack relation clears.
            // https://tibia.fandom.com/wiki/Skull_System#Yellow_Skull
            seed_aggression(h, targets).await?;
            check(owner, &mut admitted[0], &targets, &[0, 0], &[0, 0]).await?;
            check(owner, &mut admitted[1], &targets, &[0, 0], &[1, 0]).await?;
            for (session, incoming) in admitted.iter().zip([false, true]) {
                let mut observer = *session;
                select_pvp(owner, &mut observer)?;
                let active = owner.observe_pvp_status(observer).await?;
                assert_eq!(active.situations.len(), 1);
                assert_eq!(active.situations[0].incoming, incoming);
                assert!((1..=70_000).contains(&active.situations[0].remaining_ms));
            }

            // Retain the same row and exact actor placements. Only its deadline moves.
            sqlx::query(
                "UPDATE game_character_pvp_aggression
                 SET until_at=clock_timestamp()-interval '1 microsecond'",
            )
            .execute(&h.pool)
            .await?;
            check(owner, &mut admitted[1], &targets, &[0, 0], &[0, 0]).await?;
            let mut target = admitted[1];
            select_pvp(owner, &mut target)?;
            assert!(
                owner
                    .observe_pvp_status(target)
                    .await?
                    .situations
                    .is_empty()
            );
            Ok(())
        },
    )
}

#[test]
fn s02_public_skull_takes_precedence_over_incoming_aggression_and_party_green() -> TestResult {
    run(
        "s02_public_skull_takes_precedence_over_incoming_aggression_and_party_green",
        async |h, owner, admitted, targets| {
            // Crystal 201189f8 src/creatures/players/player.cpp:7095-7117.
            // A public skull wins before consulting observer-relative marks.
            let invited = roundtrip(owner, &mut admitted[0], &[Step::Invite(targets[1])]).await?;
            assert_eq!(invited[0].disposition, PartyDisposition::Ok);
            let accepted = roundtrip(owner, &mut admitted[1], &[Step::Query, Step::Accept]).await?;
            assert_eq!(accepted[1].disposition, PartyDisposition::Ok);
            check(owner, &mut admitted[1], &targets, &[4, 3], &[2, 2]).await?;
            seed_aggression(h, targets).await?;
            sqlx::query(
                "UPDATE game_character_pvp_state
                 SET white_skull_until=clock_timestamp()+interval '60 seconds',revision=revision+1
                 WHERE character_id=encode($1,'hex')::uuid",
            )
            .bind(id(CHARACTERS[0]).as_slice())
            .execute(&h.pool)
            .await?;
            check(owner, &mut admitted[1], &targets, &[4, 3], &[3, 2]).await
        },
    )
}

#[test]
fn s02_resume_after_lost_pvp_reply_observes_new_leader_and_expired_status() -> TestResult {
    run(
        "s02_resume_after_lost_pvp_reply_observes_new_leader_and_expired_status",
        async |h, owner, admitted, targets| {
            let invited = roundtrip(owner, &mut admitted[1], &[Step::Invite(targets[0])]).await?;
            assert_eq!(invited[0].disposition, PartyDisposition::Ok);
            let accepted = roundtrip(owner, &mut admitted[0], &[Step::Query, Step::Accept]).await?;
            assert_eq!(accepted[1].disposition, PartyDisposition::Ok);

            let mut original = admitted[0];
            owner.admit_progression_session(&mut original).await;
            let fence = owner
                .current_quest_fence(original.game_session_id)
                .await
                .map_err(debug)?
                .ok_or("reconnect fence")?;
            assert!(owner.track_restored(
                original.game_session_id,
                original.runtime_actor.ok_or("actor")?,
                &crate::gameplay_transport::last_position::AdmissionPosition::FirstLogin,
                fence,
            ));
            seed_aggression(h, targets).await?;
            select_pvp(owner, &mut original)?;
            let (lost, reply) = status_over_wire(owner, original).await?;
            assert_eq!(reply.situations.len(), 1);
            assert!(!reply.situations[0].incoming);
            // The transport proxy discarded the result. No client sequence acknowledgement
            // reached the serving connection, and the replacement resumes from sequence zero.
            assert_eq!(
                lost.continuity.next_command_id,
                original.continuity.next_command_id + 1
            );
            let before = party_revision(h).await?;
            let result = roundtrip(
                owner,
                &mut admitted[1],
                &[Step::Query, Step::Pass(id(CHARACTERS[0]))],
            )
            .await?;
            assert_eq!(result[1].disposition, PartyDisposition::Ok);
            assert_eq!(party_revision(h).await?, before + 1);
            sqlx::query(
                "UPDATE game_character_pvp_aggression
                 SET until_at=clock_timestamp()-interval '1 microsecond'",
            )
            .execute(&h.pool)
            .await?;
            assert_eq!(
                owner
                    .lose_control_for_cause(lost, Duration::ZERO, None)
                    .await,
                ControlLossResult::Recorded,
            );
            let token = RecoverySource::token(72)?;
            let mut resumed =
                resume_same_session(owner, lost.game_session_id, &token, 72, &[6, 42, 134]).await?;
            assert_eq!(
                resumed.continuity.connection_generation,
                lost.continuity.connection_generation + 1
            );
            assert_eq!(resumed.runtime_actor, lost.runtime_actor);
            assert!(matches!(
                owner.observe_pvp_status(lost).await,
                Err(crate::durability::DurabilityError::Unavailable)
            ));
            check(owner, &mut resumed, &targets, &[4, 3], &[2, 2]).await?;
            let (_, newest) = status_over_wire(owner, resumed).await?;
            assert!(newest.situations.is_empty());
            assert_eq!(party_revision(h).await?, before + 1);
            Ok(())
        },
    )
}

async fn party_revision(h: &Harness) -> TestResult<i64> {
    Ok(
        sqlx::query_scalar("SELECT revision::bigint FROM game_parties")
            .fetch_one(&h.pool)
            .await?,
    )
}

fn select_pvp(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    session: &mut AdmittedSession,
) -> TestResult {
    session.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[6, 42, 134])
            .ok_or("party skull offer")?;
    Ok(())
}

async fn status_over_wire(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult<(AdmittedSession, PvpStatus)> {
    let generation = admitted.continuity.connection_generation;
    let command_id = admitted.continuity.next_command_id;
    let (mut server, mut client) = tokio::io::duplex(32_768);
    let serve = async move { serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await };
    let drive = async move {
        icon_snapshot_revision(&mut client, generation).await?;
        let frame = encode_client_command(
            generation,
            &ClientCommandValue {
                command_id,
                command_type: COMMAND_TYPE_PARTY_SKULL_QUERY,
                payload: &[8, 1],
            },
        )
        .map_err(debug)?;
        write_frame(&mut client, &frame).await?;
        loop {
            let frame = read_live_frame(&mut client, generation).await?;
            let env = decode_wire_envelope(&frame).map_err(debug)?;
            assert_eq!(env.connection_generation(), generation);
            match env.message_type() {
                MessageType::CommandResult => {
                    let reply = decode_command_result(env.payload()).map_err(debug)?;
                    assert_eq!(reply.command_id, command_id);
                    assert_eq!(reply.status, CommandStatus::Accepted);
                    let status = PvpStatus::decode(reply.payload).map_err(debug)?;
                    client.shutdown().await?;
                    return TestResult::Ok(status);
                }
                MessageType::ProtocolError => return Err("PvP status protocol error".into()),
                _ => {}
            }
        }
    };
    let (end, status) = tokio::time::timeout(Duration::from_secs(15), async {
        tokio::join!(Box::pin(serve), Box::pin(drive))
    })
    .await?;
    let ConnectionEnd::AdmittedThenDisconnected(ended) = end else {
        return Err(format!("PvP status connection: {end:?}").into());
    };
    Ok((ended, status?))
}

fn run(
    name: &'static str,
    body: impl for<'a, 'f, 's> AsyncFnOnce(
        &Harness,
        &ComposedFreshAdmission<'a, 'f, 's>,
        &mut [AdmittedSession; 2],
        [EntityRef; 2],
    ) -> TestResult
    + Send
    + 'static,
) -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            runtime()
                .map_err(|error| error.to_string())?
                .block_on(async {
                    let mut h =
                        Harness::create_with_admission_seed(admin, "s02_projection", false, false)
                            .await?;
                    let result = scenario(&mut h, body).await;
                    h.cleanup().await?;
                    result?;
                    println!("POSTGRES_CASE_COMPLETED {name}");
                    TestResult::Ok(())
                })
                .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "PvP projection thread panicked")??;
    Ok(())
}

async fn scenario(
    h: &mut Harness,
    body: impl for<'a, 'f, 's> AsyncFnOnce(
        &Harness,
        &ComposedFreshAdmission<'a, 'f, 's>,
        &mut [AdmittedSession; 2],
        [EntityRef; 2],
    ) -> TestResult,
) -> TestResult {
    prepare_current_session(h).await?;
    h.seed_pvp_target().await?;
    observer::admit(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let deps = Dependencies::new()?;
    let evidence = RecoverySource::start(h).await?;
    let mut owner = deps.owner(h, &authority);
    owner.evidence = &evidence.evidence;
    let mut source = deps.admitted;
    let second_session = GameSessionId::decode(&id(110)).map_err(debug)?;
    {
        let mut channel = deps.runtime.lock().await;
        channel
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        channel
            .bind_attacker_lease(
                deps.actor,
                source.game_session_id,
                CharacterLease::new(CharacterId::decode(&id(41)).map_err(debug)?, 2)
                    .map_err(debug)?,
            )
            .map_err(debug)?;
    }
    deps.initialize(&owner).await;
    let peer = observer::initialize(&deps, &owner).await?;
    sqlx::query(
        "INSERT INTO game_control_field_policy_grants VALUES(session_user,encode($1,'hex')::uuid,'policy-1')",
    )
    .bind(source.world_id.as_bytes().as_slice()).execute(&h.pool).await?;
    sqlx::query(
        "INSERT INTO game_spell_field_world_policies
         (world_id,world_policy_revision,world_type,protection_level,in_fight_ms,source_pin,control_role,decision_identity)
         VALUES(encode($1,'hex')::uuid,'policy-1',2,8,60000,'99902524e052f37574194466c2949c576e4ab269',session_user,'s02-projection')",
    )
    .bind(source.world_id.as_bytes().as_slice()).execute(&h.pool).await?;

    source.first_entry = FirstEntryOutcome::Positioned;
    source.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[6, 42])
            .ok_or("party offer")?;
    let mut admitted = [
        source,
        AdmittedSession {
            game_session_id: second_session,
            runtime_actor: Some(peer),
            controller: None,
            ..source
        },
    ];
    let store = FreshAdmissionStore::from_root(h.root.clone());
    for session in &mut admitted {
        session.item_fence =
            item_fence_of(store.current_session_at(session.game_session_id).await?.0);
        assert!(session.item_fence.is_some());
    }
    let published = owner
        .observe_visible_entities(deps.actor)
        .await
        .ok_or("spatial view")?;
    let entity = |identity| {
        published
            .entities
            .iter()
            .find(|entry| entry.identity == identity)
            .map(|entry| EntityRef {
                identity,
                generation: entry.generation,
            })
            .ok_or("player absent from visibility")
    };
    let targets = [
        entity(deps.actor.placement_identity())?,
        entity(peer.placement_identity())?,
    ];
    body(h, &owner, &mut admitted, targets).await
}

async fn seed_aggression(h: &Harness, targets: [EntityRef; 2]) -> TestResult {
    let [attacker, target] = CHARACTERS.map(id);
    sqlx::query(
        "INSERT INTO game_character_pvp_state(character_id,world_id)
         SELECT character_id,world_id FROM game_character_roots
         WHERE character_id IN(encode($1,'hex')::uuid,encode($2,'hex')::uuid)
         ON CONFLICT DO NOTHING",
    )
    .bind(attacker.as_slice())
    .bind(target.as_slice())
    .execute(&h.pool)
    .await?;
    sqlx::query(
        "INSERT INTO game_character_pvp_aggression
         (attacker,target,until_at,scope_generation,attacker_placement,target_placement)
         VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,clock_timestamp()+interval '70 seconds',1,$3,$4)",
    )
    .bind(attacker.as_slice()).bind(target.as_slice())
    .bind(targets[0].identity.as_slice()).bind(targets[1].identity.as_slice())
    .execute(&h.pool).await?;
    Ok(())
}
