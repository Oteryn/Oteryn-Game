use super::TestResult;
use super::add0023_cast_fixtures::{self, Case};
use super::autowalk_fixtures::{read, send};
use super::fixture::{Harness, debug, id, join_two};
use super::house_transfer_fixtures::RecoverySource;
use crate::foundation::{
    AuthenticatedTransportRefV1, ExactActorRef, FoundationProtocolError, MessageType,
    decode_wire_envelope,
};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, ControlLossResult, FreshAdmissionAuthority, IDLE_LIVENESS,
    ResumeAttempt, serve_admitted,
};
use crate::gameplay_transport::tcp_tls::write_frame;
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, actor_spell, decode_command_result, decode_protocol_error,
    decode_state_delta, encode_client_command, presentation as wire,
};
use std::{num::NonZeroU32, time::Duration};
use tokio::io::{AsyncWriteExt, DuplexStream};

#[test]
fn refused_damaging_cast_does_not_publish_a_combat_cue() -> TestResult {
    scenario(Case::Refused)
}

#[test]
fn lost_cast_ack_resumes_without_new_damage_or_cues_and_fences_stale_replay() -> TestResult {
    scenario(Case::LostAck)
}

#[test]
fn rolled_back_cast_commit_publishes_no_damage_or_success_cues() -> TestResult {
    scenario(Case::CommitFailure)
}

fn scenario(case: Case) -> TestResult {
    add0023_cast_fixtures::scenario(case, async move |h, owner, admitted, spell, requested| {
        drive(case, h, owner, admitted, spell, requested).await
    })
}

async fn drive(
    case: Case,
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    spell: NonZeroU32,
    requested: Vec<u32>,
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("caster")?;
    let intent = actor_spell::SpellCastIntent {
        spell,
        aim_at_target: true,
        target: actor_spell::SpellTarget::Position(actor_spell::SpellTargetPosition {
            x: 2,
            y: 12,
            floor: 7,
        }),
    };
    let refused = actor_spell::encode_aimed_spell_cast_intent(&actor_spell::AimedSpellCastIntent {
        intent: actor_spell::SpellCastIntent {
            aim_at_target: false,
            ..intent
        },
        aim_mode: Some(actor_spell::SpellAimMode::Cursor),
    })
    .map_err(debug)?;
    if case == Case::LostAck {
        lost_ack(
            h,
            owner,
            admitted,
            &actor_spell::encode_spell_cast_intent(&intent),
        )
        .await?;
        eprintln!(
            "POSTGRES_CASE_COMPLETED lost_cast_ack_resumes_without_new_damage_or_cues_and_fences_stale_replay"
        );
        return Ok(());
    }
    if case == Case::CommitFailure {
        failed_commit(
            h,
            owner,
            admitted,
            &actor_spell::encode_spell_cast_intent(&intent),
        )
        .await?;
        eprintln!(
            "POSTGRES_CASE_COMPLETED rolled_back_cast_commit_publishes_no_damage_or_success_cues"
        );
        return Ok(());
    }
    assert_eq!(
        actor_spell::decode_spell_cast_intent_selected(&requested, &refused).map_err(debug)?,
        intent,
    );
    fill_pvp_aggression(h, owner, actor).await?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let driving = async {
        snapshot(&mut client).await?;
        let first = admitted.continuity.next_command_id;
        send(
            &mut client,
            first,
            actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
            &refused,
        )
        .await?;
        let mut cues = Vec::new();
        result(&mut client, first, CommandStatus::Rejected, &mut cues).await?;
        // A subsequent command brackets the presentation refresh after the first result.
        send(
            &mut client,
            first + 1,
            actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
            &refused,
        )
        .await?;
        result(&mut client, first + 1, CommandStatus::Rejected, &mut cues).await?;
        client.shutdown().await?;
        loop {
            match read(&mut client).await {
                Ok(frame) => {
                    let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                    if envelope.message_type() == MessageType::StateDelta {
                        collect_cues(envelope.payload(), &mut cues)?;
                    }
                }
                Err(error)
                    if error
                        .downcast_ref::<std::io::Error>()
                        .is_some_and(|error| error.kind() == std::io::ErrorKind::UnexpectedEof) =>
                {
                    break;
                }
                Err(error) => return Err(error),
            }
        }
        Ok::<_, Box<dyn std::error::Error>>(cues)
    };
    let serving = async {
        let end = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await;
        drop(server);
        end
    };
    let (_, cues) =
        tokio::time::timeout(Duration::from_secs(40), join_two(serving, driving)).await?;
    let cues = cues?;
    let damage: Vec<i32> =
        sqlx::query_scalar("SELECT damage FROM game_character_pvp_harm ORDER BY ordinal")
            .fetch_all(&h.pool)
            .await?;
    let staged_harm: bool = sqlx::query_scalar("SELECT is_called FROM add0023_staged_harm")
        .fetch_one(&h.pool)
        .await?;
    assert!(staged_harm, "refused cast must reach the PvP harm writer");
    assert!(
        damage.is_empty(),
        "refused cast committed damage: {damage:?}"
    );
    assert!(
        cues.is_empty(),
        "refused cast published presentation: {cues:?}"
    );
    eprintln!("POSTGRES_CASE_COMPLETED refused_damaging_cast_does_not_publish_a_combat_cue");
    Ok(())
}

