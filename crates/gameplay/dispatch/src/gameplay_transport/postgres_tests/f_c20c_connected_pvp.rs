use super::appearance_change_postgres_fixtures::observer_visibility_tests as peer;
use super::full_world_support::{TestResult, world_scenario};
use crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES;
use crate::gameplay_transport::connection::{ControllerBinding, IDLE_LIVENESS, serve_admitted};
use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
use oteryn_protocol_oteryn::actor_spell::{
    CAPABILITY_DEATH_OCCURRENCE_V1, STATE_DOMAIN_ACTOR_VITALS, decode_actor_vitals_delta,
};
use oteryn_protocol_oteryn::death_protection::{
    COMMAND_TYPE_DEATH_REPORT_QUERY, DeathReportReply, DeathType,
};
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, MessageType, attack, decode_command_result,
    decode_state_delta, decode_wire_envelope, encode_client_command, pvp_expert,
};
use tokio::io::DuplexStream;

#[test]
fn connected_pvp_death_from_attack_intent_reports_only_twist_consumed() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("connected_pvp_blessings", scenario)
}

fn scenario() -> TestResult {
    world_scenario!(
        "connected_pvp_blessings",
        |h,
         request,
         seal,
         authority,
         world_id,
         native,
         world,
         cells,
         room,
         pin,
         deps,
         actor,
         session,
         owner,
         fence,
         admitted| {
            const REGULAR: &str = "oteryn:blessing.the_spiritual_shielding";
            const TWIST: &str = "oteryn:blessing.twist_of_fate";
            h.seed_pvp_target().await?;
            peer::admit(&h).await?;
            let attacker = peer::initialize(&deps, &owner).await?;
            let attacker_session = GameSessionId::decode(&id(110)).map_err(debug)?;
            let (attacker_authority, _) = FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(attacker_session)
                .await?;
            let mut attacking = admitted;
            attacking.game_session_id = attacker_session;
            attacking.runtime_actor = Some(attacker);
            attacking.item_fence = crate::gameplay_transport::item_fence_of(attacker_authority);
            attacking.controller = Some(ControllerBinding {
                transport: crate::foundation::AuthenticatedTransportRefV1::decode(&[8; 16])
                    .map_err(debug)?,
                account_id: id(100),
            });
            attacking.continuity.selected_capabilities = SelectedCapabilities::select(
                BUNDLE_WORLD_OFFERED_CAPABILITIES,
                &[
                    6,
                    attack::CAPABILITY_ATTACK_V1,
                    pvp_expert::CAPABILITY_PVP_EXPERT_V1,
                ],
            )
            .ok_or("attack capabilities")?;
            assert!(
                attacking
                    .continuity
                    .selected_capabilities
                    .contains(pvp_expert::CAPABILITY_PVP_EXPERT_V1)
            );
            owner.admit_progression_session(&mut attacking).await;
            admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                BUNDLE_WORLD_OFFERED_CAPABILITIES,
                &[199, 382, 503, 584, CAPABILITY_DEATH_OCCURRENCE_V1],
            )
            .ok_or("death report capabilities")?;

            sqlx::query(
                "INSERT INTO game_character_equipment_state(character_id,revision)
                         VALUES(encode($1,'hex')::uuid,1)",
            )
            .bind(id(101).as_slice())
            .execute(&h.pool)
            .await?;
            sqlx::query(
                "INSERT INTO game_control_field_policy_grants
                         VALUES(session_user,encode($1,'hex')::uuid,'policy-1')",
            )
            .bind(id(42).as_slice())
            .execute(&h.pool)
            .await?;
            sqlx::query("INSERT INTO game_spell_field_world_policies
                         (world_id,world_policy_revision,world_type,protection_level,in_fight_ms,source_pin,control_role,decision_identity)
                         VALUES(encode($1,'hex')::uuid,'policy-1',2,8,60000,
                         '99902524e052f37574194466c2949c576e4ab269',session_user,'c20c-open-pvp')")
                .bind(id(42).as_slice()).execute(&h.pool).await?;
            sqlx::query(
                "INSERT INTO game_character_pvp_state(character_id,world_id,adventurer_forfeited)
                         VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,true)",
            )
            .bind(id(41).as_slice())
            .bind(id(42).as_slice())
            .execute(&h.pool)
            .await?;
            let mut seed = h.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role = replica")
                .execute(&mut *seed)
                .await?;
            sqlx::query("INSERT INTO game_character_blessings(character_id,blessing_key,provenance)
                         VALUES(encode($1,'hex')::uuid,$2,'fixture'),(encode($1,'hex')::uuid,$3,'fixture')")
                .bind(id(41).as_slice()).bind(REGULAR).bind(TWIST).execute(&mut *seed).await?;
            seed.commit().await?;

            step_west(&mut owner, actor, session).await?;
            {
                let mut states = owner.states.spell_states.lock().await;
                crate::gameplay_transport::actor_spell::tests::wound(
                    &mut states,
                    actor,
                    session,
                    1,
                );
            }
            super::pvp_live_fixtures::wait_for_login_protection_to_expire(
                &h.pool,
                attacker_session,
            )
            .await?;
            let entity = EntityRef {
                identity: actor.placement_identity(),
                generation: actor.actor_local_generation(),
            };
            let (mut attack_server, mut attack_client) = tokio::io::duplex(1 << 20);
            let (mut victim_server, mut victim_client) = tokio::io::duplex(1 << 20);
            let serve_attacker = async {
                serve_admitted(&mut attack_server, attacking, &owner, IDLE_LIVENESS).await;
                drop(attack_server);
            };
            let serve_victim = async {
                serve_admitted(&mut victim_server, admitted, &owner, IDLE_LIVENESS).await;
                drop(victim_server);
            };
            let driving = async move {
                ready(&mut victim_client).await?;
                ready(&mut attack_client).await?;
                let id = attacking.continuity.next_command_id;
                let modes = pvp_expert::ExpertFightModes {
                    modes: attack::FightModes {
                        secure: false,
                        ..attack::FightModes::DEFAULT
                    },
                    expert: pvp_expert::ExpertMode::RedFist,
                };
                let modes = command(
                    &mut attack_client,
                    id,
                    pvp_expert::COMMAND_TYPE_EXPERT_FIGHT_MODES_INTENT,
                    &pvp_expert::encode_expert_fight_modes(&modes),
                )
                .await?;
                assert_eq!(
                    attack::decode_attack_intent_result(&modes).map_err(debug)?,
                    attack::AttackIntentDisposition::Ok
                );
                let target = attack::encode_attack_target_intent(Some(&entity)).map_err(debug)?;
                let aim = command(
                    &mut attack_client,
                    id + 1,
                    attack::COMMAND_TYPE_ATTACK_TARGET_INTENT,
                    &target,
                )
                .await?;
                assert_eq!(
                    attack::decode_attack_intent_result(&aim).map_err(debug)?,
                    attack::AttackIntentDisposition::Ok
                );

                let mut lethal = None;
                let occurrence = loop {
                    let wire = read_frame(&mut victim_client).await?;
                    let envelope = decode_wire_envelope(&wire).map_err(debug)?;
                    if envelope.message_type() != MessageType::StateDelta {
                        continue;
                    }
                    let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
                    if delta.domain_id != STATE_DOMAIN_ACTOR_VITALS {
                        continue;
                    }
                    let vitals = decode_actor_vitals_delta(delta.payload, true).map_err(debug)?;
                    if let Some(occurrence) = lethal {
                        assert_eq!(vitals.health, vitals.max_health);
                        assert!(vitals.health > 0);
                        break occurrence;
                    }
                    assert_eq!(vitals.health, 0);
                    lethal = Some(vitals.death_occurrence_id.ok_or("PvP death occurrence")?);
                };
                let report = command(
                    &mut victim_client,
                    admitted.continuity.next_command_id,
                    COMMAND_TYPE_DEATH_REPORT_QUERY,
                    &[],
                )
                .await?;
                let report = DeathReportReply::decode(&report)
                    .and_then(|reply| reply.0)
                    .ok_or("PvP death report")?;
                assert_eq!(report.death_type, DeathType::Pvp);
                assert_eq!(report.protection.occurrence, occurrence);
                assert_eq!(report.protection.consumed, [TWIST]);
                Ok::<_, Box<dyn std::error::Error>>(occurrence)
            };
            let ((), (), result) = tokio::time::timeout(Duration::from_secs(30), async {
                tokio::join!(serve_attacker, serve_victim, driving)
            })
            .await?;
            let occurrence = result?;
            let held: Vec<String> = sqlx::query_scalar(
                "SELECT blessing_key FROM game_character_blessings
                   WHERE character_id=encode($1,'hex')::uuid ORDER BY blessing_key",
            )
            .bind(id(41).as_slice())
            .fetch_all(&h.pool)
            .await?;
            assert_eq!(held, [REGULAR]);
            let death: (Vec<u8>, Vec<String>, Vec<String>) =
                sqlx::query_as("SELECT uuid_send(death_occurrence_id), blessings_before, blessings_after
                                FROM game_character_death_receipts WHERE character_id=encode($1,'hex')::uuid")
                    .bind(id(41).as_slice()).fetch_one(&h.pool).await?;
            assert_eq!(
                death,
                (
                    occurrence.to_vec(),
                    vec![REGULAR.into(), TWIST.into()],
                    held
                )
            );
            drop(owner);
            drop(authority);
            drop(seal);
            drop(request);
            h.cleanup().await?;
            eprintln!(
                "POSTGRES_CASE_COMPLETED connected_pvp_death_from_attack_intent_reports_only_twist_consumed"
            );
            Ok(())
        }
    )
}

async fn ready(client: &mut DuplexStream) -> TestResult {
    loop {
        let wire = read_frame(client).await?;
        if decode_wire_envelope(&wire)
            .map_err(super::fixture::debug)?
            .message_type()
            == MessageType::SnapshotCommit
        {
            return Ok(());
        }
    }
}

async fn command(
    client: &mut DuplexStream,
    command_id: u64,
    command_type: u32,
    payload: &[u8],
) -> TestResult<Vec<u8>> {
    use super::fixture::debug;
    let wire = encode_client_command(
        1,
        &ClientCommandValue {
            command_id,
            command_type,
            payload,
        },
    )
    .map_err(debug)?;
    write_frame(client, &wire).await?;
    loop {
        let wire = read_frame(client).await?;
        let envelope = decode_wire_envelope(&wire).map_err(debug)?;
        if envelope.message_type() == MessageType::CommandResult {
            let result = decode_command_result(envelope.payload()).map_err(debug)?;
            assert_eq!(result.command_id, command_id);
            assert_eq!(result.status, CommandStatus::Accepted);
            return Ok(result.payload.to_vec());
        }
    }
}