// The late PvP write refuses a new aggression entry after staging the damage and cues.
async fn fill_pvp_aggression(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
) -> TestResult {
    let scope = owner
        .runtime
        .lock()
        .await
        .binding()
        .scope_generation()
        .get()
        .to_string();
    let count = sqlx::query(
        "WITH peers AS (
            INSERT INTO game_character_roots
                (character_id,account_id,world_id,lifecycle,character_revision,profile_revision,
                 ruleset_revision,content_revision,starter_template_revision,name,sex,creation_vocation)
            SELECT ('f0000000-0000-7000-8000-' || lpad(n::text,12,'0'))::uuid,
                   account_id,world_id,1,1,profile_revision,ruleset_revision,content_revision,
                   starter_template_revision,'Fixture Peer ' || chr(65+(n-1)/26) || chr(65+(n-1)%26),2,'knight'
            FROM game_character_roots CROSS JOIN generate_series(1,64) AS n
            WHERE character_id=encode($1,'hex')::uuid
            RETURNING character_id
         )
         INSERT INTO game_character_pvp_aggression
            (attacker,target,until_at,scope_generation,attacker_placement,target_placement)
         SELECT encode($2,'hex')::uuid, character_id, 'infinity', $3::text::numeric, $4, uuid_send(character_id)
         FROM peers",
    )
    .bind(id(101).as_slice())
    .bind(id(41).as_slice())
    .bind(scope)
    .bind(actor.placement_identity().as_slice())
    .execute(&h.pool)
    .await?;
    assert_eq!(count.rows_affected(), 64);
    // Sequence updates survive rollback and identify the actual late refusal path.
    sqlx::raw_sql(
        "CREATE SEQUENCE add0023_staged_harm;
         CREATE FUNCTION add0023_mark_staged_harm() RETURNS trigger LANGUAGE plpgsql
             SECURITY DEFINER SET search_path = public, pg_temp AS $$
         BEGIN
             PERFORM nextval('add0023_staged_harm');
             RETURN NEW;
         END; $$;
         CREATE TRIGGER add0023_harm_writer
         BEFORE UPDATE OF white_skull_until ON game_character_pvp_state
         FOR EACH ROW EXECUTE FUNCTION add0023_mark_staged_harm();",
    )
    .execute(&h.pool)
    .await?;
    Ok(())
}

async fn result(
    client: &mut DuplexStream,
    command_id: u64,
    status: CommandStatus,
    cues: &mut Vec<wire::PresentationEvent>,
) -> TestResult {
    loop {
        let frame = read(client).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        match envelope.message_type() {
            MessageType::StateDelta => collect_cues(envelope.payload(), cues)?,
            MessageType::CommandResult => {
                let result = decode_command_result(envelope.payload()).map_err(debug)?;
                assert_eq!((result.command_id, result.status), (command_id, status));
                let expected = if matches!(
                    status,
                    CommandStatus::Accepted | CommandStatus::DuplicateReplay
                ) {
                    actor_spell::SpellCastDisposition::Cast
                } else {
                    actor_spell::SpellCastDisposition::Rejected
                };
                assert_eq!(
                    actor_spell::decode_spell_cast_result(result.payload).map_err(debug)?,
                    expected
                );
                return Ok(());
            }
            _ => {}
        }
    }
}

async fn lost_ack(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    payload: &[u8],
) -> TestResult {
    let cast = actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT;
    let command_id = admitted.continuity.next_command_id;
    let generation = admitted.continuity.connection_generation;
    let frame = |generation| {
        encode_client_command(
            generation,
            &ClientCommandValue {
                command_id,
                command_type: cast,
                payload,
            },
        )
    };
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let abandon = async move {
        snapshot(&mut client).await?;
        write_frame(&mut client, &frame(generation)?).await?;
        // Read the durable receipt independently of the connection's unread action ACK.
        let damage = loop {
            if let Some(damage) =
                sqlx::query_scalar::<_, i32>("SELECT damage FROM game_character_pvp_harm LIMIT 1")
                    .fetch_optional(&h.pool)
                    .await?
            {
                break damage;
            }
            tokio::task::yield_now().await;
        };
        Ok::<_, Box<dyn std::error::Error>>(damage)
    };
    let (end, outcome) = tokio::time::timeout(
        Duration::from_secs(40),
        join_two(
            serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS),
            abandon,
        ),
    )
    .await?;
    let damage = outcome?;
    assert!(damage > 0);
    let ConnectionEnd::AdmittedThenDisconnected(disconnected) = end else {
        return Err(format!("expected the lost cast connection to disconnect, got {end:?}").into());
    };
    assert_eq!(
        owner.lose_control(disconnected, Duration::ZERO, None).await,
        ControlLossResult::Recorded
    );
    let token = RecoverySource::token(2)?;
    let resumed = owner
        .resume(ResumeAttempt {
            game_session_id: admitted.game_session_id,
            recovery_material: token.as_bytes(),
            transport: AuthenticatedTransportRefV1::decode(&[2; 16]).map_err(debug)?,
            last_applied_server_sequence: admitted.continuity.server_sequence,
            supported_capabilities: admitted.continuity.selected_capabilities.as_slice(),
        })
        .await
        .map_err(debug)?;
    let resumed_generation = resumed.continuity.connection_generation;
    assert_eq!(resumed_generation, generation + 1);
    assert_eq!(resumed.continuity.next_command_id, command_id + 1);

    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let replay = async {
        snapshot(&mut client).await?;
        write_frame(&mut client, &frame(resumed_generation)?).await?;
        let mut cues = Vec::new();
        result(
            &mut client,
            command_id,
            CommandStatus::DuplicateReplay,
            &mut cues,
        )
        .await?;
        write_frame(&mut client, &frame(generation)?).await?;
        loop {
            let frame = read(&mut client).await?;
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            match envelope.message_type() {
                MessageType::ProtocolError => {
                    let error = decode_protocol_error(envelope.payload()).map_err(debug)?;
                    assert_eq!(
                        error.error_code,
                        FoundationProtocolError::StaleConnectionGeneration.code()
                    );
                    break;
                }
                MessageType::StateDelta => collect_cues(envelope.payload(), &mut cues)?,
                other => assert_ne!(
                    other,
                    MessageType::CommandResult,
                    "stale command received an ACK"
                ),
            }
        }
        assert!(
            cues.is_empty(),
            "resume or replay duplicated the cast cues: {cues:?}"
        );
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (_, outcome) = tokio::time::timeout(
        Duration::from_secs(40),
        join_two(
            serve_admitted(&mut server, resumed, owner, IDLE_LIVENESS),
            replay,
        ),
    )
    .await?;
    outcome?;
    let stored: Vec<i32> = sqlx::query_scalar("SELECT damage FROM game_character_pvp_harm LIMIT 2")
        .fetch_all(&h.pool)
        .await?;
    assert_eq!(stored, [damage]);
    Ok(())
}

async fn snapshot(client: &mut DuplexStream) -> TestResult {
    loop {
        let frame = read(client).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        if envelope.message_type() == MessageType::SnapshotCommit {
            return Ok(());
        }
    }
}

fn collect_cues(payload: &[u8], cues: &mut Vec<wire::PresentationEvent>) -> TestResult {
    let delta = decode_state_delta(payload).map_err(debug)?;
    if delta.domain_id == wire::STATE_DOMAIN_WORLD_PRESENTATION {
        cues.extend(wire::decode_presentation_batch(delta.payload).map_err(debug)?);
    }
    Ok(())
}

async fn failed_commit(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    payload: &[u8],
) -> TestResult {
    // A deferred trigger lets the owner stage the full cast and fails at SQL COMMIT.
    // The sequence survives the rollback and proves the trigger ran.
    sqlx::raw_sql(
        "CREATE SEQUENCE add0023_failed_commit;
         CREATE FUNCTION add0023_refuse_commit() RETURNS trigger LANGUAGE plpgsql SECURITY DEFINER SET search_path = public, pg_temp AS $$
         BEGIN
             PERFORM nextval('add0023_failed_commit');
             RAISE EXCEPTION 'ADD-0023 fixture refused commit' USING ERRCODE = '23514';
         END; $$;
         CREATE CONSTRAINT TRIGGER add0023_commit_failure
         AFTER INSERT ON game_character_pvp_harm
         DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION add0023_refuse_commit();",
    )
    .execute(&h.pool)
    .await?;
    let (server, mut client) = tokio::io::duplex(1 << 20);
    let serve = async {
        let mut server = server;
        serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await
    };
    let drive = async {
        snapshot(&mut client).await?;
        send(
            &mut client,
            admitted.continuity.next_command_id,
            actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
            payload,
        )
        .await?;
        let mut cues = Vec::new();
        loop {
            match read(&mut client).await {
                Ok(frame) => {
                    let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                    assert_ne!(envelope.message_type(), MessageType::CommandResult);
                    if envelope.message_type() == MessageType::StateDelta {
                        collect_cues(envelope.payload(), &mut cues)?;
                    }
                }
                Err(error)
                    if error
                        .downcast_ref::<std::io::Error>()
                        .is_some_and(|error| error.kind() == std::io::ErrorKind::UnexpectedEof) =>
                {
                    break;
                }
                Err(error) => return Err(error),
            }
        }
        assert!(cues.is_empty(), "rolled-back cast published {cues:?}");
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (end, outcome) =
        tokio::time::timeout(Duration::from_secs(40), join_two(serve, drive)).await?;
    outcome?;
    assert!(
        matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
        "{end:?}"
    );
    let attempted: bool = sqlx::query_scalar("SELECT is_called FROM add0023_failed_commit")
        .fetch_one(&h.pool)
        .await?;
    assert!(attempted, "cast must reach the deferred commit trigger");
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_pvp_harm")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(count, 0);
    Ok(())
}
